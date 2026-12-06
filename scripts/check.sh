#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
START_MS=$(python3 -c 'import time; print(int(time.time()*1000))')

TMP_DIR="$(mktemp -d)"
trap 'rm -rf "$TMP_DIR"' EXIT

run_lane() {
  local name="$1"
  local cmd="$2"
  local t0
  t0=$(python3 -c 'import time; print(int(time.time()*1000))')
  if bash -euo pipefail -c "$cmd" >"$TMP_DIR/$name.log" 2>&1; then
    local t1
    t1=$(python3 -c 'import time; print(int(time.time()*1000))')
    printf "  [PASS] %-22s %6dms\n" "$name" "$((t1 - t0))" >"$TMP_DIR/$name.status"
    return 0
  else
    local t1
    t1=$(python3 -c 'import time; print(int(time.time()*1000))')
    printf "  [FAIL] %-22s %6dms\n" "$name" "$((t1 - t0))" >"$TMP_DIR/$name.status"
    return 1
  fi
}

echo "Running parallel test & lint suite (fast-test-hash + strict clippy + web lint/build)..."

pids=()
lanes=(rust-test rust-clippy web-lint-build)

run_lane rust-test "cd '$ROOT_DIR/server' && cargo test --locked --features fast-test-hash" &
pids+=($!)

run_lane rust-clippy "cd '$ROOT_DIR/server' && CARGO_TARGET_DIR='$ROOT_DIR/server/target-clippy' cargo clippy --all-targets --all-features --locked -- -D warnings" &
pids+=($!)

run_lane web-lint-build "cd '$ROOT_DIR/web' && npm run lint && npm run build" &
pids+=($!)

FAILED=0
for i in "${!pids[@]}"; do
  if ! wait "${pids[$i]}"; then
    FAILED=1
  fi
done

for lane in "${lanes[@]}"; do
  if [[ -f "$TMP_DIR/$lane.status" ]]; then
    cat "$TMP_DIR/$lane.status"
  else
    echo "  [FAIL] $lane (no status recorded)"
    FAILED=1
  fi
done

END_MS=$(python3 -c 'import time; print(int(time.time()*1000))')
echo "Total wall time: $((END_MS - START_MS))ms"

if [[ "$FAILED" -ne 0 ]]; then
  echo ""
  echo "=== Failure Logs ==="
  for lane in "${lanes[@]}"; do
    if [[ -f "$TMP_DIR/$lane.status" ]] && grep -q "\[FAIL\]" "$TMP_DIR/$lane.status"; then
      echo "--- $lane ---"
      cat "$TMP_DIR/$lane.log"
    fi
  done
  exit 1
fi
