Download the latest version from the [releases page](https://github.com/richarvey/proton-mail-bridge-jmap/releases/latest). Each file has a `.sha256` beside it to check it against.

> [!NOTE]
> **The macOS and Windows apps are not signed yet**, so your system will warn you the first time you open them. Only go past the warning for files from the releases page above.

## macOS

Works on Intel and Apple silicon Macs with macOS 11 or newer.

Open the `.dmg` and drag the app to Applications, or use [Homebrew](https://brew.sh), which also puts the command-line tool on your PATH:

```sh
brew install --cask richarvey/tap/proton-mail-bridge-jmap
```

The first time you open it, macOS will stop it. Go to **System Settings → Privacy & Security** and choose **Open Anyway**.

## Windows

1. Unzip the download somewhere permanent.
2. Run `proton-mail-bridge-jmap-desktop.exe`.
3. If Windows warns you, choose **More info → Run anyway**.

The app has no window. Look for its icon in the notification area.

## Linux: which file?

Most PCs need the files ending in **`amd64`**. Take **`arm64`** for ARM machines, such as a 64-bit Raspberry Pi. If `uname -m` prints `aarch64`, that's `arm64`.

## Linux: Flatpak

```sh
flatpak install --user ./proton-mail-bridge-jmap-*-linux-*.flatpak
flatpak run com.squarecows.ProtonMailBridgeJMAP
```

With no arguments the Flatpak runs the tray app; with any arguments it runs the command-line tool:

```sh
flatpak run com.squarecows.ProtonMailBridgeJMAP status
```

The other pages write that command as `proton-mail-bridge-jmap`. To type it that way, add this to your shell profile:

```sh
alias proton-mail-bridge-jmap='flatpak run com.squarecows.ProtonMailBridgeJMAP'
```

On GNOME, the tray icon needs the AppIndicator extension.

## Linux: tarball

It holds two programs: `proton-mail-bridge-jmap-desktop` (the tray app) and `proton-mail-bridge-jmap` (the command-line tool and server). Put them anywhere on your PATH.

## A server or Docker

See [Running a server](Running-a-server).

## Next

[Add your Proton account in the dashboard](Dashboard).
