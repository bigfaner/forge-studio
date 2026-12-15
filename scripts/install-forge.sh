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

cargo install --path "${repo_root}/crates/forge-cli" --locked --force "$@"

installed="${CARGO_HOME:-${HOME}/.cargo}/bin/forge"
echo "Installed: ${installed} ($("${installed}" version))"

resolved="$(command -v forge || true)"
if [[ -n "${resolved}" && "${resolved}" != "${installed}" ]]; then
    echo "warning: 'forge' in PATH currently resolves to ${resolved} instead of ${installed}" >&2
fi
