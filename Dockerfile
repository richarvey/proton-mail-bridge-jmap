# SPDX-License-Identifier: AGPL-3.0-or-later
# proton-mail-bridge-jmap: unofficial JMAP server for Proton Mail.
#
# Stage 1 builds one fully static (musl) binary. Stage 2 is a small Debian
# runtime with CA certificates and an unprivileged user.

FROM rust:1.100-alpine AS build
# perl/make: SQLCipher's vendored OpenSSL; linux-headers/musl-dev: C deps.
RUN apk add --no-cache musl-dev perl make linux-headers
WORKDIR /src
COPY Cargo.toml Cargo.lock rust-toolchain.toml clippy.toml ./
COPY crates ./crates
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/target \
    cargo build --release --locked -p proton-mail-bridge-jmap \
 && cp target/release/proton-mail-bridge-jmap /proton-mail-bridge-jmap \
 && ! ldd /proton-mail-bridge-jmap 2>/dev/null | grep -q "=>"

FROM debian:trixie-slim
RUN apt-get update \
 && apt-get install -y --no-install-recommends ca-certificates \
 && rm -rf /var/lib/apt/lists/* \
 && useradd --system --uid 10001 --home-dir /data --shell /usr/sbin/nologin pmbj \
 && mkdir -p /data && chown pmbj:pmbj /data && chmod 700 /data
COPY --from=build /proton-mail-bridge-jmap /usr/local/bin/proton-mail-bridge-jmap
USER pmbj
ENV PMBJ_DATA_DIR=/data \
    PMBJ_LISTEN=0.0.0.0:8443 \
    PMBJ_LOG=info
VOLUME ["/data"]
EXPOSE 8443
ENTRYPOINT ["proton-mail-bridge-jmap"]
CMD ["serve"]
