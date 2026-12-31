#!/usr/bin/env bash
# Build Anyset.app for iOS using the bundler that ships with the pinned Rune revision.
#
#   scripts/ios-build.sh                       Debug build for the iOS Simulator
#   scripts/ios-build.sh --install             ...then install and launch on the booted Simulator
#   scripts/ios-build.sh --release --install   Optimized Simulator build
#
# Extra flags pass through to Rune's scripts/ios-app, including the device and signing ones
# (--target device, --sign, --provisioning-profile, --ipa).
set -euo pipefail

REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
export PATH="$HOME/.cargo/bin:$PATH"

# Resolve Rune's checkout through Cargo so the bundler always matches the pin in Cargo.lock.
RUNE_MANIFEST="$(
  cargo metadata --locked --format-version 1 --manifest-path "$REPO_ROOT/Cargo.toml" |
    python3 -c 'import json, sys; print(next(p["manifest_path"] for p in json.load(sys.stdin)["packages"] if p["name"] == "rune"))'
)"
RUNE_ROOT="$(cd "$(dirname "$RUNE_MANIFEST")/../.." && pwd)"

exec bash "$RUNE_ROOT/scripts/ios-app" \
  --manifest-path "$REPO_ROOT/Cargo.toml" \
  --package anyset-app \
  --name Anyset \
  --bundle-id app.anyset.ios \
  --icon "$REPO_ROOT/assets/brand/anyset-app-icon-1024.png" \
  "$@"
