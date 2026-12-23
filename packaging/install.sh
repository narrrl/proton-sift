#!/usr/bin/env bash
# The file layout of a Linux package. `sudo packaging/install.sh /` also works
# for trying a build out.
set -euo pipefail
root=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)
dest=${1:?Usage: packaging/install.sh DESTDIR [BINARY]}
binary=${2:-$root/target/release/proton-sift}
install -Dm755 "$binary" "$dest/usr/bin/proton-sift"
install -Dm644 "$root/packaging/io.narl.proton-sift.desktop" "$dest/usr/share/applications/io.narl.proton-sift.desktop"
install -Dm644 "$root/packaging/io.narl.proton-sift.policy" "$dest/usr/share/polkit-1/actions/io.narl.proton-sift.policy"
install -Dm644 "$root/images/logo.svg" "$dest/usr/share/icons/hicolor/scalable/apps/io.narl.proton-sift.svg"
install -Dm644 "$root/images/icon-512.png" "$dest/usr/share/icons/hicolor/512x512/apps/io.narl.proton-sift.png"
install -Dm644 "$root/LICENSE" "$dest/usr/share/licenses/proton-sift/LICENSE"
install -Dm644 "$root/NOTICE.md" "$dest/usr/share/licenses/proton-sift/NOTICE.md"
