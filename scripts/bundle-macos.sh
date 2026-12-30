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
ast_grep_version="0.51.4"

host_arch="$(rustc -vV | sed -n 's/^host: //p' | cut -d- -f1)"
case "$host_arch" in
    aarch64|arm64)
        ast_grep_asset="app-aarch64-apple-darwin.zip"
        ast_grep_sha256="84f40ecf1732d4c3adf62a1a5e4b4d02f825f05cf82acdfcd71a85e7100fea2c"
        ;;
    x86_64)
        ast_grep_asset="app-x86_64-apple-darwin.zip"
        ast_grep_sha256="ac58607739258f84bcfa3ca1dac5cfff91f264135a9ade70893f4d2bae826ff3"
        ;;
    *)
        echo "error: unsupported macOS architecture for ast-grep: $host_arch" >&2
        exit 1
        ;;
esac

cd "$repo_root/crates/forge-ui"

command -v cargo-bundle >/dev/null 2>&1 || cargo install cargo-bundle --locked

cargo build --release -p forge-cli

cargo bundle --release ${bundle_args[@]+"${bundle_args[@]}"}

ast_grep_tmp="$(mktemp -d)"
cleanup_ast_grep() {
    rm -rf "$ast_grep_tmp"
}
trap cleanup_ast_grep EXIT

ast_grep_zip="$ast_grep_tmp/$ast_grep_asset"
curl -fsSL -o "$ast_grep_zip" "https://github.com/ast-grep/ast-grep/releases/download/${ast_grep_version}/${ast_grep_asset}"
actual_sha256="$(shasum -a 256 "$ast_grep_zip" | awk '{print $1}')"
if [ "$actual_sha256" != "$ast_grep_sha256" ]; then
    echo "error: ast-grep SHA-256 mismatch: expected $ast_grep_sha256, got $actual_sha256" >&2
    rm -rf "$ast_grep_tmp"
    exit 1
fi
unzip -q -j "$ast_grep_zip" "ast-grep" -d "$ast_grep_tmp/out"
ast_grep="$ast_grep_tmp/out/ast-grep"

if [ -d "$app" ]; then
    if [ -d "$app/Contents/_CodeSignature" ]; then
        echo "warning: $app is signed; re-sign app and dmg after injecting forge and ast-grep" >&2
    fi
    install -m 755 "$forge" "$app/Contents/MacOS/forge"
    install -m 755 "$ast_grep" "$app/Contents/MacOS/ast-grep"
fi

if [ -f "$dmg" ]; then
    (
        tmp="$(mktemp -d)"
        mount="$tmp/mnt"
        cleanup() {
            hdiutil detach "$mount" -quiet >/dev/null 2>&1 || true
            rm -rf "$tmp"
        }
        trap cleanup EXIT

        hdiutil convert "$dmg" -format UDRW -o "$tmp/rw.dmg" -quiet
        rw_mb="$(du -sm "$tmp/rw.dmg" | awk '{print $1}')"
        extra_mb="$(du -sm "$forge" "$ast_grep" | awk '{sum+=$1} END {print sum + 32}')"
        hdiutil resize -size "$((rw_mb + extra_mb))m" "$tmp/rw.dmg" -quiet
        mkdir -p "$mount"
        hdiutil attach "$tmp/rw.dmg" -mountpoint "$mount" -nobrowse -quiet
        install -m 755 "$forge" "$mount/Forge Studio.app/Contents/MacOS/forge"
        install -m 755 "$ast_grep" "$mount/Forge Studio.app/Contents/MacOS/ast-grep"
        hdiutil detach "$mount" -quiet
        hdiutil convert "$tmp/rw.dmg" -format UDZO -o "$dmg" -ov -quiet
    )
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
