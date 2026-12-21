#!/usr/bin/env bash
# SPDX-License-Identifier: AGPL-3.0-or-later
#
# Builds the macOS release, universal (Apple silicon and Intel):
#
#   Proton-Mail-Bridge-JMAP-<version>-macos.dmg
#       "Proton Mail Bridge JMAP.app", the menu-bar app, beside an
#       Applications link to drag it to (dmg-settings.py). The CLI is inside it too, at
#       Contents/MacOS/proton-mail-bridge-jmap, which is what the Homebrew
#       cask links onto PATH.
#
# with a .sha256 beside it, in $PMBJ_DIST (default dist/macos).
#
# Signing: with MACOS_SIGN_IDENTITY set to a "Developer ID Application"
# identity in the keychain (its name or SHA-1), both binaries and the app are
# signed with the hardened runtime and a secure timestamp. With
# MACOS_NOTARY_KEY (path to an App Store Connect API key, .p8),
# MACOS_NOTARY_KEY_ID and MACOS_NOTARY_ISSUER as well, the app is notarised
# and stapled, then the DMG is signed, notarised and stapled, so both work
# offline. Without an identity everything is ad-hoc signed: it runs, but
# Gatekeeper stops the first open of a downloaded copy.
#
# No entitlements are needed: the app is not sandboxed, and keyring uses the
# login keychain, which needs none.
#
# Needs macOS with the Xcode command line tools (their Python runs dmgbuild,
# fetched from PyPI) and rustup.
set -euo pipefail

repo="$(cd "$(dirname "$0")/../.." && pwd)"
dist="${PMBJ_DIST:-$repo/dist/macos}"
target_dir="${CARGO_TARGET_DIR:-$repo/target}"
version="$(sed -n 's/^version = "\(.*\)"$/\1/p' "$repo/Cargo.toml" | head -n 1)"
# Bundle versions are dotted numbers only: 0.2.0-rc.1 becomes 0.2.0.
bundle_version="${version%%[-+]*}"
app_name="Proton Mail Bridge JMAP"
dmg_name="Proton-Mail-Bridge-JMAP-$version-macos.dmg"
targets=(aarch64-apple-darwin x86_64-apple-darwin)
export MACOSX_DEPLOYMENT_TARGET=11.0

if [ "$(uname -s)" != Darwin ]; then
    echo "package.sh builds on macOS only" >&2
    exit 1
fi

cd "$repo"
rustup target add "${targets[@]}" >/dev/null
for target in "${targets[@]}"; do
    cargo build --release --locked --target "$target" -p proton-mail-bridge-jmap-desktop
    cargo build --release --locked --target "$target" -p proton-mail-bridge-jmap --features keychain
done

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

app="$work/$app_name.app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
for bin in proton-mail-bridge-jmap-desktop proton-mail-bridge-jmap; do
    lipo -create -output "$app/Contents/MacOS/$bin" \
        "$target_dir/aarch64-apple-darwin/release/$bin" \
        "$target_dir/x86_64-apple-darwin/release/$bin"
done
for bin in proton-mail-bridge-jmap-desktop proton-mail-bridge-jmap; do
    lipo "$app/Contents/MacOS/$bin" -verify_arch arm64 x86_64
done
"$app/Contents/MacOS/proton-mail-bridge-jmap" --version
sed -e "s/__VERSION__/$bundle_version/g" -e "s/__MIN_MACOS__/$MACOSX_DEPLOYMENT_TARGET/g" \
    packaging/macos/Info.plist >"$app/Contents/Info.plist"
plutil -lint "$app/Contents/Info.plist" >/dev/null
cp LICENSE NOTICE PRIVACY.md packaging/macos/AppIcon.icns "$app/Contents/Resources/"

if [ -n "${MACOS_SIGN_IDENTITY:-}" ]; then
    sign=(codesign --force --options runtime --timestamp --sign "$MACOS_SIGN_IDENTITY")
else
    echo "MACOS_SIGN_IDENTITY is not set: ad-hoc signing (not for distribution)."
    sign=(codesign --force --sign -)
fi
# Inside out: the nested CLI first, then the bundle (whose main executable
# codesign signs with it).
"${sign[@]}" "$app/Contents/MacOS/proton-mail-bridge-jmap"
"${sign[@]}" "$app"
codesign --verify --strict --deep --verbose=2 "$app"

notarising=no
if [ -n "${MACOS_SIGN_IDENTITY:-}" ] && [ -n "${MACOS_NOTARY_KEY:-}" ]; then
    notarising=yes
fi

# Sends a file to Apple's notary service and fails, printing Apple's log,
# unless it is accepted: notarytool's exit status alone doesn't say.
notarise() {
    local notary=(--key "$MACOS_NOTARY_KEY" --key-id "${MACOS_NOTARY_KEY_ID:?}" --issuer "${MACOS_NOTARY_ISSUER:?}")
    local result status
    result="$(xcrun notarytool submit "$1" --wait --timeout 30m --output-format json "${notary[@]}")"
    status="$(plutil -extract status raw -o - - <<<"$result")"
    echo "Notarisation of $(basename "$1"): $status"
    if [ "$status" != Accepted ]; then
        xcrun notarytool log "$(plutil -extract id raw -o - - <<<"$result")" "${notary[@]}" >&2 || true
        exit 1
    fi
}

if [ "$notarising" = yes ]; then
    # The app first, so a copy dragged out of the DMG carries its own ticket.
    ditto -c -k --keepParent "$app" "$work/app.zip"
    notarise "$work/app.zip"
    xcrun stapler staple "$app"
    spctl --assess --type execute --verbose=2 "$app"
fi

mkdir -p "$dist"
dmg="$dist/$dmg_name"
rm -f "$dmg"
# dmgbuild lays the window out: the background that says to drag the app to
# Applications, and the two icons either end of its arrow. It is pinned, in
# its own environment; 1.6.5 is the last to run on the Python 3.9 that Xcode's
# command line tools bring.
python3 -m venv "$work/venv"
"$work/venv/bin/pip" install --quiet --disable-pip-version-check dmgbuild==1.6.5
settings="$repo/packaging/macos/dmg-settings.py"
# hdiutil now and then fails with "Resource busy" while Spotlight looks at
# the new volume; a second go normally works.
for attempt in 1 2 3; do
    if "$work/venv/bin/dmgbuild" --settings "$settings" \
        -D settings="$settings" -D app="$app" \
        -D icon="$app/Contents/Resources/AppIcon.icns" \
        "$app_name" "$dmg"; then
        break
    fi
    [ "$attempt" = 3 ] && exit 1
    rm -f "$dmg"
    sleep 5
done
# Read it back: the app still signed, the link, and the layout and background
# Finder uses, which nothing else would miss if they went.
volume="$work/volume"
hdiutil attach "$dmg" -readonly -nobrowse -mountpoint "$volume" >/dev/null
if codesign --verify --strict "$volume/$app_name.app" \
    && [ "$(readlink "$volume/Applications")" = /Applications ] \
    && [ -s "$volume/.DS_Store" ] \
    && [ -s "$volume/.background.tiff" ]; then
    laid_out=yes
else
    laid_out=no
    ls -la "$volume" >&2
fi
hdiutil detach "$volume" >/dev/null
if [ "$laid_out" = no ]; then
    echo "$dmg is missing part of its layout" >&2
    exit 1
fi

if [ -n "${MACOS_SIGN_IDENTITY:-}" ]; then
    codesign --force --timestamp --sign "$MACOS_SIGN_IDENTITY" "$dmg"
fi
if [ "$notarising" = yes ]; then
    notarise "$dmg"
    xcrun stapler staple "$dmg"
    # What a downloaded copy meets, from the stapled ticket alone.
    spctl --assess --type open --context context:primary-signature --verbose=2 "$dmg"
fi

cd "$dist"
shasum -a 256 "$dmg_name" >"$dmg_name.sha256"
echo "Packaged $app_name $version for macOS (universal, notarised: $notarising):"
ls -l "$dist"
