<p align="center"><img src="images/icon-512.png" width="128" alt=""></p>

# Proton Sift

See what fills your Proton Drive, and clean it up. Sift reads the names, sizes and dates in your Drive and shows where the space went, on Android, iOS, Linux and Windows.

This is an unofficial app. It is not made or endorsed by Proton.

> **Status:** early development, without a release so far. Try it on files you can spare first.

| ![The space map](images/screenshots/folder.png) | ![Big chunks](images/screenshots/chunks.png) |
|---|---|

## What it does

- **Space map:** every folder as an area as big as what it holds. Create, rename and move folders on it, or select several things and move them to the trash together.
- **Big chunks:** what would free the most space and is least likely to be missed, with the reason. Empty folders too.
- **Duplicates:** files and whole folders with the same content, found by the checksums Proton keeps. Sift suggests which copy to keep.
- **Older versions:** how much they use, and a way to delete them.
- **Computers:** the size and last sync of each one in your Drive. Rename or remove them.
- **Trash:** restore, delete for good, or empty it.

## How it cleans up

- Cleaning up only moves things to the trash, and you can undo it.
- Before each change Sift reads the latest state of your Drive. It leaves alone what was moved or changed since you looked.
- One copy of each duplicate always stays. Copies on computers, in Photos and shared ones are never ticked by themselves.
- Only three things are permanent: deleting from the trash, deleting older versions and removing a computer. Each asks first and says what is lost.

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

`scripts/package-linux.sh` builds the deb and rpm, `scripts/build-windows.sh` the Windows installer on Linux, and `makepkg -fi` in `packaging/` an Arch package. [docs/RELEASING.md](docs/RELEASING.md) describes a release.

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
