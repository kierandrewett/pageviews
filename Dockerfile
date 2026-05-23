FROM rust:1-bookworm AS builder

WORKDIR /app

COPY Cargo.toml Cargo.lock* ./
COPY src ./src

RUN cargo build --release

FROM debian:bookworm-slim AS runtime

RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates \
    && rm -rf /var/lib/apt/lists/* \
    && useradd --create-home --shell /usr/sbin/nologin pageviews

WORKDIR /app

COPY --from=builder /app/target/release/pageviews /usr/local/bin/pageviews

USER pageviews

EXPOSE 3000

ENTRYPOINT ["/usr/local/bin/pageviews"]
