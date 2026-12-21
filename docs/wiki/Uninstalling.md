1. **Remove each Proton account** in the dashboard, or with `proton-mail-bridge-jmap logout <email>`. This signs out of Proton and deletes that account's mail from the bridge.
2. **Quit** the app from its tray menu, and remove it from your login items if you added it.
3. **Remove the app and its data:**

| | App | Data |
|---|---|---|
| macOS (DMG) | Move it from Applications to the Bin | `~/Library/Application Support/proton-mail-bridge-jmap` |
| macOS (Homebrew) | `brew uninstall --cask --zap proton-mail-bridge-jmap` | Removed by `--zap` |
| Windows | Delete the unzipped folder | `%APPDATA%\proton-mail-bridge-jmap` |
| Linux (Flatpak) | `flatpak uninstall --delete-data com.squarecows.ProtonMailBridgeJMAP` | Removed by `--delete-data` |
| Linux (tarball) | Delete the two programs | `~/.local/share/proton-mail-bridge-jmap` |
| Docker | `docker compose down --volumes` | Removed by `--volumes`; delete `secrets/master.key` too |

4. **Delete the database key:** remove the `proton-mail-bridge-jmap` entry from Keychain Access, Credential Manager or your Linux keyring.
5. **Stop trusting the certificate** anywhere you added it.

Your mail at Proton is not affected by any of this.
