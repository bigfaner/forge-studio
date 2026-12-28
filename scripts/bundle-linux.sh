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

cd "$repo_root/crates/forge-ui"

command -v cargo-bundle >/dev/null 2>&1 || cargo install cargo-bundle --locked

cargo build --release -p forge-cli

cargo bundle --release --format deb "$@"

if [ ! -d "$deb_dir/data" ]; then
    echo "error: $deb_dir/data not found; expected deb output" >&2
    exit 1
fi

install -m 755 "$forge" "$deb_dir/data/usr/bin/forge"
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
