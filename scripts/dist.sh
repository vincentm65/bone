#!/usr/bin/env bash
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
cd "$root"
features=(--no-default-features)
prefix=bone
if [ "${1:-}" = "--gui" ]; then
  features=(--features gui)
  prefix=bone-gui
fi
cargo build --release --locked -p bone "${features[@]}"
version="$(target/release/bone --version | awk '{print $2}')"
target="$(rustc -vV | sed -n 's/^host: //p')"
name="$prefix-$version-$target"
stage="dist/$name"
rm -rf "$stage"
mkdir -p "$stage"
cp target/release/bone README.md "$stage/"
cp -r docs "$stage/docs"
tar -C dist -czf "dist/$name.tar.gz" "$name"
rm -rf "$stage"
echo "dist/$name.tar.gz"
