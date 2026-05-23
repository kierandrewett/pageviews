# Pageviews

Small Rust service for reading pageview counts from a self-hosted Plausible instance.

It calls Plausible's Stats API v2 `POST /api/v2/query` endpoint with the `pageviews` metric and an `event:page` filter. The default Plausible host is `https://metrics.drewett.dev`.

Sources checked while building this:

- Plausible Stats API v2: https://plausible.io/docs/stats-api
- Plausible legacy Stats API v1, used to confirm page filtering semantics: https://plausible.io/docs/stats-api-v1
- Axum routing, extractors, state, and wildcard path syntax: https://docs.rs/axum/latest/axum/
- Reqwest client reuse and JSON requests: https://docs.rs/reqwest/latest/reqwest/
- Docker Compose services and `env_file`: https://docs.docker.com/reference/compose-file/services/

## Quick start

1. Create a local env file:

   ```bash
   cp .env.example .env
   ```

2. Fill in the Plausible values:

   ```dotenv
   PLAUSIBLE_BASE_URL=https://metrics.drewett.dev
   PLAUSIBLE_DEFAULT_SITE_ID=drewett.dev
   PLAUSIBLE_API_KEY=your-plausible-api-key
   ```

3. Run it:

   ```bash
   cargo run
   ```

4. Query a page:

   ```bash
   curl 'http://localhost:3000/?path=/blog/post'
   # {"site":"drewett.dev","path":"/blog/post","period":"all","pageviews":123}
   ```

## API

### `GET /?site=drewett.dev&path=/some/path&period=all`

Returns the number of pageviews for a Plausible page path.

```bash
curl 'http://localhost:3000/?site=consensus.drewett.dev&path=/docs/install&period=30d'
```

```json
{
  "site": "consensus.drewett.dev",
  "path": "/docs/install",
  "period": "30d",
  "pageviews": 42
}
```

The `site` query parameter is optional. If it is omitted, the service uses `PLAUSIBLE_DEFAULT_SITE_ID`.

Plausible stores `drewett.dev` and `consensus.drewett.dev` as separate sites, so the service needs a site ID as well as a page path. The service sends the requested `site` to the Plausible instance configured by `PLAUSIBLE_BASE_URL`, which defaults to `https://metrics.drewett.dev`. Plausible decides whether that site exists and whether the API key can read it.

You can also put the page path in the URL:

```bash
curl 'http://localhost:3000/docs/install?site=drewett.dev&period=7d'
```

This resolves to the Plausible path `/docs/install`.

The bare root endpoint resolves to the Plausible root page path `/`:

```bash
curl 'http://localhost:3000/'
```

You can still pass `path=/` explicitly if that is clearer for a caller.

Supported periods match Plausible's v2 `date_range` presets:

- `day`
- `24h`
- `7d`
- `28d`
- `30d`
- `91d`
- `month`
- `6mo`
- `12mo`
- `year`
- `all`

If `period` is omitted, the service uses `all`. It also accepts `all_time`, `all-time`, `all time`, and `alltime` as aliases for `all`.

### `GET /healthz`

Returns a basic health response.

```bash
curl 'http://localhost:3000/healthz'
```

```json
{
  "status": "ok"
}
```

## Configuration

The service reads `.env` in local development and normal environment variables in containers.

| Variable | Required | Default | Notes |
| --- | --- | --- | --- |
| `PLAUSIBLE_BASE_URL` | No | `https://metrics.drewett.dev` | Plausible base URL. Must be HTTPS unless it is localhost for tests. |
| `PLAUSIBLE_DEFAULT_SITE_ID` | Yes | none | The Plausible site used when `site` is omitted. |
| `PLAUSIBLE_SITE_ID` | No | none | Backward-compatible fallback if `PLAUSIBLE_DEFAULT_SITE_ID` is not set. |
| `PLAUSIBLE_API_KEY` | Yes | none | Plausible API key. Do not commit this. |
| `BIND_HOST` | No | `0.0.0.0` | Host the HTTP server binds to. |
| `PORT` | No | `3000` | Port the HTTP server binds to. |
| `RUST_LOG` | No | `pageviews=info,tower_http=info` | Logging filter. |

## Docker

Build the image:

```bash
docker build -t pageviews:local .
```

Run it with your env file:

```bash
docker run --rm --env-file .env -p 3000:3000 pageviews:local
```

Then call it from the host:

```bash
curl 'http://localhost:3000/?site=drewett.dev&path=/blog/post&period=all'
```

### Docker Compose

Copy the example Compose file if you want a local service definition you can edit:

```bash
cp compose.example.yml compose.yml
```

Start it with the values from `.env`:

```bash
docker compose up --build
```

The example publishes the service on `http://localhost:3000` and uses the same `.env` variables as `cargo run` and `docker run`.

## Development

Common commands are in `Justfile`:

```bash
just fmt
just test
just lint
just build
just docker-build
```

The service has tests for:

- period parsing and aliases
- page path validation
- Plausible request shape
- query path and wildcard path endpoints
- multi-site lookup through the configured Plausible instance
