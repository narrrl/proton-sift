#!/usr/bin/env bash
# Cross-compile the desktop app for Windows on Linux and pack it:
#
#   dist/proton-sift-<version>-x86_64-windows.zip   runs from any folder
#   dist/proton-sift-<version>-x64.msi              the installer
#
# Needs mingw-w64, msitools with wixl, zip, and the Rust target
# x86_64-pc-windows-gnu.
set -euo pipefail
cd "$(dirname "$0")/.."
target=x86_64-pc-windows-gnu
version="$(sed -n 's/^version = "\([^"]*\)"/\1/p' Cargo.toml | head -n1)"
cargo build --release --locked --target "$target" -p sift-desktop --bin proton-sift
payload="$PWD/dist/windows"
mkdir -p "$payload"
install -m755 "target/$target/release/proton-sift.exe" "$payload/proton-sift.exe"
x86_64-w64-mingw32-strip "$payload/proton-sift.exe"
install -m644 LICENSE "$payload/LICENSE.txt"
install -m644 NOTICE.md "$payload/NOTICE.txt"
# Everything it loads has to come with Windows itself.
if x86_64-w64-mingw32-objdump -p "$payload/proton-sift.exe" | grep -iE 'DLL Name: (lib|zlib)'; then
  echo "The app needs a DLL that Windows does not have" >&2
  exit 1
fi
rm -f "dist/proton-sift-$version-x86_64-windows.zip" "dist/proton-sift-$version-x64.msi"
(cd "$payload" && zip -q9 "../proton-sift-$version-x86_64-windows.zip" proton-sift.exe LICENSE.txt NOTICE.txt)
wixl --arch x64 -D "Version=$version" -D "Win64=yes" -D "Payload=$payload" \
  -D "IconFile=$PWD/packaging/windows/proton-sift.ico" \
  -o "dist/proton-sift-$version-x64.msi" packaging/windows/proton-sift.wxs
ls -l dist/proton-sift-"$version"-*
