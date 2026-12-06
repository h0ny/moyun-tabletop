# syntax=docker/dockerfile:1.7

# Stage 1: Build static TypeScript/Vite frontend (including Blender GLBs & SVG brand assets)
FROM node:22-slim AS web-builder
WORKDIR /app/web
COPY web/package.json web/package-lock.json ./
RUN --mount=type=cache,target=/root/.npm npm ci
COPY web/ ./
RUN npm run build

# Stage 2: Build single Rust release binary (SQLite + PostgreSQL rustls drivers compiled in)
FROM rust:1.87-slim-bookworm AS server-builder
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates && rm -rf /var/lib/apt/lists/*
WORKDIR /app/server
COPY server/Cargo.toml server/Cargo.lock ./
COPY server/migrations ./migrations
COPY server/src ./src
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/app/server/target \
    cargo build --release --locked && \
    cp /app/server/target/release/game-server /tmp/game-server

# Stage 3: Minimal non-root runtime image
FROM debian:bookworm-slim AS runtime
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates curl && rm -rf /var/lib/apt/lists/* && \
    groupadd --system --gid 10001 appuser && \
    useradd --system --uid 10001 --gid 10001 --home-dir /app --shell /usr/sbin/nologin appuser
WORKDIR /app
COPY --from=server-builder /tmp/game-server /app/game-server
COPY --from=web-builder /app/web/dist /app/web/dist
RUN mkdir -p /app/data && chown -R appuser:appuser /app

ENV HOST=0.0.0.0 \
    PORT=3000 \
    DATA_DIR=/app/data \
    WEB_DIST_DIR=/app/web/dist

USER appuser
EXPOSE 3000

HEALTHCHECK --interval=30s --timeout=3s --start-period=15s --retries=3 \
  CMD curl -fsS "http://127.0.0.1:${PORT:-3000}/healthz" || exit 1

ENTRYPOINT ["/app/game-server"]
