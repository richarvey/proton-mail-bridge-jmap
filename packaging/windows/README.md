# Proton Mail Bridge JMAP for Windows

Unofficial: not made or endorsed by Proton AG. Home page, documentation and
source: <https://github.com/richarvey/proton-mail-bridge-jmap>

## Install

Unzip the folder somewhere permanent and run
`proton-mail-bridge-jmap-desktop.exe`. It has no window: look for its icon in
the notification area. `proton-mail-bridge-jmap.exe` is the command-line tool.

It does not start with Windows by itself. If you want it to, press Win+R, run
`shell:startup`, and put a shortcut to `proton-mail-bridge-jmap-desktop.exe`
in the folder that opens.

## Uninstall

1. In the dashboard, remove each Proton account. This signs the bridge out of
   Proton and deletes that account's mail from this computer.
2. Choose Quit from the tray icon's menu.
3. Delete the unzipped folder, and the shortcut in `shell:startup` if you made
   one.
4. Delete the data folder, `%APPDATA%\proton-mail-bridge-jmap`.
5. In Credential Manager, under Windows Credentials, remove the entry whose
   name contains `proton-mail-bridge-jmap`.
6. If you told Windows or a mail program to trust the bridge's certificate,
   remove it there too.

## Privacy

The bridge talks to Proton's servers for the accounts you add, and to nothing
else. It has no telemetry and no update check. Mail programs you connect to it
have their own privacy policies. The full policy is in `PRIVACY.md`.

## Building

`cargo build --release -p proton-mail-bridge-jmap-desktop` needs the MSVC
toolchain and Perl (for SQLCipher's vendored OpenSSL), such as Strawberry Perl.
