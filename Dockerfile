# Multi-stage image for the stateless Teff GitHub editor server.
# Same digest-pinned image serves official and self-hosted instances.
# Contains no database, no Git clone, no /data volume, no shell, and no Node runtime.

FROM --platform=$BUILDPLATFORM rust:1.99.1-trixie@sha256:8a4e90c7946b74626488b1446f712c0fe0ed1a596cbd3d871684bc9c5433ae07 AS wasm-builder
WORKDIR /src
RUN rustup target add wasm32-unknown-unknown \
    && cargo install --locked wasm-bindgen-cli --version 0.2.130
COPY Cargo.toml Cargo.lock ./
COPY crates ./crates
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/target/wasm32-unknown-unknown \
    cargo build --locked --release -p teff-wasm --target wasm32-unknown-unknown \
    && wasm-bindgen --target web --out-dir /out/engine /src/target/wasm32-unknown-unknown/release/teff_wasm.wasm

FROM --platform=$BUILDPLATFORM node:24.22.3-bookworm-slim@sha256:873f586f3794f52281bd039bf02c048a0be08fde619338f9941bad1eb6b34530 AS frontend-builder
WORKDIR /src/crates/teff-desktop/ui
RUN corepack enable && corepack prepare pnpm@12.9.0 --activate
COPY crates/teff-desktop/ui/package.json crates/teff-desktop/ui/pnpm-lock.yaml crates/teff-desktop/ui/pnpm-workspace.yaml ./
RUN corepack pnpm install --frozen-lockfile
COPY crates/teff-desktop/ui/ .
COPY --from=wasm-builder /out/engine /opt/teff-engine
ENV TEFF_PREBUILT_ENGINE_DIR=/opt/teff-engine
RUN npm run build:hosted

FROM rust:1.99.1-trixie@sha256:8a4e90c7946b74626488b1446f712c0fe0ed1a596cbd3d871684bc9c5433ae07 AS server-builder
ARG TARGETARCH
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY crates ./crates
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,id=teff-cargo-${TARGETARCH},target=/src/target \
    cargo build --locked --release -p teff-server --bin teff-server --no-default-features \
    && cp /src/target/release/teff-server /usr/local/bin/teff-server

FROM gcr.io/distroless/cc-debian13:nonroot@sha256:147226966a55b5d45e282d5c504872f2b0abcc2ef2a3a7eba44f8e175f872bdd AS runtime
COPY --from=server-builder /usr/local/bin/teff-server /usr/local/bin/teff-server
COPY --from=frontend-builder /src/crates/teff-desktop/ui/dist-hosted /usr/share/teff/ui
USER 65532:65532
EXPOSE 8080
HEALTHCHECK --interval=30s --timeout=3s --start-period=5s --retries=3 \
  CMD ["/usr/local/bin/teff-server", "healthcheck"]
ENTRYPOINT ["/usr/local/bin/teff-server"]
CMD ["serve"]
