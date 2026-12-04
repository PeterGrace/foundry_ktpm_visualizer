# syntax=docker/dockerfile:1
# Foundry Quota Atlas: ktpm-server plus the built site, on distroless.
# Dependencies are built by cargo-chef in their own layer, so a source-only change
# rebuilds just this workspace's crates. See README "Docker".

ARG RUST_VERSION=1.98.1

FROM rust:${RUST_VERSION}-slim-bookworm AS chef
# pkg-config and libssl-dev are for building dioxus-cli only; the image ships neither.
RUN apt-get update \
 && apt-get install -y --no-install-recommends pkg-config libssl-dev \
 && rm -rf /var/lib/apt/lists/*
RUN rustup target add wasm32-unknown-unknown
# dioxus-cli: the same 0.7.x patch the repo's gates build with (Cargo.lock has dioxus 0.7.10;
# the CLI and libraries are compatible within 0.7).
RUN cargo install --locked cargo-chef@0.1.78 \
 && cargo install --locked dioxus-cli@0.7.11 \
 && rm -rf "$CARGO_HOME/registry" "$CARGO_HOME/git"
WORKDIR /build

FROM chef AS planner
COPY . .
RUN cargo chef prepare --recipe-path recipe.json

FROM chef AS builder
COPY --from=planner /build/recipe.json recipe.json
# Same profiles and targets as the builds below, so they reuse these artifacts.
RUN cargo chef cook --locked --release -p ktpm-server --recipe-path recipe.json
# dx 0.7 builds the site with exactly these features, RUSTFLAGS and DIOXUS_* variables
# (the last two from Dioxus.toml's app name and title). Keep them in step with dx, or
# the cooked wasm layer goes unused: the build is still correct, only slower.
RUN RUSTFLAGS='--cfg getrandom_backend="wasm_js"' \
    DIOXUS_PRODUCT_NAME=KtpmVisualizer DIOXUS_APP_TITLE='Foundry Quota Atlas' \
    cargo chef cook --locked --profile wasm-release --target wasm32-unknown-unknown \
      -p ktpm-visualizer --no-default-features --features dioxus/web --recipe-path recipe.json
COPY . .
RUN cargo build --locked --release -p ktpm-server
# dx fetches its pinned wasm-bindgen into ~/.local/share/.dx; the cache mount keeps it between builds.
RUN --mount=type=cache,target=/root/.local/share/.dx \
    dx build --platform web --release --locked

FROM gcr.io/distroless/cc-debian12:nonroot AS runtime
WORKDIR /app
COPY --from=builder /build/target/release/ktpm-server /app/ktpm-server
COPY --from=builder /build/target/dx/ktpm-visualizer/release/web/public /app/public
ENV KTPM_LISTEN=0.0.0.0:8080 \
    KTPM_STATIC_DIR=/app/public
EXPOSE 8080
USER nonroot:nonroot
ENTRYPOINT ["/app/ktpm-server"]
