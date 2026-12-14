# SPDX-License-Identifier: AGPL-3.0-or-later
# Test-only image: go-proton-api's fake Proton server + a JSON control API.

FROM golang:1.26 AS build
WORKDIR /src
ENV CGO_ENABLED=0 GOTOOLCHAIN=local
COPY go.mod go.sum ./
RUN go mod download
COPY *.go ./
RUN go build -trimpath -ldflags="-s -w" -o /out/fakeproton .

FROM gcr.io/distroless/static-debian12:nonroot
COPY --from=build /out/fakeproton /fakeproton
EXPOSE 8080 8081
ENTRYPOINT ["/fakeproton"]
