#![forbid(unsafe_code)]

use axum::{
    extract::{Path, Query, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::get,
    Json, Router,
};
use serde::{Deserialize, Serialize};
use std::{env, fmt, net::SocketAddr, num::ParseIntError, time::Duration};
use thiserror::Error;
use tower_http::trace::TraceLayer;
use url::Url;

const DEFAULT_PLAUSIBLE_BASE_URL: &str = "https://metrics.drewett.dev";
const DEFAULT_BIND_HOST: &str = "0.0.0.0";
const DEFAULT_PORT: u16 = 3000;
const PLAUSIBLE_QUERY_PATH: &str = "api/v2/query";

#[derive(Clone)]
pub struct AppState {
    pub plausible: PlausibleClient,
}

#[derive(Clone, Debug)]
pub struct AppConfig {
    pub bind_addr: SocketAddr,
    pub plausible: PlausibleConfig,
}

#[derive(Clone)]
pub struct PlausibleConfig {
    pub base_url: String,
    pub default_site_id: String,
    pub api_key: String,
}

impl fmt::Debug for PlausibleConfig {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("PlausibleConfig")
            .field("base_url", &self.base_url)
            .field("default_site_id", &self.default_site_id)
            .field("api_key", &"<redacted>")
            .finish()
    }
}

#[derive(Clone)]
pub struct PlausibleClient {
    http: reqwest::Client,
    endpoint: Url,
    default_site_id: SiteId,
    api_key: ApiKey,
}

impl fmt::Debug for PlausibleClient {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("PlausibleClient")
            .field("endpoint", &self.endpoint)
            .field("default_site_id", &self.default_site_id)
            .field("api_key", &self.api_key)
            .finish_non_exhaustive()
    }
}

impl PlausibleClient {
    pub fn new(config: PlausibleConfig) -> Result<Self, PlausibleError> {
        let base_url = parse_base_url(&config.base_url)?;
        let endpoint = base_url
            .join(PLAUSIBLE_QUERY_PATH)
            .map_err(|source| PlausibleError::InvalidEndpoint { source })?;
        let default_site_id = SiteId::parse(config.default_site_id)
            .map_err(|source| PlausibleError::InvalidSiteId { source })?;
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(10))
            .build()
            .map_err(|source| PlausibleError::ClientBuild { source })?;

        Ok(Self {
            http,
            endpoint,
            default_site_id,
            api_key: ApiKey(config.api_key),
        })
    }

    pub fn resolve_site_id(&self, value: Option<&str>) -> Result<SiteId, SiteIdError> {
        let Some(value) = value.map(str::trim).filter(|value| !value.is_empty()) else {
            return Ok(self.default_site_id.clone());
        };

        SiteId::parse(value)
    }

    pub async fn pageviews(
        &self,
        site_id: &SiteId,
        path: &PagePath,
        period: Period,
    ) -> Result<u64, PlausibleError> {
        let request = PlausibleQueryRequest {
            site_id: site_id.as_str(),
            metrics: ["pageviews"],
            date_range: period.as_str(),
            filters: [("is", "event:page", [path.as_str()])],
        };

        let response = self
            .http
            .post(self.endpoint.clone())
            .bearer_auth(self.api_key.as_str())
            .json(&request)
            .send()
            .await
            .map_err(|source| PlausibleError::Request { source })?;

        let status = response.status();
        let body = response
            .text()
            .await
            .map_err(|source| PlausibleError::Request { source })?;

        if !status.is_success() {
            return Err(PlausibleError::Rejected {
                status,
                body: truncate_body(body),
            });
        }

        let payload: PlausibleQueryResponse = serde_json::from_str(&body).map_err(|source| {
            PlausibleError::InvalidResponse(format!(
                "response body was not the expected JSON shape: {source}"
            ))
        })?;

        extract_pageviews(payload)
    }
}

#[derive(Clone)]
struct ApiKey(String);

impl ApiKey {
    fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for ApiKey {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("<redacted>")
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SiteId(String);

impl SiteId {
    pub fn parse(value: impl Into<String>) -> Result<Self, SiteIdError> {
        let value = value.into().trim().to_owned();

        if value.is_empty() {
            return Err(SiteIdError::Empty);
        }

        if value.chars().any(char::is_control) {
            return Err(SiteIdError::ContainsControlCharacter);
        }

        if value.chars().any(char::is_whitespace) {
            return Err(SiteIdError::ContainsWhitespace);
        }

        if value.contains("://") {
            return Err(SiteIdError::ContainsScheme);
        }

        if value.contains('/') {
            return Err(SiteIdError::ContainsSlash);
        }

        Ok(Self(value))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum SiteIdError {
    #[error("site is required")]
    Empty,
    #[error("site must not contain control characters")]
    ContainsControlCharacter,
    #[error("site must not contain whitespace")]
    ContainsWhitespace,
    #[error("site must be a Plausible site ID, not a URL")]
    ContainsScheme,
    #[error("site must not contain /")]
    ContainsSlash,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PagePath(String);

impl PagePath {
    pub fn parse(value: impl Into<String>) -> Result<Self, PagePathError> {
        let value = value.into().trim().to_owned();

        if value.is_empty() {
            return Err(PagePathError::Empty);
        }

        if !value.starts_with('/') {
            return Err(PagePathError::NotAbsolute);
        }

        if value.chars().any(char::is_control) {
            return Err(PagePathError::ContainsControlCharacter);
        }

        Ok(Self(value))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum PagePathError {
    #[error("path is required")]
    Empty,
    #[error("path must start with /")]
    NotAbsolute,
    #[error("path must not contain control characters")]
    ContainsControlCharacter,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Period {
    Day,
    Last24Hours,
    Last7Days,
    Last28Days,
    Last30Days,
    Last91Days,
    Month,
    Last6Months,
    Last12Months,
    Year,
    All,
}

impl Period {
    pub fn parse(value: Option<&str>) -> Result<Self, PeriodError> {
        let Some(value) = value.map(str::trim).filter(|value| !value.is_empty()) else {
            return Ok(Self::All);
        };

        let lower = value.to_ascii_lowercase();
        let period = match lower.as_str() {
            "day" => Self::Day,
            "24h" => Self::Last24Hours,
            "7d" => Self::Last7Days,
            "28d" => Self::Last28Days,
            "30d" => Self::Last30Days,
            "91d" => Self::Last91Days,
            "month" => Self::Month,
            "6mo" => Self::Last6Months,
            "12mo" => Self::Last12Months,
            "year" => Self::Year,
            "all" => Self::All,
            _ if compact_period_alias(&lower) == "alltime" => Self::All,
            _ => return Err(PeriodError::Unsupported(value.to_owned())),
        };

        Ok(period)
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Day => "day",
            Self::Last24Hours => "24h",
            Self::Last7Days => "7d",
            Self::Last28Days => "28d",
            Self::Last30Days => "30d",
            Self::Last91Days => "91d",
            Self::Month => "month",
            Self::Last6Months => "6mo",
            Self::Last12Months => "12mo",
            Self::Year => "year",
            Self::All => "all",
        }
    }
}

#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum PeriodError {
    #[error("unsupported period: {0}")]
    Unsupported(String),
}

#[derive(Debug, Error)]
pub enum ConfigError {
    #[error("missing required environment variable {name}")]
    MissingEnv { name: &'static str },
    #[error(
        "missing required environment variable PLAUSIBLE_DEFAULT_SITE_ID or PLAUSIBLE_SITE_ID"
    )]
    MissingSiteId,
    #[error("invalid PORT value {value}: {source}")]
    InvalidPort {
        value: String,
        source: ParseIntError,
    },
    #[error("invalid bind address {value}: {source}")]
    InvalidBindAddress {
        value: String,
        source: std::net::AddrParseError,
    },
}

#[derive(Debug, Error)]
pub enum PlausibleError {
    #[error("invalid Plausible base URL: {source}")]
    InvalidBaseUrl { source: url::ParseError },
    #[error("Plausible base URL must use https, except for localhost tests")]
    InvalidBaseUrlScheme,
    #[error("invalid Plausible site ID: {source}")]
    InvalidSiteId { source: SiteIdError },
    #[error("could not build Plausible API endpoint URL: {source}")]
    InvalidEndpoint { source: url::ParseError },
    #[error("could not build HTTP client: {source}")]
    ClientBuild { source: reqwest::Error },
    #[error("Plausible request failed: {source}")]
    Request { source: reqwest::Error },
    #[error("Plausible returned HTTP {status}: {body}")]
    Rejected { status: StatusCode, body: String },
    #[error("Plausible returned an invalid response: {0}")]
    InvalidResponse(String),
}

#[derive(Debug)]
pub enum AppError {
    BadRequest { code: &'static str, message: String },
    Upstream(PlausibleError),
}

impl AppError {
    fn bad_request(code: &'static str, message: impl Into<String>) -> Self {
        Self::BadRequest {
            code,
            message: message.into(),
        }
    }
}

impl From<PagePathError> for AppError {
    fn from(error: PagePathError) -> Self {
        Self::bad_request("INVALID_PATH", error.to_string())
    }
}

impl From<PeriodError> for AppError {
    fn from(error: PeriodError) -> Self {
        Self::bad_request("INVALID_PERIOD", error.to_string())
    }
}

impl From<SiteIdError> for AppError {
    fn from(error: SiteIdError) -> Self {
        Self::bad_request("INVALID_SITE", error.to_string())
    }
}

impl From<PlausibleError> for AppError {
    fn from(error: PlausibleError) -> Self {
        Self::Upstream(error)
    }
}

impl IntoResponse for AppError {
    fn into_response(self) -> Response {
        let (status, code, message) = match self {
            Self::BadRequest { code, message } => (StatusCode::BAD_REQUEST, code, message),
            Self::Upstream(error) => {
                tracing::warn!(?error, "plausible lookup failed");
                (
                    StatusCode::BAD_GATEWAY,
                    "UPSTREAM_ERROR",
                    "Could not read pageviews from Plausible".to_owned(),
                )
            }
        };

        (status, Json(ErrorResponse::new(code, message))).into_response()
    }
}

#[derive(Debug, Serialize)]
pub struct PageviewsResponse {
    pub site: String,
    pub path: String,
    pub period: String,
    pub pageviews: u64,
}

#[derive(Debug, Serialize)]
struct ErrorResponse {
    error: ErrorBody,
}

impl ErrorResponse {
    fn new(code: &'static str, message: String) -> Self {
        Self {
            error: ErrorBody { code, message },
        }
    }
}

#[derive(Debug, Serialize)]
struct ErrorBody {
    code: &'static str,
    message: String,
}

#[derive(Debug, Deserialize)]
struct PageviewsQuery {
    site: Option<String>,
    path: Option<String>,
    period: Option<String>,
}

#[derive(Debug, Serialize)]
struct PlausibleQueryRequest<'a> {
    site_id: &'a str,
    metrics: [&'static str; 1],
    date_range: &'static str,
    filters: [(&'static str, &'static str, [&'a str; 1]); 1],
}

#[derive(Debug, Deserialize)]
struct PlausibleQueryResponse {
    results: Vec<PlausibleResultRow>,
}

#[derive(Debug, Deserialize)]
struct PlausibleResultRow {
    metrics: Vec<MetricValue>,
}

#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum MetricValue {
    Integer(i64),
    Float(f64),
    Null,
}

pub fn create_router(state: AppState) -> Router {
    Router::new()
        .route("/healthz", get(healthz))
        .route("/", get(pageviews_from_query))
        .route("/{*path}", get(pageviews_from_path))
        .layer(TraceLayer::new_for_http())
        .with_state(state)
}

pub fn load_config_from_env() -> Result<AppConfig, ConfigError> {
    let _ = dotenvy::dotenv();

    let base_url =
        env::var("PLAUSIBLE_BASE_URL").unwrap_or_else(|_| DEFAULT_PLAUSIBLE_BASE_URL.to_owned());
    let default_site_id = required_site_id_env()?;
    let api_key = required_env("PLAUSIBLE_API_KEY")?;
    let host = env::var("BIND_HOST").unwrap_or_else(|_| DEFAULT_BIND_HOST.to_owned());
    let port = parse_port(env::var("PORT").ok())?;
    let bind_addr_value = format!("{host}:{port}");
    let bind_addr = bind_addr_value
        .parse()
        .map_err(|source| ConfigError::InvalidBindAddress {
            value: bind_addr_value,
            source,
        })?;

    Ok(AppConfig {
        bind_addr,
        plausible: PlausibleConfig {
            base_url,
            default_site_id,
            api_key,
        },
    })
}

async fn healthz() -> Json<serde_json::Value> {
    Json(serde_json::json!({ "status": "ok" }))
}

async fn pageviews_from_query(
    State(state): State<AppState>,
    Query(query): Query<PageviewsQuery>,
) -> Result<Json<PageviewsResponse>, AppError> {
    let path = query.path.unwrap_or_else(|| "/".to_owned());
    let path = PagePath::parse(path)?;

    pageviews_response(state, query.site.as_deref(), path, query.period.as_deref()).await
}

async fn pageviews_from_path(
    Path(path): Path<String>,
    State(state): State<AppState>,
    Query(query): Query<PageviewsQuery>,
) -> Result<Json<PageviewsResponse>, AppError> {
    if query.path.is_some() {
        return Err(AppError::bad_request(
            "AMBIGUOUS_PATH",
            "provide the page path either in the URL or with the path query parameter, not both",
        ));
    }

    let path = PagePath::parse(format!("/{path}"))?;

    pageviews_response(state, query.site.as_deref(), path, query.period.as_deref()).await
}

async fn pageviews_response(
    state: AppState,
    site: Option<&str>,
    path: PagePath,
    period: Option<&str>,
) -> Result<Json<PageviewsResponse>, AppError> {
    let site_id = state.plausible.resolve_site_id(site)?;
    let period = Period::parse(period)?;
    let pageviews = state.plausible.pageviews(&site_id, &path, period).await?;

    Ok(Json(PageviewsResponse {
        site: site_id.as_str().to_owned(),
        path: path.as_str().to_owned(),
        period: period.as_str().to_owned(),
        pageviews,
    }))
}

fn extract_pageviews(response: PlausibleQueryResponse) -> Result<u64, PlausibleError> {
    let Some(row) = response.results.first() else {
        return Ok(0);
    };

    let Some(metric) = row.metrics.first() else {
        return Err(PlausibleError::InvalidResponse(
            "first result row did not include a pageviews metric".to_owned(),
        ));
    };

    match metric {
        MetricValue::Integer(value) if *value >= 0 => Ok(*value as u64),
        MetricValue::Float(value) if *value >= 0.0 && value.fract() == 0.0 => Ok(*value as u64),
        MetricValue::Integer(_) | MetricValue::Float(_) => Err(PlausibleError::InvalidResponse(
            "pageviews metric was not a non-negative integer".to_owned(),
        )),
        MetricValue::Null => Err(PlausibleError::InvalidResponse(
            "pageviews metric was null".to_owned(),
        )),
    }
}

fn parse_base_url(value: &str) -> Result<Url, PlausibleError> {
    let mut url = Url::parse(value).map_err(|source| PlausibleError::InvalidBaseUrl { source })?;

    if url.scheme() != "https" && !is_loopback_http(&url) {
        return Err(PlausibleError::InvalidBaseUrlScheme);
    }

    if !url.path().ends_with('/') {
        let path = format!("{}/", url.path());
        url.set_path(&path);
    }

    Ok(url)
}

fn is_loopback_http(url: &Url) -> bool {
    url.scheme() == "http" && matches!(url.host_str(), Some("localhost" | "127.0.0.1" | "::1"))
}

fn required_env(name: &'static str) -> Result<String, ConfigError> {
    env::var(name).map_err(|_| ConfigError::MissingEnv { name })
}

fn required_site_id_env() -> Result<String, ConfigError> {
    env::var("PLAUSIBLE_DEFAULT_SITE_ID")
        .or_else(|_| env::var("PLAUSIBLE_SITE_ID"))
        .map_err(|_| ConfigError::MissingSiteId)
}

fn parse_port(value: Option<String>) -> Result<u16, ConfigError> {
    let Some(value) = value else {
        return Ok(DEFAULT_PORT);
    };

    value
        .parse()
        .map_err(|source| ConfigError::InvalidPort { value, source })
}

fn compact_period_alias(value: &str) -> String {
    value
        .chars()
        .filter(|character| *character != '_' && *character != '-' && !character.is_whitespace())
        .collect()
}

fn truncate_body(body: String) -> String {
    const MAX_CHARS: usize = 500;

    if body.chars().count() <= MAX_CHARS {
        return body;
    }

    let truncated: String = body.chars().take(MAX_CHARS).collect();
    format!("{truncated}...")
}
