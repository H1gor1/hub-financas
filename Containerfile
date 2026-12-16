FROM docker.io/library/node:24-trixie-slim AS assets
WORKDIR /build
COPY package.json package-lock.json ./
RUN npm ci
COPY vite.config.ts tsconfig.json ./
COPY resources/ resources/
COPY public/ public/
RUN npm run build

FROM docker.io/library/rust:1.100.1-trixie AS rust-build
WORKDIR /build
COPY Cargo.toml Cargo.lock build.rs ./
COPY crates/ crates/
COPY database/ database/
COPY src/ src/
RUN cargo build --release --locked -p patrimonio -p patrimonio-mcp --bins

FROM docker.io/library/debian:trixie-slim
RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates curl tzdata \
    && rm -rf /var/lib/apt/lists/* \
    && groupadd --gid 10001 patrimonio \
    && useradd --uid 10001 --gid 10001 --no-create-home --shell /usr/sbin/nologin patrimonio \
    && install -d -o 10001 -g 10001 /app/storage
WORKDIR /app
COPY --from=rust-build /build/target/release/patrimonio /usr/local/bin/patrimonio
COPY --from=rust-build /build/target/release/patrimonio-mcp /usr/local/bin/patrimonio-mcp
COPY --from=assets /build/public/ public/
COPY resources/views/ resources/views/

ENV APP_ENV=production APP_DEBUG=false SERVER_HOST=0.0.0.0 SERVER_PORT=8090
USER 10001:10001
EXPOSE 8090
HEALTHCHECK --interval=30s --timeout=5s --start-period=20s \
    CMD curl --fail --silent --show-error "http://127.0.0.1:${SERVER_PORT}/up" >/dev/null
ENTRYPOINT ["/usr/local/bin/patrimonio"]
