<p align="center"><img src="images/icon-512.png" width="128" alt=""></p>

# Proton Sift

See what fills your Proton Drive. Sift reads the names, sizes and dates in your Drive and shows where the space went, on Android, iOS, Linux and Windows.

This is an unofficial app. It is not made or endorsed by Proton.

> **Status:** early development. The app only reads so far: overview, space map, big chunks, duplicates and computers. Cleaning up comes next.

## Privacy

- Files are never downloaded, only their metadata.
- The index is one encrypted file. Its key is in your system's key store.
- Lock, erase or sign out at any time, and nothing readable stays.

[docs/PRIVACY.md](docs/PRIVACY.md) has the details and the limits.

## Try it without an account

```sh
cargo run -p sift-desktop -- --demo
```

## Build

| For | Command | Needs |
|---|---|---|
| Linux, Windows | `cargo build --release -p sift-desktop` | Rust 1.96, on Linux also `libdbus` |
| Android | `scripts/mobile.sh android` | JDK 17, the Android SDK and NDK, `cargo-ndk` |
| iOS | `scripts/mobile.sh ios` | macOS with Xcode, `xcodegen` |

On Linux, `sudo packaging/install.sh /` installs the build with its menu entry and the polkit policy that lets Sift ask for your password before it unlocks.

Tests: `cargo test --workspace`. The tests in `e2e/` run the engine against a local server and need its source next to this repository.

## Structure

| Crate | Does |
|---|---|
| `sift-core` | The index and everything computed from it. No network, no disk |
| `sift-drive` | Sign-in, scanning, the encrypted file, locking |
| `sift-bridge` | The interface of the Android and iOS apps |
| `sift-desktop` | The app for Linux and Windows |

## License

The Rust crates are under the [MIT license](LICENSE). The [Android](android/LICENSE.md) and [iOS](ios/LICENSE.md) apps are under GPL-3.0-or-later. [NOTICE.md](NOTICE.md) names the work of others.
