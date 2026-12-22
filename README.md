<div align="center">

<img src="crates/web/static/icon.svg" width="112" alt="">

[![Release build](https://github.com/richarvey/proton-mail-bridge-jmap/actions/workflows/release.yml/badge.svg)](https://github.com/richarvey/proton-mail-bridge-jmap/actions/workflows/release.yml)
[![Licence: AGPL-3.0-or-later](https://img.shields.io/badge/licence-AGPL--3.0--or--later-5b34da)](LICENSE)
[![Rust 1.100 or later](https://img.shields.io/badge/rust-1.100%2B-b7410e?logo=rust)](Cargo.toml)
[![JMAP: RFC 8620 and RFC 8621](https://img.shields.io/badge/JMAP-RFC%208620%20%7C%208621-0b7285)](https://jmap.io)
[![Platforms: macOS, Windows, Linux and Docker](https://img.shields.io/badge/platforms-macOS%20%7C%20Windows%20%7C%20Linux%20%7C%20Docker-495057)](#install)
[![Unofficial: not made by Proton](https://img.shields.io/badge/unofficial-not%20made%20by%20Proton-9a6700)](#security)

# proton-mail-bridge-jmap

**Your Proton Mail, in any mail app that speaks [JMAP](https://jmap.io).**

An unofficial, self-hosted bridge: one Rust program, one encrypted database,
nothing else to run.

[Install](#install) · [Documentation](https://github.com/richarvey/proton-mail-bridge-jmap/wiki) · [Connect a mail app](https://github.com/richarvey/proton-mail-bridge-jmap/wiki/Connect-a-mail-app) · [Security](#security) · [Troubleshooting](https://github.com/richarvey/proton-mail-bridge-jmap/wiki/Troubleshooting) · [Privacy](PRIVACY.md)

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/dashboard-dark.png">
  <img src="docs/images/dashboard-light.png" width="720" alt="The dashboard, listing two Proton accounts. Both are up to date, and each shows its connected mail apps with buttons to show a token or disconnect.">
</picture>

</div>

> [!IMPORTANT]
> **Unofficial.** Not affiliated with or endorsed by Proton AG. The bridge
> identifies itself to Proton honestly and never impersonates a Proton app, so
> Proton's security page and sign-in emails list it as **"Unknown application"**.

## What you get

- **Read, organise, search and send** Proton mail over JMAP (RFC 8620 and
  RFC 8621), with no IMAP or SMTP.
- **A desktop app** for macOS, Windows and Linux that sits in the menu bar or
  tray, or a **server** you can run from the command line or Docker.
- **A friendly dashboard** to add accounts and connect mail apps, with light
  and dark themes. It uses no JavaScript and is built to WCAG 2.2 AA.
- **Several Proton accounts** side by side. Each mail app gets its own token,
  which you can disconnect at any time.
- **Encrypted at rest**, reachable only from your own machine by default, and
  no telemetry.

## How setting up looks

<table>
<tr>
<th width="50%">1. Sign in to Proton</th>
<th width="50%">2. Connect your mail app</th>
</tr>
<tr>
<td valign="top">

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/add-dark.png">
  <img src="docs/images/add-light.png" width="420" alt="The Add a Proton account page: fields for your Proton username, password and a name for the device.">
</picture>

</td>
<td valign="top">

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/connect-dark.png">
  <img src="docs/images/connect-light.png" width="420" alt="The Connect your mail app page: a token to copy, a certificate to download and the server address to enter.">
</picture>

</td>
</tr>
</table>

<sub>Screenshots use invented accounts on a test server.</sub>

## Install

| | How |
|---|---|
| **macOS** | [Download the DMG](https://github.com/richarvey/proton-mail-bridge-jmap/releases/latest), or `brew install --cask richarvey/tap/proton-mail-bridge-jmap` |
| **Windows** | [Download the zip](https://github.com/richarvey/proton-mail-bridge-jmap/releases/latest) |
| **Linux** | [Download the Flatpak or tarball](https://github.com/richarvey/proton-mail-bridge-jmap/releases/latest), for PCs (`amd64`) or ARM (`arm64`) |
| **Server** | [Command line or Docker](https://github.com/richarvey/proton-mail-bridge-jmap/wiki/Running-a-server) |

> [!NOTE]
> **The Windows app is not signed yet**, so Windows will warn you the first time
> you open it. [Installing](https://github.com/richarvey/proton-mail-bridge-jmap/wiki/Installing) explains what to do. The macOS app is
> signed and notarised by Apple.

Then add your Proton account in the dashboard and
[connect a mail app](https://github.com/richarvey/proton-mail-bridge-jmap/wiki/Connect-a-mail-app).

## Security

**Proton's end-to-end encryption ends at the bridge.** It decrypts your mail so
that your mail apps can read it. Anyone who holds one of your tokens, or who
controls the machine and the database key, can read that account's mail.

Mail is kept in an encrypted database, and by default only programs on the same
computer can connect. Please read the [security page](https://github.com/richarvey/proton-mail-bridge-jmap/wiki/Security) before
opening it to other devices.

## Documentation

The [wiki](https://github.com/richarvey/proton-mail-bridge-jmap/wiki) has the detail:

- **Set up:** [Installing](https://github.com/richarvey/proton-mail-bridge-jmap/wiki/Installing) · [Desktop app](https://github.com/richarvey/proton-mail-bridge-jmap/wiki/Desktop-app) · [Dashboard](https://github.com/richarvey/proton-mail-bridge-jmap/wiki/Dashboard) · [Connect a mail app](https://github.com/richarvey/proton-mail-bridge-jmap/wiki/Connect-a-mail-app) · [Running a server](https://github.com/richarvey/proton-mail-bridge-jmap/wiki/Running-a-server)
- **Reference:** [Command line](https://github.com/richarvey/proton-mail-bridge-jmap/wiki/Command-line-reference) · [Security](https://github.com/richarvey/proton-mail-bridge-jmap/wiki/Security) · [JMAP support and limitations](https://github.com/richarvey/proton-mail-bridge-jmap/wiki/JMAP-support)
- **Help:** [Troubleshooting](https://github.com/richarvey/proton-mail-bridge-jmap/wiki/Troubleshooting) · [Uninstalling](https://github.com/richarvey/proton-mail-bridge-jmap/wiki/Uninstalling)
- **Contribute:** [Development](https://github.com/richarvey/proton-mail-bridge-jmap/wiki/Development) · [Architecture](docs/architecture.md)

## Code signing policy

> **Status:** Windows builds are **not signed yet**. We plan to apply to
> SignPath Foundation, and the policy below takes effect once the project is
> accepted. Until then, Windows may warn you the first time you run the app.

Free code signing provided by [SignPath.io](https://about.signpath.io),
certificate by [SignPath Foundation](https://signpath.org).

- **Committers and reviewers:** [the maintainers](https://github.com/richarvey/proton-mail-bridge-jmap/graphs/contributors)
- **Approvers:** [the repository owner](https://github.com/richarvey), who
  approves every signing request by hand
- **What is signed:** only the Windows programs built from this repository by
  its [release workflow](.github/workflows/release.yml) on GitHub's own runners
- **Privacy:** this program will not transfer any information to other
  networked systems unless specifically requested by the user or the person
  installing or operating it. It talks to Proton for the accounts you add; see the
  [privacy policy](PRIVACY.md).

## Privacy

The bridge talks to Proton for the accounts you add, and to nobody else. There
is no telemetry and no update check, and the maintainers receive nothing from
it. The full [privacy policy](PRIVACY.md) covers what goes to Proton, what is
kept on your computer and how to delete it.

## Uninstalling

Remove each Proton account in the dashboard first, which signs out of Proton and
deletes its mail from the bridge. Then quit and delete the app, its data folder
and its keychain entry. [Uninstalling](https://github.com/richarvey/proton-mail-bridge-jmap/wiki/Uninstalling) has the steps for each
system.

## Licence

AGPL-3.0-or-later. Portions are derived from go-proton-api (MIT); see `NOTICE`.
