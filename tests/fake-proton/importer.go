// SPDX-License-Identifier: AGPL-3.0-or-later
//
// Message seeding for the test-only fake Proton server (see main.go). The fake
// server has no exported "create message" hook, so we log in as the user with
// a real go-proton-api client and use the normal import endpoint.
package main

import (
	"context"
	"fmt"
	"net/http"
	"sort"
	"sync"

	"github.com/ProtonMail/gluon/async"
	"github.com/ProtonMail/go-proton-api"
	"github.com/ProtonMail/gopenpgp/v2/crypto"
	"github.com/bradenaw/juniper/stream"
)

// controlAppVersion must pass the server's min-app-version check, which splits
// the header on "_" and semver-parses the second part.
const controlAppVersion = "fakeproton-control_999.0.0"

type session struct {
	password    string
	client      *proton.Client
	primaryAddr string
	addrKRs     map[string]*crypto.KeyRing
}

type importer struct {
	m        *proton.Manager
	mu       sync.Mutex
	sessions map[string]*session
}

func newImporter(apiURL string) *importer {
	return &importer{
		m: proton.New(
			proton.WithHostURL(apiURL),
			proton.WithAppVersion(controlAppVersion),
			proton.WithTransport(http.DefaultTransport),
		),
		sessions: map[string]*session{},
	}
}

func (imp *importer) login(ctx context.Context, username, password string) (*session, error) {
	c, _, err := imp.m.NewClientWithLogin(ctx, username, []byte(password))
	if err != nil {
		return nil, httpError{http.StatusUnauthorized, fmt.Errorf("login %s: %w", username, err)}
	}
	s := &session{password: password, client: c}
	if err := s.unlock(ctx); err != nil {
		c.Close()
		return nil, err
	}
	return s, nil
}

// unlock (re)derives the address keyrings the way Bridge does: salted key
// passphrase from /core/v4/keys/salts, then proton.Unlock.
func (s *session) unlock(ctx context.Context) error {
	user, err := s.client.GetUser(ctx)
	if err != nil {
		return fmt.Errorf("get user: %w", err)
	}
	addrs, err := s.client.GetAddresses(ctx)
	if err != nil {
		return fmt.Errorf("get addresses: %w", err)
	}
	salts, err := s.client.GetSalts(ctx)
	if err != nil {
		return fmt.Errorf("get salts: %w", err)
	}
	keyPass, err := salts.SaltForKey([]byte(s.password), user.Keys.Primary().ID)
	if err != nil {
		return fmt.Errorf("salt for key: %w", err)
	}
	_, addrKRs, err := proton.Unlock(user, addrs, keyPass, async.NoopPanicHandler{})
	if err != nil {
		return fmt.Errorf("unlock: %w", err)
	}
	sort.Slice(addrs, func(i, j int) bool { return addrs[i].Order < addrs[j].Order })
	s.addrKRs = addrKRs
	s.primaryAddr = addrs[0].ID
	return nil
}

// session returns a cached logged-in session for username, creating it if needed.
func (imp *importer) session(ctx context.Context, username, password string, fresh bool) (*session, error) {
	if s, ok := imp.sessions[username]; ok && s.password == password && !fresh {
		return s, nil
	} else if ok {
		s.client.Close()
		delete(imp.sessions, username)
	}
	s, err := imp.login(ctx, username, password)
	if err != nil {
		return nil, err
	}
	imp.sessions[username] = s
	return s, nil
}

func (imp *importer) importMessage(ctx context.Context, username, password, addrID string, md proton.ImportMetadata, literal []byte) (string, error) {
	imp.mu.Lock()
	defer imp.mu.Unlock()

	// Try with the cached session first; on failure retry once with a fresh login
	// (covers expired auth, revoked sessions and addresses added after caching).
	var lastErr error
	for _, fresh := range []bool{false, true} {
		s, err := imp.session(ctx, username, password, fresh)
		if err != nil {
			return "", err
		}
		id, err := s.importOne(ctx, addrID, md, literal)
		if err == nil {
			return id, nil
		}
		lastErr = httpError{http.StatusUnprocessableEntity, err}
	}
	return "", lastErr
}

func (s *session) importOne(ctx context.Context, addrID string, md proton.ImportMetadata, literal []byte) (string, error) {
	if addrID == "" {
		addrID = s.primaryAddr
	}
	kr, ok := s.addrKRs[addrID]
	if !ok {
		return "", fmt.Errorf("no unlocked keyring for address %s", addrID)
	}
	md.AddressID = addrID

	str, err := s.client.ImportMessages(ctx, kr, 1, 1, proton.ImportReq{Metadata: md, Message: literal})
	if err != nil {
		return "", fmt.Errorf("import: %w", err)
	}
	res, err := stream.Collect(ctx, str)
	if err != nil {
		return "", fmt.Errorf("import: %w", err)
	}
	if len(res) != 1 {
		return "", fmt.Errorf("import: expected 1 result, got %d", len(res))
	}
	return res[0].MessageID, nil
}
