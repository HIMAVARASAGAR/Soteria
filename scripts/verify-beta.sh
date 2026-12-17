#!/bin/bash
# Run from any directory on the host that will produce the release binary.
set -euo pipefail
cd "$(dirname "$0")/.."
[[ "$(uname -sm)" == "Darwin arm64" ]] || { echo "Requires an Apple Silicon Mac" >&2; exit 1; }
export MACOSX_DEPLOYMENT_TARGET=11.0
export CARGO_TARGET_DIR="$PWD/target/beta"
export CARGO_ENCODED_RUSTFLAGS="--remap-path-prefix=$HOME=/build"$'\x1f'"--remap-path-prefix=$PWD=/src"
export CFLAGS="-ffile-prefix-map=$HOME=/build"
cargo fmt --all --check
cargo clippy --workspace --target aarch64-apple-darwin --all-targets --locked --release -- -D warnings
cargo test --workspace --target aarch64-apple-darwin --locked --release
cargo build --workspace --target aarch64-apple-darwin --locked --release
