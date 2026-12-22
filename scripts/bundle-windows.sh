#!/usr/bin/env bash
set -euo pipefail

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"

if ! command -v cargo >/dev/null 2>&1; then
    if [[ -x "${HOME}/.cargo/bin/cargo" ]]; then
        export PATH="${HOME}/.cargo/bin:${PATH}"
    else
        echo "error: cargo not found in PATH or ${HOME}/.cargo/bin" >&2
        exit 1
    fi
fi

version="$(cargo pkgid --manifest-path "${repo_root}/Cargo.toml" -p forge-ui | sed 's/.*#//')"

cargo build --release --locked --manifest-path "${repo_root}/Cargo.toml" -p forge-ui "$@"

exe="${repo_root}/target/release/forge-studio.exe"
out_dir="${repo_root}/target/release/bundle/win"
zip="${out_dir}/forge-studio-${version}-windows-x86_64.zip"

mkdir -p "${out_dir}"
rm -f "${zip}"
powershell.exe -NoProfile -Command "Compress-Archive -Path '${exe//\'/\'\'}' -DestinationPath '${zip//\'/\'\'}'"

echo "Bundled: ${zip}"
