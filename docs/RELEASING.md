# Releasing Proton Sift

A release is a `v<version>` tag on `main`. The release workflow checks the versions, builds everything and publishes it with the matching entry of `CHANGELOG.md`.

1. Set the version in `Cargo.toml`, `packaging/PKGBUILD` and `ios/project.yml`. Raise `CURRENT_PROJECT_VERSION` there too. Run `cargo update --workspace`.
2. Add a `## <version>` entry to `CHANGELOG.md`.
3. Rehearse: run the Release workflow by hand. It builds everything and publishes nothing.
4. Tag the commit on `main` and push the tag:

   ```sh
   git tag -a v0.1.0 -m "Proton Sift 0.1.0"
   git push origin v0.1.0
   ```

| File | From |
|---|---|
| `proton-sift-<version>-android.apk` | Signed with the release key |
| `proton-sift-<version>-ios.ipa` | Not signed. SideStore or AltStore sign it with your own Apple ID |
| `.deb`, `.rpm` | `scripts/package-linux.sh`, on Ubuntu 24.04. Not signed |
| `.msi`, `-windows.zip` | `scripts/build-windows.sh`. Not signed, so Windows warns about it |
| `proton-sift-<version>-sbom.cdx.json` | A CycloneDX list of every crate in `Cargo.lock` |
| `SHA256SUMS` | Checksums of all of them |

GitHub also keeps a signed record of the run that built each file. After publishing, the workflow downloads the release, verifies every file and installs the `.deb` in a clean Ubuntu. The AUR packages wait for that. These steps are shared by the apps and live in [proton-rs](https://github.com/narrrl/proton-rs/tree/main/.github/actions).

To check a download yourself, for each release after 0.1.3:

```sh
sha256sum --check --ignore-missing SHA256SUMS
gh attestation verify proton-sift_*_amd64.deb --repo narrrl/proton-sift
```

## Secrets and variables

| Name | Holds |
|---|---|
| `RELEASE_KEYSTORE_BASE64`, `RELEASE_STORE_PASSWORD`, `RELEASE_KEY_ALIAS`, `RELEASE_KEY_PASSWORD` | The Android key from `~/Keys/proton-sift`. Android installs an update only when it has the same key, so keep a backup |
| `AUR_SSH_PRIVATE_KEY` | The key of the AUR account. The variable `PUBLISH_AUR` must be `true` too |
| `MACOS_RUNNER` (variable) | Another runner for iOS, such as `macos-15-intel`, when GitHub has no Apple silicon free |
