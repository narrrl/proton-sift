#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
cargo build --locked -p sift-bridge --features bindgen
case "$(uname)" in
  Darwin) lib=target/debug/libsift_bridge.dylib ;;
  Linux) lib=target/debug/libsift_bridge.so ;;
  *) echo "Use a Linux or macOS build host" >&2; exit 1 ;;
esac
generate() {
  target/debug/sift-bindgen generate --no-format --metadata-no-deps --language "$1" --out-dir "$2" "$lib"
}
version="$(sed -n 's/^version = "\([^"]*\)"/\1/p' Cargo.toml | head -n1)"
android_libs() {
  generate kotlin android/app/build/generated/bridge
  cargo ndk --platform 30 -t arm64-v8a -t x86_64 -o android/app/build/generated/jni build --locked --release -p sift-bridge
}
ios_project() {
  generate swift ios/build/generated
  # Only the static library: Xcode links it into the app, and linking the
  # cdylib for iOS fails. The deployment target matches ios/project.yml, so
  # C dependencies (aws-lc) are built against the same SDK floor.
  for target in "$@"; do
    IPHONEOS_DEPLOYMENT_TARGET=17.0 cargo rustc --locked -p sift-bridge --lib --release \
      --target "$target" --crate-type staticlib
  done
  (cd ios && xcodegen generate)
}
case "${1:-bindings}" in
  bindings)
    generate kotlin android/app/build/generated/bridge
    generate swift ios/build/generated ;;
  android)
    android_libs
    "${GRADLE:-gradle8}" -p android --no-daemon assembleDebug ;;
  # Signed when the PS_ANDROID_* variables name a keystore; see
  # scripts/build-signed-android.py. No configuration cache or daemon keeps
  # the signing environment.
  android-release)
    android_libs
    "${GRADLE:-gradle8}" -p android --no-daemon --no-configuration-cache assembleRelease ;;
  # The simulator runs what the Mac itself runs. "-" signs without an account:
  # an app without any signature may not use the keychain.
  ios)
    if [ "$(uname -m)" = arm64 ]; then sim=aarch64-apple-ios-sim arch=arm64; else sim=x86_64-apple-ios arch=x86_64; fi
    ios_project aarch64-apple-ios "$sim"
    xcodebuild -project ios/ProtonSift.xcodeproj -scheme ProtonSift -sdk iphonesimulator -destination 'generic/platform=iOS Simulator' \
      -derivedDataPath ios/build/DerivedData ARCHS="$arch" CODE_SIGN_STYLE=Manual CODE_SIGN_IDENTITY=- build ;;
  # Start the build of `ios` in a simulator. Fail if it does not stay up, or
  # does not get as far as asking the keychain for a session.
  ios-launch)
    device="$(xcrun simctl list devices available | sed -nE 's/^ +iPhone.*\(([0-9A-F-]{36})\).*/\1/p' | head -n1)"
    [ -n "$device" ] || { echo "No iPhone simulator is installed" >&2; exit 1; }
    xcrun simctl bootstatus "$device" -b >/dev/null
    xcrun simctl install "$device" ios/build/DerivedData/Build/Products/Debug-iphonesimulator/ProtonSift.app
    mkdir -p dist
    said="$PWD/dist/ios-launch.txt"
    rm -f "$said"
    pid="$(xcrun simctl launch --stderr="$said" "$device" io.narl.protonsift | sed 's/.*: //')"
    sleep 20
    xcrun simctl io "$device" screenshot dist/ios-launch.png
    kill -0 "$pid" || { echo "The app stopped after its start" >&2; exit 1; }
    grep -q "Sift started" "$said" || { echo "The app did not get past its start" >&2; cat "$said" >&2; exit 1; } ;;
  # Unsigned: SideStore and AltStore re-sign it with the viewer's own Apple ID.
  ipa)
    ios_project aarch64-apple-ios
    xcodebuild -project ios/ProtonSift.xcodeproj -scheme ProtonSift -configuration Release \
      -sdk iphoneos -destination 'generic/platform=iOS' -derivedDataPath ios/build/DerivedData \
      CODE_SIGNING_ALLOWED=NO CODE_SIGNING_REQUIRED=NO CODE_SIGN_IDENTITY= build
    stage=ios/build/ipa
    rm -rf "$stage"
    mkdir -p "$stage/Payload" dist
    cp -R ios/build/DerivedData/Build/Products/Release-iphoneos/ProtonSift.app "$stage/Payload/"
    rm -f "dist/proton-sift-$version-ios.ipa"
    (cd "$stage" && zip -qry "../../../dist/proton-sift-$version-ios.ipa" Payload) ;;
  *) echo "Usage: scripts/mobile.sh [bindings|android|android-release|ios|ios-launch|ipa]" >&2; exit 1 ;;
esac
