// SPDX-License-Identifier: AGPL-3.0-or-later
//
// fakeproton is a TEST-ONLY tool. It wraps the fake Proton API server shipped
// in go-proton-api's `server` package (MIT licensed, Copyright (c) 2020 James
// Houlahan, https://github.com/ProtonMail/go-proton-api) and adds a small JSON
// control API for seeding users, labels and messages from integration tests.
// It must never be used with real accounts or real credentials.
package main

import (
	"fmt"
	"log"
	"net"
	"net/http"
	"os"
	"strconv"
	"strings"
	"time"

	"github.com/ProtonMail/go-proton-api/server"
	"github.com/ProtonMail/go-proton-api/server/backend"
)

func main() {
	apiAddr := envOr("API_ADDR", "0.0.0.0:8080")
	ctlAddr := envOr("CONTROL_ADDR", "0.0.0.0:8081")
	domain := envOr("DOMAIN", "proton.local")

	if envOr("FAST_KEYS", "1") == "1" {
		// Shared precomputed RSA-1024 key: insecure, but makes CreateUser fast.
		backend.GenerateKey = backend.FastGenerateKey
	}

	l, err := net.Listen("tcp", apiAddr)
	if err != nil {
		log.Fatalf("listen %s: %v", apiAddr, err)
	}

	opts := []server.Option{
		server.WithTLS(false),
		server.WithListener(l),
		server.WithDomain(domain),
	}

	if rl := os.Getenv("RATE_LIMIT"); rl != "" {
		limit, window, err := parseRateLimit(rl)
		if err != nil {
			log.Fatalf("RATE_LIMIT: %v", err)
		}
		opts = append(opts, server.WithRateLimit(limit, window))
		log.Printf("rate limit: %d requests per %s", limit, window)
	}

	srv := server.New(opts...)
	defer srv.Close()

	// GetHostURL reflects the bind address (e.g. http://0.0.0.0:8080). The
	// in-process client used for imports always talks to loopback.
	_, port, _ := net.SplitHostPort(l.Addr().String())
	internalURL := "http://127.0.0.1:" + port

	publicURL := envOr("PUBLIC_API_URL", srv.GetHostURL())

	ctl := newControl(srv, internalURL, publicURL)

	log.Printf("fake Proton API listening on %s (GetHostURL=%s, public=%s)", apiAddr, srv.GetHostURL(), publicURL)
	log.Printf("control API listening on %s", ctlAddr)

	if err := http.ListenAndServe(ctlAddr, ctl.routes()); err != nil {
		log.Fatalf("control API: %v", err)
	}
}

func envOr(key, def string) string {
	if v := os.Getenv(key); v != "" {
		return v
	}
	return def
}

// parseRateLimit parses "N/SECONDS", e.g. "10/1".
func parseRateLimit(s string) (int, time.Duration, error) {
	n, secs, ok := strings.Cut(s, "/")
	if !ok {
		return 0, 0, fmt.Errorf("expected N/SECONDS, got %q", s)
	}
	limit, err := strconv.Atoi(n)
	if err != nil || limit <= 0 {
		return 0, 0, fmt.Errorf("bad limit %q", n)
	}
	sec, err := strconv.Atoi(secs)
	if err != nil || sec <= 0 {
		return 0, 0, fmt.Errorf("bad window %q", secs)
	}
	return limit, time.Duration(sec) * time.Second, nil
}
