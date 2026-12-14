#!/bin/sh
# SPDX-License-Identifier: AGPL-3.0-or-later
# Builds "Proton Mail Bridge JMAP.app" from a release build. Run on macOS:
#   cargo build --release -p proton-mail-bridge-jmap-desktop
#   sh packaging/macos/make-app.sh
set -eu
VERSION=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
APP="target/release/Proton Mail Bridge JMAP.app"
rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS"
cp target/release/proton-mail-bridge-jmap-desktop "$APP/Contents/MacOS/"
sed "s/__VERSION__/$VERSION/g" packaging/macos/Info.plist > "$APP/Contents/Info.plist"
# Ad-hoc signature so Gatekeeper lets the local user run it; sign with your
# own Developer ID for distribution.
codesign --force --sign - "$APP" 2>/dev/null || true
echo "Built $APP"
