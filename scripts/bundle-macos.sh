#!/usr/bin/env bash
set -euo pipefail

install_app=0
bundle_args=()
for arg in "$@"; do
    case "$arg" in
        --install)
            install_app=1
            ;;
        *)
            bundle_args+=("$arg")
            ;;
    esac
done

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
bundle_dir="$repo_root/target/release/bundle"
app="$bundle_dir/osx/Forge Studio.app"
dmg="$bundle_dir/dmg/Forge Studio.dmg"
forge="$repo_root/target/release/forge"

cd "$repo_root/crates/forge-ui"

command -v cargo-bundle >/dev/null 2>&1 || cargo install cargo-bundle --locked

cargo build --release -p forge-cli

cargo bundle --release ${bundle_args[@]+"${bundle_args[@]}"}

if [ -d "$app" ]; then
    if [ -d "$app/Contents/_CodeSignature" ]; then
        echo "warning: $app is signed; re-sign app and dmg after injecting forge" >&2
    fi
    install -m 755 "$forge" "$app/Contents/MacOS/forge"
fi

if [ -f "$dmg" ]; then
    tmp="$(mktemp -d)"
    mount="$tmp/mnt"
    cleanup() {
        hdiutil detach "$mount" -quiet >/dev/null 2>&1 || true
        rm -rf "$tmp"
    }
    trap cleanup EXIT

    hdiutil convert "$dmg" -format UDRW -o "$tmp/rw.dmg" -quiet
    mkdir -p "$mount"
    hdiutil attach "$tmp/rw.dmg" -mountpoint "$mount" -nobrowse -quiet
    install -m 755 "$forge" "$mount/Forge Studio.app/Contents/MacOS/forge"
    hdiutil detach "$mount" -quiet
    hdiutil convert "$tmp/rw.dmg" -format UDZO -o "$dmg" -ov -quiet
fi

if [ "$install_app" -eq 1 ]; then
    if [ ! -d "$app" ]; then
        echo "error: app bundle not found at $app" >&2
        exit 1
    fi
    install_dir="${INSTALL_DIR:-/Applications}"
    installed_app="$install_dir/Forge Studio.app"
    mkdir -p "$install_dir"
    rm -rf "$installed_app"
    cp -R "$app" "$install_dir/"
    xattr -cr "$installed_app"
    codesign --force --deep --sign - "$installed_app"
    echo "Installed: $installed_app"
fi
