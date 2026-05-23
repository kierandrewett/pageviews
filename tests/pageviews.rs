use axum::body::Body;
use http_body_util::BodyExt;
use pageviews::{
    create_router, AppState, PagePath, Period, PlausibleClient, PlausibleConfig, SiteId,
};
use serde_json::{json, Value};
use tower::ServiceExt;
use wiremock::matchers::{body_json, header, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

#[test]
fn period_defaults_to_all_and_accepts_supported_values() {
    assert_eq!(
        Period::parse(None).expect("default period should parse"),
        Period::All
    );
    assert_eq!(
        Period::parse(Some("all")).expect("all should parse"),
        Period::All
    );
    assert_eq!(
        Period::parse(Some("all_time")).expect("all_time should parse"),
        Period::All
    );
    assert_eq!(
        Period::parse(Some("30d")).expect("30d should parse"),
        Period::Last30Days
    );
    assert!(Period::parse(Some("quarter")).is_err());
}

#[test]
fn page_path_must_be_absolute_and_printable() {
    assert_eq!(
        PagePath::parse("/docs/install")
            .expect("valid path should parse")
            .as_str(),
        "/docs/install"
    );
    assert!(PagePath::parse("docs/install").is_err());
    assert!(PagePath::parse("").is_err());
    assert!(PagePath::parse("/docs\ninstall").is_err());
}

#[test]
fn site_id_must_be_a_plain_plausible_site_id() {
    assert_eq!(
        SiteId::parse("consensus.drewett.dev")
            .expect("valid site should parse")
            .as_str(),
        "consensus.drewett.dev"
    );
    assert!(SiteId::parse("https://consensus.drewett.dev").is_err());
    assert!(SiteId::parse("consensus.drewett.dev/path").is_err());
    assert!(SiteId::parse("").is_err());
}

#[tokio::test]
async fn plausible_client_posts_v2_query_for_pageviews() {
    let server = MockServer::start().await;

    Mock::given(method("POST"))
        .and(path("/api/v2/query"))
        .and(header("authorization", "Bearer test-token"))
        .and(body_json(json!({
            "site_id": "example.com",
            "metrics": ["pageviews"],
            "date_range": "30d",
            "filters": [["is", "event:page", ["/docs/install"]]],
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "results": [{"metrics": [42], "dimensions": []}],
            "meta": {},
        })))
        .mount(&server)
        .await;

    let client = PlausibleClient::new(PlausibleConfig {
        base_url: server.uri(),
        default_site_id: "example.com".to_owned(),
        api_key: "test-token".to_owned(),
    })
    .expect("client config should be valid");

    let pageviews = client
        .pageviews(
            &SiteId::parse("example.com").expect("site should parse"),
            &PagePath::parse("/docs/install").expect("path should parse"),
            Period::Last30Days,
        )
        .await
        .expect("plausible response should parse");

    assert_eq!(pageviews, 42);
}

#[tokio::test]
async fn endpoint_accepts_query_path_and_defaults_period_to_all() {
    let server = MockServer::start().await;

    Mock::given(method("POST"))
        .and(path("/api/v2/query"))
        .and(body_json(json!({
            "site_id": "example.com",
            "metrics": ["pageviews"],
            "date_range": "all",
            "filters": [["is", "event:page", ["/docs/install"]]],
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "results": [{"metrics": [99], "dimensions": []}],
            "meta": {},
        })))
        .mount(&server)
        .await;

    let client = PlausibleClient::new(PlausibleConfig {
        base_url: server.uri(),
        default_site_id: "example.com".to_owned(),
        api_key: "test-token".to_owned(),
    })
    .expect("client config should be valid");
    let app = create_router(AppState { plausible: client });

    let response = app
        .oneshot(
            axum::http::Request::builder()
                .uri("/?path=%2Fdocs%2Finstall")
                .body(Body::empty())
                .expect("request should build"),
        )
        .await
        .expect("router should respond");

    assert_eq!(response.status(), axum::http::StatusCode::OK);

    let body = response
        .into_body()
        .collect()
        .await
        .expect("body should collect")
        .to_bytes();
    let payload: Value = serde_json::from_slice(&body).expect("response should be JSON");

    assert_eq!(payload["site"], "example.com");
    assert_eq!(payload["path"], "/docs/install");
    assert_eq!(payload["period"], "all");
    assert_eq!(payload["pageviews"], 99);
}

#[tokio::test]
async fn endpoint_defaults_bare_root_to_root_page_path() {
    let server = MockServer::start().await;

    Mock::given(method("POST"))
        .and(path("/api/v2/query"))
        .and(body_json(json!({
            "site_id": "example.com",
            "metrics": ["pageviews"],
            "date_range": "all",
            "filters": [["is", "event:page", ["/"]]],
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "results": [{"metrics": [12], "dimensions": []}],
            "meta": {},
        })))
        .mount(&server)
        .await;

    let client = PlausibleClient::new(PlausibleConfig {
        base_url: server.uri(),
        default_site_id: "example.com".to_owned(),
        api_key: "test-token".to_owned(),
    })
    .expect("client config should be valid");
    let app = create_router(AppState { plausible: client });

    let response = app
        .oneshot(
            axum::http::Request::builder()
                .uri("/")
                .body(Body::empty())
                .expect("request should build"),
        )
        .await
        .expect("router should respond");

    assert_eq!(response.status(), axum::http::StatusCode::OK);

    let body = response
        .into_body()
        .collect()
        .await
        .expect("body should collect")
        .to_bytes();
    let payload: Value = serde_json::from_slice(&body).expect("response should be JSON");

    assert_eq!(payload["site"], "example.com");
    assert_eq!(payload["path"], "/");
    assert_eq!(payload["period"], "all");
    assert_eq!(payload["pageviews"], 12);
}

#[tokio::test]
async fn endpoint_forwards_any_valid_site_query() {
    let server = MockServer::start().await;

    Mock::given(method("POST"))
        .and(path("/api/v2/query"))
        .and(body_json(json!({
            "site_id": "consensus.drewett.dev",
            "metrics": ["pageviews"],
            "date_range": "all",
            "filters": [["is", "event:page", ["/"]]],
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "results": [{"metrics": [7], "dimensions": []}],
            "meta": {},
        })))
        .mount(&server)
        .await;

    let client = PlausibleClient::new(PlausibleConfig {
        base_url: server.uri(),
        default_site_id: "drewett.dev".to_owned(),
        api_key: "test-token".to_owned(),
    })
    .expect("client config should be valid");
    let app = create_router(AppState { plausible: client });

    let response = app
        .oneshot(
            axum::http::Request::builder()
                .uri("/?site=consensus.drewett.dev&path=%2F")
                .body(Body::empty())
                .expect("request should build"),
        )
        .await
        .expect("router should respond");

    assert_eq!(response.status(), axum::http::StatusCode::OK);

    let body = response
        .into_body()
        .collect()
        .await
        .expect("body should collect")
        .to_bytes();
    let payload: Value = serde_json::from_slice(&body).expect("response should be JSON");

    assert_eq!(payload["site"], "consensus.drewett.dev");
    assert_eq!(payload["path"], "/");
    assert_eq!(payload["period"], "all");
    assert_eq!(payload["pageviews"], 7);
}

#[tokio::test]
async fn endpoint_rejects_site_urls() {
    let server = MockServer::start().await;
    let client = PlausibleClient::new(PlausibleConfig {
        base_url: server.uri(),
        default_site_id: "drewett.dev".to_owned(),
        api_key: "test-token".to_owned(),
    })
    .expect("client config should be valid");
    let app = create_router(AppState { plausible: client });

    let response = app
        .oneshot(
            axum::http::Request::builder()
                .uri("/?site=https%3A%2F%2Fconsensus.drewett.dev&path=%2F")
                .body(Body::empty())
                .expect("request should build"),
        )
        .await
        .expect("router should respond");

    assert_eq!(response.status(), axum::http::StatusCode::BAD_REQUEST);

    let body = response
        .into_body()
        .collect()
        .await
        .expect("body should collect")
        .to_bytes();
    let payload: Value = serde_json::from_slice(&body).expect("response should be JSON");

    assert_eq!(payload["error"]["code"], "INVALID_SITE");
}

#[tokio::test]
async fn endpoint_accepts_path_capture_and_period_query() {
    let server = MockServer::start().await;

    Mock::given(method("POST"))
        .and(path("/api/v2/query"))
        .and(body_json(json!({
            "site_id": "example.com",
            "metrics": ["pageviews"],
            "date_range": "7d",
            "filters": [["is", "event:page", ["/blog/post"]]],
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "results": [{"metrics": [5], "dimensions": []}],
            "meta": {},
        })))
        .mount(&server)
        .await;

    let client = PlausibleClient::new(PlausibleConfig {
        base_url: server.uri(),
        default_site_id: "example.com".to_owned(),
        api_key: "test-token".to_owned(),
    })
    .expect("client config should be valid");
    let app = create_router(AppState { plausible: client });

    let response = app
        .oneshot(
            axum::http::Request::builder()
                .uri("/blog/post?period=7d")
                .body(Body::empty())
                .expect("request should build"),
        )
        .await
        .expect("router should respond");

    assert_eq!(response.status(), axum::http::StatusCode::OK);

    let body = response
        .into_body()
        .collect()
        .await
        .expect("body should collect")
        .to_bytes();
    let payload: Value = serde_json::from_slice(&body).expect("response should be JSON");

    assert_eq!(payload["site"], "example.com");
    assert_eq!(payload["path"], "/blog/post");
    assert_eq!(payload["period"], "7d");
    assert_eq!(payload["pageviews"], 5);
}

#[tokio::test]
async fn healthz_still_uses_static_route() {
    let server = MockServer::start().await;
    let client = PlausibleClient::new(PlausibleConfig {
        base_url: server.uri(),
        default_site_id: "example.com".to_owned(),
        api_key: "test-token".to_owned(),
    })
    .expect("client config should be valid");
    let app = create_router(AppState { plausible: client });

    let response = app
        .oneshot(
            axum::http::Request::builder()
                .uri("/healthz")
                .body(Body::empty())
                .expect("request should build"),
        )
        .await
        .expect("router should respond");

    assert_eq!(response.status(), axum::http::StatusCode::OK);

    let body = response
        .into_body()
        .collect()
        .await
        .expect("body should collect")
        .to_bytes();
    let payload: Value = serde_json::from_slice(&body).expect("response should be JSON");

    assert_eq!(payload["status"], "ok");
}
