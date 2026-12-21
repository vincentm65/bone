#!/usr/bin/env bash
set -euo pipefail

mode=${1:-tui}
case $mode in
  tui | gui | both) ;;
  *)
    echo "usage: scripts/fresh.sh [tui|gui|both]" >&2
    echo "  BONE_BIN=path  run this bone (default: a fresh debug build)" >&2
    echo "  CATALOG=dir|url  use this catalog instead of the published one" >&2
    echo "  KEEP=1  keep the throwaway config afterwards" >&2
    exit 2
    ;;
esac

repo=$(cd "$(dirname "$0")/.." && pwd)
if [ -z "${BONE_BIN:-}" ]; then
  cargo build -q -p bone --manifest-path "$repo/Cargo.toml"
  BONE_BIN=$repo/target/debug/bone
fi

dir=$(mktemp -d "${TMPDIR:-/tmp}/bone-fresh.XXXXXX")
sock=$dir/bone.sock
mkdir -p "$dir/config"
if [ -n "${CATALOG:-}" ]; then
  printf '{"catalog":{"url":"%s"}}\n' "$CATALOG" >"$dir/config/settings.json"
fi

unset BONE_BASE_URL BONE_MODEL BONE_API_KEY BONE_REASONING_EFFORT BONE_SYSTEM_PROMPT
export BONE_CONFIG_DIR=$dir/config BONE_DATA_DIR=$dir/data

"$BONE_BIN" --headless --listen "$sock" --exit-idle >"$dir/core.log" 2>&1 &
core=$!
cleanup() {
  kill "$core" 2>/dev/null || true
  wait "$core" 2>/dev/null || true
  if [ -n "${KEEP:-}" ]; then echo "kept $dir" >&2; else rm -rf "$dir"; fi
}
trap cleanup EXIT

for _ in $(seq 100); do
  [ -S "$sock" ] && break
  kill -0 "$core" 2>/dev/null || { cat "$dir/core.log" >&2; exit 1; }
  sleep 0.1
done

if [ "$mode" != tui ]; then
  "$BONE_BIN" --gui --connect "$sock" &
  gui=$!
fi
if [ "$mode" = gui ]; then
  wait "$gui"
else
  "$BONE_BIN" --connect "$sock"
fi
