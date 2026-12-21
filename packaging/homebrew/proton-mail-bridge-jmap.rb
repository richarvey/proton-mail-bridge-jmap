# SPDX-License-Identifier: AGPL-3.0-or-later
# Written by packaging/homebrew/update-tap.sh in
# https://github.com/richarvey/proton-mail-bridge-jmap: change it there.
cask "proton-mail-bridge-jmap" do
  version "0.1.0"
  sha256 "REPLACE_WITH_THE_DMG_SHA256"

  url "https://github.com/richarvey/proton-mail-bridge-jmap/releases/download/v#{version}/Proton-Mail-Bridge-JMAP-#{version}-macos.dmg"
  name "Proton Mail Bridge JMAP (unofficial)"
  desc "Unofficial self-hosted JMAP server for Proton Mail"
  homepage "https://github.com/richarvey/proton-mail-bridge-jmap"

  livecheck do
    url :url
    strategy :github_latest
  end

  depends_on macos: ">= :big_sur"

  app "Proton Mail Bridge JMAP.app"
  binary "#{appdir}/Proton Mail Bridge JMAP.app/Contents/MacOS/proton-mail-bridge-jmap"

  uninstall quit: "com.squarecows.proton-mail-bridge-jmap"

  zap trash: "~/Library/Application Support/proton-mail-bridge-jmap"

  caveats <<~EOS
    Unofficial: not made or endorsed by Proton AG.

    The app is not signed by Apple yet, so macOS stops it the first time you
    open it. Go to System Settings > Privacy & Security and choose
    "Open Anyway". Do this before using the command-line tool.

    The app lives in the menu bar; the `proton-mail-bridge-jmap` command
    uses the same data. Your mail database is kept in
      ~/Library/Application Support/proton-mail-bridge-jmap
    and its key in your login keychain. Uninstalling leaves both; `zap`
    removes the database (the keychain item stays, under
    "proton-mail-bridge-jmap").
  EOS
end
