#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
REBUILD=0

while [[ $# -gt 0 ]]; do
  case "$1" in
    --rebuild)
      REBUILD=1
      shift
      ;;
    --postgres)
      if [[ $# -lt 2 || -z "${2:-}" ]]; then
        echo "Error: --postgres requires a connection URL argument" >&2
        exit 1
      fi
      export DATABASE_URL="$2"
      shift 2
      ;;
    --port)
      if [[ $# -lt 2 || ! "${2:-}" =~ ^[0-9]+$ || "$2" -lt 1 || "$2" -gt 65535 ]]; then
        echo "Error: --port requires a valid TCP port (1-65535)" >&2
        exit 1
      fi
      export PORT="$2"
      shift 2
      ;;
    -h|--help)
      echo "Usage: ./scripts/start.sh [--rebuild] [--port 3000] [--postgres postgres://...]"
      exit 0
      ;;
    *)
      echo "Unknown option: $1" >&2
      exit 1
      ;;
  esac
done

cd "$ROOT_DIR"

WEB_STALE=0
if [[ ! -f web/dist/index.html ]] || [[ -n "$(find web/src web/public web/index.html web/room.html -type f -newer web/dist/index.html 2>/dev/null | head -n 1)" ]]; then
  WEB_STALE=1
fi

if [[ "$WEB_STALE" -eq 1 || "$REBUILD" -eq 1 ]]; then
  echo "[1/2] Building frontend static bundle (web/dist)..."
  (cd web && [[ -d node_modules ]] || npm ci)
  (cd web && npm run build)
fi

BIN="$ROOT_DIR/server/target/release/game-server"
BIN_STALE=0
if [[ ! -x "$BIN" ]] || [[ -n "$(find server/src server/migrations server/Cargo.toml -type f -newer "$BIN" 2>/dev/null | head -n 1)" ]]; then
  BIN_STALE=1
fi

if [[ "$BIN_STALE" -eq 1 || "$REBUILD" -eq 1 ]]; then
  echo "[2/2] Building Rust release server..."
  (cd server && cargo build --release --locked)
fi

echo "Starting 墨韵棋社 server..."
exec "$BIN"
