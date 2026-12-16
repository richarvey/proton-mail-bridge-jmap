#!/bin/sh
# SPDX-License-Identifier: AGPL-3.0-or-later
# The Flatpak's command. With no arguments it starts the tray app (as the
# desktop entry does); with arguments it is the CLI, so from a shell
#   flatpak run com.squarecows.ProtonMailBridgeJMAP token list
# runs `proton-mail-bridge-jmap token list` against the same data directory
# and keychain entry the tray app uses.
if [ "$#" -eq 0 ]; then
    exec proton-mail-bridge-jmap-desktop
fi
exec proton-mail-bridge-jmap "$@"
