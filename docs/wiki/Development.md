## Build

You need Rust 1.100 or newer, plus Perl, make and a C compiler for SQLCipher's OpenSSL.

```sh
cargo build --release -p proton-mail-bridge-jmap            # server and command line
cargo build --release -p proton-mail-bridge-jmap-desktop    # tray app
```

Packages: `packaging/macos/package.sh` on a Mac, and `packaging/flatpak/build.sh` with Docker. [packaging/windows](https://github.com/richarvey/proton-mail-bridge-jmap/blob/main/packaging/windows/README.md) covers Windows.

## Test

```sh
cargo test --workspace                                          # unit tests
docker compose -f tests/fake-proton/compose.yaml up -d --build  # go-proton-api's fake server
PMBJ_FAKE_PROTON_API=http://127.0.0.1:18080 \
PMBJ_FAKE_PROTON_CONTROL=http://127.0.0.1:18081 cargo test --workspace
```

The integration tests run real sign-ins, syncing, reading, writing, sending between two fake accounts, and the dashboard. They never touch Proton itself. Without the fake server they skip themselves.

## Read more

- [Architecture](https://github.com/richarvey/proton-mail-bridge-jmap/blob/main/docs/architecture.md)
- [Decisions](https://github.com/richarvey/proton-mail-bridge-jmap/tree/main/docs/decisions)
- [Releasing and signing](https://github.com/richarvey/proton-mail-bridge-jmap/blob/main/docs/releasing.md)

## This wiki

The pages live in [`docs/wiki`](https://github.com/richarvey/proton-mail-bridge-jmap/tree/main/docs/wiki) and are copied here when `main` changes. Edit them there: a change made on the wiki itself is overwritten.
