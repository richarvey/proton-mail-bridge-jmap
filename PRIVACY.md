# Privacy policy

*Last updated: 21 December 2026*

This policy covers proton-mail-bridge-jmap ("the bridge"): the desktop app, the
command-line tool and the Docker image. The bridge is an unofficial, open-source
project. It is not made or endorsed by Proton AG.

## In short

- The bridge runs on your own computer or server. **We, the project's
  maintainers, receive nothing from it**: not your mail, your password, or any
  record of how you use it.
- It has no analytics, advertising, crash reporting or update check.
- It contacts Proton, for the accounts you add, and nobody else.

This program will not transfer any information to other networked systems unless
specifically requested by the user or the person installing or operating it.

## What goes to Proton

Adding an account asks the bridge to act for you with Proton. It then sends
Proton what is needed to do that:

- your username, proof that you know your password (the password itself is not
  sent), and your two-factor code if you use one;
- requests to fetch your mail and keep it up to date, and changes you make, such
  as moving a message or marking it read;
- mail you send, and your recipients' addresses, so that Proton can supply their
  encryption keys and deliver it;
- the bridge's name and version, so that Proton can tell what is connecting.

As with any internet connection, Proton also sees your IP address. If Proton
asks you to prove you are human, the bridge gives you a link to Proton's own
page, which opens in your browser. Proton handles all of this under
[its own privacy policy](https://proton.me/legal/privacy).

## What is kept on your computer

In one encrypted database, in the bridge's data folder:

- your account's address, folders, labels and sender identities;
- message details such as subjects, addresses and dates, copies of messages,
  a search index, and files your mail apps upload;
- your Proton session, and the secret that unlocks your mail keys. Your Proton
  password is used to sign in and is not saved;
- your mail app tokens, with their names and when each was last used;
- a hash of the dashboard password, if you set one.

The key to that database is kept in your system's keychain, in a key file, or
wherever you chose to supply it. Anyone who has both the database and its key
can read your mail.

The bridge also writes a log of events such as "sync complete" and any errors.
It is designed never to include message content, subjects, addresses, passwords
or tokens. The dashboard uses one cookie, only to keep you signed in.

## Who else can read your mail

Any mail app you give a token to can read and change that account's mail until
you disconnect it or its token expires. What the app does with your mail is
covered by that app's own privacy policy. For example, some apps load remote
images, which can tell a sender that you opened a message.

By default only programs on the same computer can reach the bridge. If you open
it to a network, that is your choice and yours to secure.

If you run the bridge for other people, you can access their mail, and you are
responsible for how you handle it.

## Deleting your data

- **One account:** remove it in the dashboard, or run `logout <email>`. The
  bridge asks Proton to end its session and deletes that account's data from its
  database. Your mail at Proton is not affected.
- **One mail app:** choose Disconnect next to it in the dashboard. Copies that
  app already holds stay with the app.
- **Everything:** follow [Uninstalling](README.md#uninstalling).

If the bridge could not reach Proton while removing an account, you can end the
session yourself in Proton's security settings.

## Downloads and getting help

The project is hosted on GitHub. When you download the bridge or open an issue
there, [GitHub's privacy statement](https://docs.github.com/en/site-policy/privacy-policies/github-general-privacy-statement)
applies. Issues are public, so please leave out tokens, passwords, and anything
private from your mail or logs.

## Changes and questions

Changes to this policy are made in this file, and
[its history](https://github.com/richarvey/proton-mail-bridge-jmap/commits/main/PRIVACY.md)
shows every one. Questions are welcome as a
[GitHub issue](https://github.com/richarvey/proton-mail-bridge-jmap/issues).
