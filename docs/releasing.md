# Releasing the desktop packages

`.github/workflows/release.yml` builds everything on GitHub-hosted runners.
Run it by hand (Actions → release → Run workflow) to try a build; push a
`v*` tag to also get a draft GitHub release with every file and its
`.sha256`. Check the draft, then publish it. ADR 0007 has the reasoning.

| Platform | File | Signed by |
|---|---|---|
| macOS (universal) | `Proton-Mail-Bridge-JMAP-<v>-macos.dmg` | Developer ID, notarised and stapled |
| Windows x64 | `proton-mail-bridge-jmap-<v>-windows-x64.zip` | SignPath Foundation (Authenticode) |
| Linux x86_64 | `proton-mail-bridge-jmap-<v>-linux-amd64.tar.gz` | – |
| Linux x86_64 | `proton-mail-bridge-jmap-<v>-linux-amd64.flatpak` | – |

Each signing step is skipped, with a warning in the run, until its secrets
exist.

## One-off set-up: macOS signing and notarisation

Repository secrets (Settings → Secrets and variables → Actions):

| Secret | Value |
|---|---|
| `MACOS_CERTIFICATE` | base64 of a **Developer ID Application** `.p12` (with its G2 intermediate) |
| `MACOS_CERTIFICATE_PASSWORD` | that `.p12`'s password |
| `MACOS_NOTARY_API_KEY` | base64 of the App Store Connect API key (`AuthKey_<id>.p8`) |
| `MACOS_NOTARY_KEY_ID` | the key's ID |
| `MACOS_NOTARY_ISSUER` | the Issuer ID (notarytool returns 401 without it) |

From the Mac that holds them, without the values passing through a terminal
log, for example:

```sh
base64 -i signing.p12 | gh secret set MACOS_CERTIFICATE -R richarvey/proton-mail-bridge-jmap
gh secret set MACOS_CERTIFICATE_PASSWORD -R richarvey/proton-mail-bridge-jmap   # prompts
base64 -i ~/.appstoreconnect/private_keys/AuthKey_<id>.p8 | gh secret set MACOS_NOTARY_API_KEY -R richarvey/proton-mail-bridge-jmap
gh secret set MACOS_NOTARY_KEY_ID -R richarvey/proton-mail-bridge-jmap -b <id>
gh secret set MACOS_NOTARY_ISSUER -R richarvey/proton-mail-bridge-jmap          # prompts
```

`security import` on the runner refuses a `.p12` in OpenSSL 3's default
format ("MAC verification failed"): export it with
`-keypbe PBE-SHA1-3DES -certpbe PBE-SHA1-3DES -macalg sha1`. The workflow
warns a month before the certificate expires.

`packaging/macos/package.sh` also runs locally on a Mac: set
`MACOS_SIGN_IDENTITY` (and the `MACOS_NOTARY_*` variables, with
`MACOS_NOTARY_KEY` as the `.p8`'s path) to sign and notarise.

## One-off set-up: Windows signing (SignPath Foundation)

SignPath Foundation signs open-source projects for free; its certificate
names "SignPath Foundation" as the publisher. Its terms
(<https://signpath.org/terms>) need, among other things:

- an OSI licence (AGPL-3.0-or-later is) and a **public** repository whose
  builds can be verified: the signed exes must come from GitHub-hosted
  runners, as `release.yml` does;
- the project **already released** in the form to be signed (an unsigned
  release first);
- a "certain verifiable reputation" for the project (no number is published,
  and acceptance is at SignPath's discretion);
- uninstall instructions and a privacy statement (README, and
  `packaging/windows/README.md`, which ships in the zip);
- a **Code signing policy** on the home page (README), on release pages too, with the team's roles
  and the sentence "Free code signing provided by SignPath.io, certificate by
  SignPath Foundation" (add it once accepted: the draft is below);
- MFA on GitHub and SignPath for everyone on the team, and a person to
  approve each signing request.

Then:

1. Apply at <https://signpath.org/apply>.
2. In SignPath: link the predefined **GitHub.com** trusted build system to
   the project; create the artifact configuration from
   `packaging/windows/signpath-artifact-configuration.xml`, and a signing
   policy (manual approval).
3. In GitHub: repository **variables** `SIGNPATH_ORGANIZATION_ID`,
   `SIGNPATH_PROJECT_SLUG`, `SIGNPATH_SIGNING_POLICY_SLUG`, and the
   **secret** `SIGNPATH_API_TOKEN`.

The workflow then uploads the two exes, waits (up to two hours) for the
request to be approved, checks both signatures and zips the signed exes.

Draft README section, for when SignPath has accepted the project:

> ## Code signing policy
>
> Free code signing provided by [SignPath.io](https://about.signpath.io),
> certificate by [SignPath Foundation](https://signpath.org).
>
> Committers and reviewers: [the maintainers](https://github.com/richarvey/proton-mail-bridge-jmap/graphs/contributors).
> Approvers: the repository owner.
>
> Privacy: this program will not transfer any information to other networked
> systems unless specifically requested by the user or the person installing
> or operating it. (It talks to Proton's API for the accounts you add.)

## Homebrew

`packaging/homebrew/proton-mail-bridge-jmap.rb` is the cask for
`richarvey/homebrew-tap`. After publishing a release, copy it to
`Casks/proton-mail-bridge-jmap.rb` in the tap with `version` and `sha256`
(from the `.dmg.sha256`) filled in. The release must be public for Homebrew
to download it.

## Flatpak

`packaging/flatpak/build.sh` builds and smoke-tests the bundle in Docker
(any Linux host with Docker; it caches in `~/.cache/pmbj-flatpak`). Install
and use it with:

```sh
flatpak install --user proton-mail-bridge-jmap-<v>-linux-amd64.flatpak
flatpak run com.squarecows.ProtonMailBridgeJMAP              # the tray app
flatpak run com.squarecows.ProtonMailBridgeJMAP token list   # the CLI
alias proton-mail-bridge-jmap='flatpak run com.squarecows.ProtonMailBridgeJMAP'
```

Mail clients on the same machine reach it at `https://127.0.0.1:8443` as
usual. The data lives in `~/.var/app/com.squarecows.ProtonMailBridgeJMAP/`.
