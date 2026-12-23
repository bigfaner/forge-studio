#!/usr/bin/env bash
set -euo pipefail

cd "$(dirname "${BASH_SOURCE[0]}")/../crates/forge-ui"

command -v cargo-bundle >/dev/null 2>&1 || cargo install cargo-bundle --locked

cargo bundle --release --format deb "$@"
