#!/usr/bin/env bash
set -euo pipefail

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"

cd "$repo_root/crates/forge-ui"

command -v cargo-bundle >/dev/null 2>&1 || cargo install cargo-bundle --locked

cargo build --release -p forge-cli

cargo bundle --release --format exe "$@"

cp "$repo_root/target/release/forge.exe" "$repo_root/target/release/bundle/exe/forge.exe"
