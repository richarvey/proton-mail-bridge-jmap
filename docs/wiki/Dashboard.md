The dashboard is where you add Proton accounts and connect mail apps.

- **Desktop app:** choose **Open dashboard** from the tray menu. It signs you in for you.
- **Server:** open `https://127.0.0.1:8443/admin` on the same machine. Your browser will warn about the bridge's own certificate, which is expected.

## The dashboard password

You need a password only when you open the dashboard without the tray menu. Set it with:

```sh
proton-mail-bridge-jmap admin-password
```

## Add a Proton account

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="https://raw.githubusercontent.com/richarvey/proton-mail-bridge-jmap/main/docs/images/add-dark.png">
  <img src="https://raw.githubusercontent.com/richarvey/proton-mail-bridge-jmap/main/docs/images/add-light.png" width="480" alt="The Add a Proton account page, with fields for username, password and a device name.">
</picture>

1. Choose **Add a Proton account**.
2. Enter your usual Proton username and password, and a name for the mail app or device you'll connect.
3. Enter your two-factor code if you're asked. If your account has a separate mailbox password, you'll be asked for that too.

Your mail starts arriving straight away. A large mailbox takes a while.

Proton may email you about a sign-in from an **"Unknown application"**. That is this bridge: it identifies itself honestly, and Proton has no name on file for it.

### If Proton asks you to prove you're human

The bridge shows Proton's own verification link and waits. Complete it in your browser, then come back and confirm, and it tries once more. The bridge never attempts or gets around a CAPTCHA.

## Tokens

Each mail app gets its own token, used in place of your Proton password. In the dashboard you can:

- **Show token** to see one again
- **Disconnect** an app, which stops its token working at once
- **Connect another mail app**, with an expiry date if you like

Anyone who has a token can read that account's mail, so look after it as you would a password.

## Remove an account

**Remove this account** signs out of Proton and deletes that account's mail from the bridge. Your mail at Proton is not affected.
