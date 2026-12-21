## My mail app says `UnknownIssuer` or doesn't trust the certificate

Your mail app doesn't trust the bridge's certificate yet. See [Trust the certificate](Connect-a-mail-app#trust-the-certificate). If the app is a Flatpak, it also can't see your system's certificates: see [Flectar as a Flatpak](Connect-a-mail-app#flectar-as-a-flatpak).

## My browser warns about the dashboard's certificate

That's expected at `https://127.0.0.1:8443/admin`, as the bridge makes its own certificate. With the desktop app, choose **Open dashboard** from the tray menu and there's no warning.

## The dashboard asks for a password I never set

Open it from the tray menu instead, or [set one](Dashboard#the-dashboard-password).

## Proton emailed me about an "Unknown application"

If it matches when you added the account, that is this bridge. If you don't recognise the time or place, change your Proton password.

## "Please sign in again"

Proton ended the session, for example because you signed out everywhere or changed your password. Choose **Sign in again**. Your mail picks up where it left off, and your mail apps keep their tokens.

## "Needs attention"

The bridge couldn't connect that account to Proton. This often clears within a minute. If it doesn't, check your internet connection and restart the bridge. **Technical details** on the dashboard shows the exact error.

## "Unsupported filter" when sending from Flectar Mail

This was fixed before version 0.1.0. Update to the [latest version](https://github.com/richarvey/proton-mail-bridge-jmap/releases/latest).

## I can't see the tray icon

On GNOME, install the AppIndicator extension. On Windows, look behind the arrow in the notification area. You can always open `http://localhost:8444/admin` directly, using the dashboard password.

## Searching doesn't find words inside messages

Subjects and addresses are searchable at once. The text of older messages is fetched slowly in the background to stay within Proton's limits, so give it time.

## Still stuck?

[Open an issue](https://github.com/richarvey/proton-mail-bridge-jmap/issues) with the version (`proton-mail-bridge-jmap --version`), your system, your mail app and the exact error. The desktop app's log is `desktop.log` in the [data folder](Desktop-app#where-things-are). Issues are public, so leave out tokens, passwords and anything private.
