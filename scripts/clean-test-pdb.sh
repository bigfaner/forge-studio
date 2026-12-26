#!/usr/bin/env bash
set -euo pipefail

older_than_days="${1:-0}"

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
target_root="${CARGO_TARGET_DIR:-${repo_root}/target}"

if [[ ! -d "${target_root}" ]]; then
    echo "No stranded test PDB found under ${target_root}"
    exit 0
fi

stale="$(find "${target_root}" -type f -name '*.pdb' -path '*/build/*/*/out/*' -mtime "+${older_than_days}" 2>/dev/null || true)"
if [[ -z "${stale}" ]]; then
    echo "No stranded test PDB found under ${target_root}"
    exit 0
fi

freed="$(echo "${stale}" | xargs du -cb | tail -n 1 | cut -f1)"
echo "${stale}" | xargs rm -f
printf 'Removed %s PDB file(s), freed %.1f GB\n' "$(echo "${stale}" | wc -l)" "$(echo "${freed}" | awk '{ print $1 / 1073741824 }')"
