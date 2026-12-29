#!/usr/bin/env bash
set -euo pipefail

dry_run=0
allow_dirty=0
branch="main"
remote="origin"
while [ "$#" -gt 0 ]; do
    case "$1" in
        --dry-run) dry_run=1 ;;
        --allow-dirty) allow_dirty=1 ;;
        --branch) branch="$2"; shift ;;
        --remote) remote="$2"; shift ;;
        *)
            echo "usage: $0 [--dry-run] [--allow-dirty] [--branch <name>] [--remote <name>]" >&2
            exit 2
            ;;
    esac
    shift
done

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$repo_root"

die() {
    echo "error: $*" >&2
    exit 1
}

version="$(awk '/^\[workspace\.package\]/{in_pkg=1; next} /^\[/{in_pkg=0} in_pkg && /^version[[:space:]]*=/{gsub(/"/, "", $3); print $3; exit}' Cargo.toml)"
[[ "$version" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] || die "Cargo.toml [workspace.package] version not found or not MAJOR.MINOR.PATCH: '$version'"

git ls-files --error-unmatch .github/workflows/release-studio.yml >/dev/null 2>&1 \
    || die ".github/workflows/release-studio.yml is not tracked; the tag push would trigger nothing"

current="$(git symbolic-ref --quiet --short HEAD)" || die "detached HEAD; checkout $branch first"
[ "$current" = "$branch" ] || die "on branch '$current', expected '$branch' (pass --branch to release from another branch)"

dirty="$(git status --porcelain --untracked-files=no)"
if [ -n "$dirty" ] && [ "$allow_dirty" -eq 0 ]; then
    printf '%s\n' "$dirty" >&2
    die "tracked files have uncommitted changes (pass --allow-dirty to ignore)"
fi

head="$(git rev-parse HEAD)"
remote_head="$(git ls-remote "$remote" "refs/heads/$branch" | cut -f1)"
[ "$remote_head" = "$head" ] || die "HEAD $head is not the tip of $remote/$branch (remote: '$remote_head'); push or pull first"

tag="v$version"
local_tag="$(git rev-parse --verify --quiet "refs/tags/$tag^{commit}" || true)"
remote_tag="$(git ls-remote "$remote" "refs/tags/$tag" "refs/tags/$tag^{}" \
    | awk -v t="refs/tags/$tag" '$2 == t {plain = $1} $2 == t "^{}" {peeled = $1} END {print peeled ? peeled : plain}')"

if [ "$local_tag" = "$head" ] && [ "$remote_tag" = "$head" ]; then
    echo "tag $tag already points at HEAD locally and on $remote; nothing to push (re-run the workflow from GitHub Actions if needed)"
    exit 0
fi

if [ -n "$remote_tag" ]; then
    echo "move $tag from $remote_tag to $head (branch $branch, $remote)"
else
    echo "create $tag at $head (branch $branch, $remote)"
fi
if [ "$dry_run" -eq 1 ]; then
    echo "dry run: no tag created or pushed"
    exit 0
fi

git tag -f -a "$tag" -m "Forge Studio $version" HEAD
git push --force "$remote" "refs/tags/$tag"
echo "pushed $tag; GitHub Actions 'Release forge-studio' will publish the release"
