# syntax=docker/dockerfile:1.7

# Stage 1: Build static TypeScript/Vite frontend (including Blender GLBs & SVG brand assets)
FROM node:22-slim AS web-builder
WORKDIR /app/web
COPY web/package.json web/package-lock.json ./
RUN npm ci
COPY web/ ./
RUN npm run build

# Stage 2: Build single Rust release binary (SQLite + PostgreSQL drivers compiled in)
FROM rust:1.86-slim-bookworm AS server-builder
RUN apt-get update && apt-get install -y --no-install-recommends pkg-config libssl-dev ca-certificates && rm -rf /var/lib/apt/lists/*
WORKDIR /app/server
COPY server/Cargo.toml server/Cargo.lock ./
COPY server/migrations ./migrations
COPY server/src ./src
RUN cargo build --release --locked

# Stage 3: Minimal runtime image
FROM debian:bookworm-slim AS runtime
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates curl && rm -rf /var/lib/apt/lists/*
WORKDIR /app
COPY --from=server-builder /app/server/target/release/game-server /app/game-server
COPY --from=web-builder /app/web/dist /app/web/dist

ENV HOST=0.0.0.0 \
    PORT=3000 \
    DATA_DIR=/app/data \
    WEB_DIST_DIR=/app/web/dist

VOLUME ["/app/data"]
EXPOSE 3000

HEALTHCHECK --interval=30s --timeout=3s --start-period=5s --retries=3 \
  CMD curl -fsS http://127.0.0.1:${PORT:-3000}/healthz || exit 1

ENTRYPOINT ["/app/game-server"]
