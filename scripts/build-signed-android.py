#!/usr/bin/env python3
"""Build the signed release APK with the key kept outside the checkout.

The signing profile is a JSON file naming the keystore (relative to the
profile), its alias and its passwords, as the release workflow's secrets hold
them. Both files must be readable only by their owner.
"""

import argparse
import json
import os
from pathlib import Path
import subprocess


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--signing-config", type=Path,
                        default=Path.home() / "Keys/proton-sift/release.json",
                        help="Signing profile (default: ~/Keys/proton-sift/release.json)")
    args = parser.parse_args()
    profile = args.signing_config.expanduser().resolve()
    if not profile.is_file():
        parser.error(f"Signing profile does not exist: {profile}")
    config = json.loads(profile.read_text())
    store = (profile.parent / config["keystore"]).resolve()
    if not store.is_file():
        parser.error(f"Keystore does not exist: {store}")
    for path in (profile, store):
        if os.name == "posix" and path.stat().st_mode & 0o077:
            parser.error(f"{path} must be readable only by its owner (mode 600)")
    env = os.environ.copy()
    env.update({
        "PS_ANDROID_KEYSTORE": str(store),
        "PS_ANDROID_STORE_PASSWORD": config["store_password"],
        "PS_ANDROID_KEY_ALIAS": config["alias"],
        "PS_ANDROID_KEY_PASSWORD": config["key_password"],
    })
    root = Path(__file__).resolve().parent.parent
    # No secrets on the command line; mobile.sh runs Gradle without a daemon
    # or configuration cache that would keep them.
    subprocess.run([str(root / "scripts/mobile.sh"), "android-release"], cwd=root, env=env, check=True)
    print(f"Signed release APK: {root / 'android/app/build/outputs/apk/release/app-release.apk'}")


if __name__ == "__main__":
    try:
        main()
    except subprocess.CalledProcessError as error:
        raise SystemExit(error.returncode) from None
