# SPDX-License-Identifier: AGPL-3.0-or-later
# Test-only image: go-proton-api's fake Proton server + a JSON control API.

FROM golang:1.26 AS build
WORKDIR /src
ENV CGO_ENABLED=0 GOTOOLCHAIN=local
COPY go.mod go.sum ./
RUN go mod download
# Patch: the real API's SRP salt is 10 bytes (proton-srp enforces it,
# srp/client.rs:326-329) while key salts are 16 bytes. The fake server uses one
# 16-byte salt for both, so SRP would fail against Proton's own Rust SRP code.
# Use the first 10 bytes for SRP only. See README "Patches".
RUN set -eu; \
    src="$(go list -m -f '{{.Dir}}' github.com/ProtonMail/go-proton-api)"; \
    mkdir -p third_party && cp -r "$src" third_party/gpa && chmod -R u+w third_party/gpa; \
    sed -i 's/srp.NewAuthForVerifier(password, modulus, salt)/srp.NewAuthForVerifier(password, modulus, salt[:10:10])/' third_party/gpa/server/backend/backend.go; \
    sed -i 's/Salt:            base64.StdEncoding.EncodeToString(acc.salt),/Salt:            base64.StdEncoding.EncodeToString(acc.salt[:10]),/' third_party/gpa/server/backend/api_auth.go; \
    grep -q 'salt\[:10:10\])' third_party/gpa/server/backend/backend.go; \
    grep -q 'acc.salt\[:10\]' third_party/gpa/server/backend/api_auth.go; \
    go mod edit -replace=github.com/ProtonMail/go-proton-api=./third_party/gpa
COPY *.go ./
RUN go build -trimpath -ldflags="-s -w" -o /out/fakeproton .

FROM gcr.io/distroless/static-debian12:nonroot
COPY --from=build /out/fakeproton /fakeproton
EXPOSE 8080 8081
ENTRYPOINT ["/fakeproton"]
