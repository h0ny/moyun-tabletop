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
      export DATABASE_URL="$2"
      shift 2
      ;;
    --port)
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

if [[ ! -d web/dist || "$REBUILD" -eq 1 ]]; then
  echo "[1/2] Building frontend static bundle (web/dist)..."
  (cd web && [[ -d node_modules ]] || npm ci)
  (cd web && npm run build)
fi

BIN="$ROOT_DIR/server/target/release/game-server"
if [[ ! -x "$BIN" || "$REBUILD" -eq 1 ]]; then
  echo "[2/2] Building Rust release server..."
  (cd server && cargo build --release)
fi

echo "Starting 墨韵棋社 server..."
exec "$BIN"
