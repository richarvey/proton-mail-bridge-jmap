#!/bin/sh
# SPDX-License-Identifier: AGPL-3.0-or-later
# Runs inside the Flatpak build: installs rustup, pinned and checked against
# the checksums below, into $RUSTUP_HOME/$CARGO_HOME (the build cache). Cargo
# then installs the toolchain rust-toolchain.toml pins. Flathub's Rust
# extension lags behind (1.98 in 26.08), and the workspace needs 1.100.
set -eu
version=1.29.3
case "$(uname -m)" in
    x86_64) sum=b1c8cb14e30889e7e2999e6b69e62d9e9b9ffc0f4df8180564d306d9680e6c55 ;;
    aarch64) sum=9f608c142e0e38a78957d0661ba1dfaf0b6fb37184cfaa4b9a0aa57af6184282 ;;
    *) echo "no rustup for $(uname -m)" >&2; exit 1 ;;
esac
if [ -x "$CARGO_HOME/bin/rustup" ]; then
    exit 0
fi
# rustup picks its behaviour from its file name, so it must be rustup-init.
dir="$(mktemp -d)"
init="$dir/rustup-init"
curl -fsSL -o "$init" \
    "https://static.rust-lang.org/rustup/archive/$version/$(uname -m)-unknown-linux-gnu/rustup-init"
echo "$sum  $init" | sha256sum -c -
chmod +x "$init"
"$init" -y --no-modify-path --profile minimal --default-toolchain none
rm -rf "$dir"
