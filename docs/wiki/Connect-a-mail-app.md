Any JMAP mail app needs three things. The dashboard shows them all when you add an account.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="https://raw.githubusercontent.com/richarvey/proton-mail-bridge-jmap/main/docs/images/connect-dark.png">
  <img src="https://raw.githubusercontent.com/richarvey/proton-mail-bridge-jmap/main/docs/images/connect-light.png" width="480" alt="The Connect your mail app page: a token to copy, a certificate to download and the server address.">
</picture>

1. **The address:** `https://127.0.0.1:8443/.well-known/jmap`
2. **A token**, used in place of your Proton password. Create one per app.
3. **The certificate**, which your computer or mail app has to trust.

## Trust the certificate

The bridge makes its own certificate, so nothing trusts it until you say so. Download it from the dashboard (`proton-mail-bridge-jmap.pem`), then:

**macOS:** open the file in Keychain Access, double-click the certificate, and under Trust choose **Always Trust**.

**Windows**, for your user only:

```bat
certutil -addstore -user Root proton-mail-bridge-jmap.pem
```

**Debian and Ubuntu.** The file must end in `.crt`:

```sh
sudo cp proton-mail-bridge-jmap.pem /usr/local/share/ca-certificates/proton-mail-bridge-jmap.crt
sudo update-ca-certificates
```

**Fedora:**

```sh
sudo cp proton-mail-bridge-jmap.pem /etc/pki/ca-trust/source/anchors/
sudo update-ca-trust
```

To check it, run `curl https://127.0.0.1:8443/.well-known/jmap`. No certificate error means it worked.

## aerc

aerc speaks JMAP over HTTPS and sends the token as a bearer token with the
`jmap+oauthbearer` scheme:

```ini
[Proton]
source        = jmap+oauthbearer://:pmbj_YOUR_TOKEN@127.0.0.1:8443/.well-known/jmap
outgoing      = jmap://
from          = Your Name <you@proton.me>
default       = Inbox
cache-state   = true
```

aerc must trust the certificate, for example `SSL_CERT_FILE=/path/to/pmbj.pem aerc`
(or add it to your system trust store, or use a reverse proxy with a public
certificate).

## Flectar Mail

Choose JMAP and enter the address and token.

### Flectar as a Flatpak

A Flatpak can't see certificates your system trusts, so Flectar reports `UnknownIssuer`. After trusting the certificate as above, give Flectar a copy of the whole list. This path is for Debian and Ubuntu:

```sh
cp /etc/ssl/certs/ca-certificates.crt ~/.var/app/com.flectar.mail/config/ca-bundle.crt
flatpak override --user --env=SSL_CERT_FILE="$HOME/.var/app/com.flectar.mail/config/ca-bundle.crt" com.flectar.mail
flatpak kill com.flectar.mail
```

Copy the file again if the bridge's certificate ever changes.

## Other mail apps

An app needs to support **JMAP** and signing in with a **bearer token**. Apps that offer only IMAP, or only a username and password, won't work.

If you get another app working, please [tell us](https://github.com/richarvey/proton-mail-bridge-jmap/issues) so we can add it here.
