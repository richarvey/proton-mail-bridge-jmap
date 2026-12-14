# Windows

`cargo build --release -p proton-mail-bridge-jmap-desktop` produces
`target\release\proton-mail-bridge-jmap-desktop.exe`. It is a GUI-subsystem
program (no console window) that lives in the notification area.

To start it at sign-in, press Win+R, run `shell:startup`, and put a shortcut to
the `.exe` in that folder.

Building needs the MSVC toolchain plus Perl (for SQLCipher's vendored
OpenSSL), e.g. Strawberry Perl.
