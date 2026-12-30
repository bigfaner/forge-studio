#!/usr/bin/env bash
set -euo pipefail

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
version="$(sed -n 's/^version = "\(.*\)"$/\1/p' "$repo_root/Cargo.toml" | head -n 1)"
arch="$(rustc -vV | sed -n 's/^host: //p' | cut -d- -f1)"
case "$arch" in
    x86_64) arch=amd64 ;;
    aarch64) arch=arm64 ;;
    x86) arch=i386 ;;
    arm) arch=armhf ;;
esac
deb_dir="$repo_root/target/release/bundle/deb/forge-studio_${version}_${arch}"
deb="$deb_dir.deb"
forge="$repo_root/target/release/forge"
ast_grep_version="0.51.4"

case "$arch" in
    amd64)
        ast_grep_asset="app-x86_64-unknown-linux-musl.zip"
        ast_grep_sha256="10a99323a6318be293dcbc3e4b796a51594153251e0731befe07d6242044b88a"
        ;;
    arm64)
        ast_grep_asset="app-aarch64-unknown-linux-musl.zip"
        ast_grep_sha256="dd80e9d76ba86a3e4fe038eeaeec1d97392d29db158a69cd1dc2d5e0768d9c48"
        ;;
    *)
        echo "error: unsupported Linux architecture for ast-grep: $arch" >&2
        exit 1
        ;;
esac

cd "$repo_root/crates/forge-ui"

command -v cargo-bundle >/dev/null 2>&1 || cargo install cargo-bundle --locked

cargo build --release -p forge-cli

cargo bundle --release --format deb "$@"

if [ ! -d "$deb_dir/data" ]; then
    echo "error: $deb_dir/data not found; expected deb output" >&2
    exit 1
fi

ast_grep_tmp="$(mktemp -d)"
cleanup_ast_grep() {
    rm -rf "$ast_grep_tmp"
}
trap cleanup_ast_grep EXIT

ast_grep_zip="$ast_grep_tmp/$ast_grep_asset"
curl -fsSL -o "$ast_grep_zip" "https://github.com/ast-grep/ast-grep/releases/download/${ast_grep_version}/${ast_grep_asset}"
actual_sha256="$(sha256sum "$ast_grep_zip" | awk '{print $1}')"
if [ "$actual_sha256" != "$ast_grep_sha256" ]; then
    echo "error: ast-grep SHA-256 mismatch: expected $ast_grep_sha256, got $actual_sha256" >&2
    rm -rf "$ast_grep_tmp"
    exit 1
fi
unzip -q -j "$ast_grep_zip" "ast-grep" -d "$ast_grep_tmp/out"

install -m 755 "$forge" "$deb_dir/data/usr/bin/forge"
install -Dm 755 "$ast_grep_tmp/out/ast-grep" "$deb_dir/data/usr/lib/forge-studio/ast-grep"
(
    cd "$deb_dir/data"
    find . -type f -exec md5sum {} + | sed 's|\([0-9a-f]\{32\}\) [ *]\./|\1  |' > "$deb_dir/control/md5sums"
)
installed_size="$(find "$deb_dir/data" -type f -printf '%s\n' | awk '{ total += $1 } END { print int((total + 1023) / 1024) }')"
sed -i "s/^Installed-Size: .*/Installed-Size: $installed_size/" "$deb_dir/control/control"
(
    cd "$deb_dir"
    tar -czf control.tar.gz --owner=0 --group=0 -C control .
    tar -czf data.tar.gz --owner=0 --group=0 -C data .
    rm -f "$deb"
    ar rc "$deb" debian-binary control.tar.gz data.tar.gz
)
