# SPDX-License-Identifier: AGPL-3.0-or-later
# Build environment for the Flatpak (packaging/flatpak/build.sh):
# flatpak-builder plus a D-Bus session to install and smoke-test the bundle
# in its sandbox (librsvg2-common lets appstreamcli compose render the SVG
# icon). The runtime, the SDK and the Rust toolchain are installed into the
# script's cache folder, not the image. bubblewrap needs user namespaces, so
# the container runs with --privileged.
FROM debian:13

RUN apt-get update \
    && apt-get install -y --no-install-recommends \
        appstream \
        ca-certificates \
        curl \
        dbus \
        desktop-file-utils \
        elfutils \
        flatpak \
        flatpak-builder \
        git \
        librsvg2-common \
    && rm -rf /var/lib/apt/lists/*
