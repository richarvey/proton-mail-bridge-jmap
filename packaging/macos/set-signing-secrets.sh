#!/usr/bin/env bash
# SPDX-License-Identifier: AGPL-3.0-or-later
#
# Stores the macOS signing credentials as this repository's GitHub secrets.
# Run it on the Mac that has the files:
#
#   packaging/macos/set-signing-secrets.sh <signing.p12> <AuthKey_XXXX.p8>
#
# It asks for the .p12's password (not shown as you type), the notary key's
# ID and the Issuer ID. Before storing anything it checks that the
# certificate opens, is a current Developer ID Application one, and that
# Apple accepts the notary key. It never prints a secret.
#
# Needs the Xcode command line tools and the GitHub CLI, signed in (gh auth login).
set -euo pipefail

repo="${PMBJ_REPO:-richarvey/proton-mail-bridge-jmap}"
usage="usage: set-signing-secrets.sh <signing.p12> <AuthKey_XXXX.p8>"
p12="${1:?$usage}"
p8="${2:?$usage}"

die() {
    echo "error: $*" >&2
    echo "Nothing was stored." >&2
    exit 1
}

[ "$(uname -s)" = Darwin ] || die "run this on a Mac"
[ -r "$p12" ] || die "cannot read $p12"
[ -r "$p8" ] || die "cannot read $p8"
grep -q "BEGIN PRIVATE KEY" "$p8" || die "$p8 is not an App Store Connect key"
command -v gh >/dev/null || die "install the GitHub CLI first: brew install gh"
gh auth status >/dev/null 2>&1 || die "sign in to GitHub first: gh auth login"
gh secret list -R "$repo" >/dev/null || die "this GitHub account cannot manage secrets on $repo"

read -rsp "Password of $(basename "$p12"): " password
echo
# Apple names the file AuthKey_<key id>.p8.
key_id="$(basename "$p8" .p8)"
key_id="${key_id#AuthKey_}"
read -rp "Notary key ID [$key_id]: " answer
key_id="${answer:-$key_id}"
read -rp "Issuer ID: " issuer
[ -n "$issuer" ] || die "the Issuer ID is needed"

work="$(mktemp -d)"
keychain="$work/check.keychain-db"
cleanup() {
    security delete-keychain "$keychain" 2>/dev/null || true
    rm -rf "$work"
}
trap cleanup EXIT

echo "Checking the certificate..."
security create-keychain -p check "$keychain"
security unlock-keychain -p check "$keychain"
security import "$p12" -k "$keychain" -P "$password" -T /usr/bin/codesign >/dev/null \
    || die "the .p12 did not open: wrong password, or made with OpenSSL 3's default encryption (see docs/releasing.md)"
identity="$(security find-identity -p codesigning "$keychain" \
    | awk '/"Developer ID Application: /{print $2; exit}')"
[ -n "$identity" ] || die "no Developer ID Application certificate with its private key in $p12"
security find-certificate -a -Z -p "$keychain" \
    | awk -v h="$identity" '/^SHA-1 hash:/{keep=($3==h)} keep' >"$work/cert.pem"
openssl x509 -in "$work/cert.pem" -noout -checkend 0 >/dev/null || die "the certificate has expired"
echo "  $(openssl x509 -in "$work/cert.pem" -noout -enddate | sed 's/notAfter=/valid until /')"

echo "Checking the notary key with Apple..."
xcrun notarytool history --key "$p8" --key-id "$key_id" --issuer "$issuer" >/dev/null \
    || die "Apple did not accept the notary key, key ID and Issuer ID together"
echo "  accepted"

echo "Storing five secrets in $repo..."
base64 -i "$p12" | gh secret set MACOS_CERTIFICATE -R "$repo"
printf '%s' "$password" | gh secret set MACOS_CERTIFICATE_PASSWORD -R "$repo"
base64 -i "$p8" | gh secret set MACOS_NOTARY_API_KEY -R "$repo"
printf '%s' "$key_id" | gh secret set MACOS_NOTARY_KEY_ID -R "$repo"
printf '%s' "$issuer" | gh secret set MACOS_NOTARY_ISSUER -R "$repo"
echo "Done. The next release build will be signed and notarised."
