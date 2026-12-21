The desktop app runs the bridge in the background and puts an icon in the menu bar (macOS), the notification area (Windows) or the system tray (Linux).

## The menu

| Item | What it does |
|---|---|
| Status line | Shows whether your accounts are up to date, syncing or need attention |
| **Open dashboard** | Opens the [dashboard](Dashboard) in your browser, already signed in |
| **Add a Proton account…** | Goes straight to the sign-in page |
| **Download TLS certificate** | Saves the certificate your mail apps need to trust |
| **Show JMAP address** | Shows the address to give your mail app |
| **Quit** | Stops the bridge. Mail apps can't connect until you start it again |

## Start at login

- **macOS:** System Settings → General → Login Items
- **Windows:** press Win+R, run `shell:startup`, and put a shortcut to `proton-mail-bridge-jmap-desktop.exe` in the folder that opens
- **Linux (tarball):** copy `proton-mail-bridge-jmap-desktop.desktop` to `~/.config/autostart/`

## Where things are

| | Location |
|---|---|
| Mail apps connect to | `https://127.0.0.1:8443` |
| Dashboard | `http://localhost:8444/admin` |
| Data, macOS | `~/Library/Application Support/proton-mail-bridge-jmap` |
| Data, Windows | `%APPDATA%\proton-mail-bridge-jmap` |
| Data, Linux | `~/.local/share/proton-mail-bridge-jmap` |
| Data, Flatpak | `~/.var/app/com.squarecows.ProtonMailBridgeJMAP/data/proton-mail-bridge-jmap` |
| Log | `desktop.log` in the data folder |

Both addresses answer only programs on the same computer. Change them with the environment variables `PMBJ_LISTEN` and `PMBJ_ADMIN_LISTEN`.

## The database key

The key to the encrypted database is made on first run and kept in the macOS Keychain, Windows Credential Manager or the Linux Secret Service. Where there is no keychain, it goes in a `master.key` file in the data folder instead.

The command-line tool that comes with the app reads the same key, so both work on the same data.
