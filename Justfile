set shell := ["bash", "-eu", "-o", "pipefail", "-c"]

fmt:
    cargo fmt --all

test:
    cargo test --all-targets

lint:
    cargo clippy --all-targets -- -D warnings

build:
    cargo build --release

docker-build:
    docker build -t pageviews:local .
