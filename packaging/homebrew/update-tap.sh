#!/usr/bin/env bash
# SPDX-License-Identifier: AGPL-3.0-or-later
#
# Writes the cask for a published release into a checkout of
# richarvey/homebrew-tap, for you to look over, commit and push:
#
#   packaging/homebrew/update-tap.sh <tap checkout> [version]
#
# The version defaults to the one in Cargo.toml. The SHA-256 is worked out
# from the DMG people download, and must match the .sha256 released with it.
set -euo pipefail

repo="$(cd "$(dirname "$0")/../.." && pwd)"
tap="${1:?usage: update-tap.sh <tap checkout> [version]}"
version="${2:-$(sed -n 's/^version = "\(.*\)"$/\1/p' "$repo/Cargo.toml" | head -n 1)}"
dmg="Proton-Mail-Bridge-JMAP-$version-macos.dmg"
url="https://github.com/richarvey/proton-mail-bridge-jmap/releases/download/v$version/$dmg"

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
curl -fsSL -o "$work/$dmg" "$url"
curl -fsSL -o "$work/$dmg.sha256" "$url.sha256"
(cd "$work" && sha256sum --check --quiet "$dmg.sha256")
sha256="$(sha256sum "$work/$dmg" | cut -d' ' -f1)"

mkdir -p "$tap/Casks"
sed -e "s/^  version .*/  version \"$version\"/" -e "s/^  sha256 .*/  sha256 \"$sha256\"/" \
    "$repo/packaging/homebrew/proton-mail-bridge-jmap.rb" >"$tap/Casks/proton-mail-bridge-jmap.rb"
echo "Wrote $tap/Casks/proton-mail-bridge-jmap.rb for $version"
