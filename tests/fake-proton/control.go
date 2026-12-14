// SPDX-License-Identifier: AGPL-3.0-or-later
//
// Control API for the test-only fake Proton server (see main.go).
package main

import (
	"encoding/base64"
	"encoding/json"
	"errors"
	"fmt"
	"net/http"
	"sync"
	"time"

	"github.com/Masterminds/semver/v3"
	"github.com/ProtonMail/go-proton-api"
	"github.com/ProtonMail/go-proton-api/server"
)

type control struct {
	// keyMu serialises key generation: FastGenerateKey locks one shared
	// precomputed key in place, which corrupts it under concurrent calls.
	keyMu     sync.Mutex
	srv       *server.Server
	publicURL string
	imp       *importer
}

func newControl(srv *server.Server, internalURL, publicURL string) *control {
	return &control{srv: srv, publicURL: publicURL, imp: newImporter(internalURL)}
}

func (c *control) routes() http.Handler {
	mux := http.NewServeMux()
	mux.HandleFunc("GET /health", c.health)
	mux.HandleFunc("POST /users", c.createUser)
	mux.HandleFunc("POST /addresses", c.createAddress)
	mux.HandleFunc("POST /labels", c.createLabel)
	mux.HandleFunc("POST /import", c.importMessage)
	mux.HandleFunc("POST /refresh", c.refresh)
	mux.HandleFunc("POST /config", c.config)
	return mux
}

// httpError carries an HTTP status with an error.
type httpError struct {
	status int
	err    error
}

func (e httpError) Error() string { return e.err.Error() }

func badRequest(format string, args ...any) error {
	return httpError{http.StatusBadRequest, fmt.Errorf(format, args...)}
}

func writeJSON(w http.ResponseWriter, status int, v any) {
	w.Header().Set("Content-Type", "application/json")
	w.WriteHeader(status)
	_ = json.NewEncoder(w).Encode(v)
}

func writeErr(w http.ResponseWriter, err error) {
	status := http.StatusInternalServerError
	var he httpError
	if errors.As(err, &he) {
		status = he.status
	}
	writeJSON(w, status, map[string]string{"error": err.Error()})
}

func decode(r *http.Request, v any) error {
	dec := json.NewDecoder(r.Body)
	dec.DisallowUnknownFields()
	if err := dec.Decode(v); err != nil {
		return badRequest("invalid JSON body: %v", err)
	}
	return nil
}

func (c *control) health(w http.ResponseWriter, _ *http.Request) {
	writeJSON(w, http.StatusOK, map[string]any{"ok": true, "api_url": c.publicURL})
}

func (c *control) createUser(w http.ResponseWriter, r *http.Request) {
	var req struct{ Username, Password string }
	if err := decode(r, &req); err != nil {
		writeErr(w, err)
		return
	}
	if req.Username == "" || req.Password == "" {
		writeErr(w, badRequest("username and password are required"))
		return
	}
	c.keyMu.Lock()
	userID, addrID, err := c.srv.CreateUser(req.Username, []byte(req.Password))
	c.keyMu.Unlock()
	if err != nil {
		writeErr(w, httpError{http.StatusUnprocessableEntity, err})
		return
	}
	writeJSON(w, http.StatusOK, map[string]string{
		"user_id":    userID,
		"address_id": addrID,
		"email":      req.Username + "@" + c.srv.GetDomain(),
	})
}

func (c *control) createAddress(w http.ResponseWriter, r *http.Request) {
	var req struct {
		UserID   string `json:"user_id"`
		Email    string `json:"email"`
		Password string `json:"password"`
	}
	if err := decode(r, &req); err != nil {
		writeErr(w, err)
		return
	}
	if req.UserID == "" || req.Email == "" || req.Password == "" {
		writeErr(w, badRequest("user_id, email and password are required"))
		return
	}
	c.keyMu.Lock()
	addrID, err := c.srv.CreateAddress(req.UserID, req.Email, []byte(req.Password), true)
	c.keyMu.Unlock()
	if err != nil {
		writeErr(w, httpError{http.StatusUnprocessableEntity, err})
		return
	}
	writeJSON(w, http.StatusOK, map[string]string{"address_id": addrID})
}

func (c *control) createLabel(w http.ResponseWriter, r *http.Request) {
	var req struct {
		UserID   string `json:"user_id"`
		Name     string `json:"name"`
		ParentID string `json:"parent_id"`
		Type     string `json:"type"`
	}
	if err := decode(r, &req); err != nil {
		writeErr(w, err)
		return
	}
	if req.UserID == "" || req.Name == "" {
		writeErr(w, badRequest("user_id and name are required"))
		return
	}
	var lt proton.LabelType
	switch req.Type {
	case "folder":
		lt = proton.LabelTypeFolder
	case "label", "":
		lt = proton.LabelTypeLabel
	default:
		writeErr(w, badRequest("type must be \"folder\" or \"label\""))
		return
	}
	labelID, err := c.srv.CreateLabel(req.UserID, req.Name, req.ParentID, lt)
	if err != nil {
		writeErr(w, httpError{http.StatusUnprocessableEntity, err})
		return
	}
	writeJSON(w, http.StatusOK, map[string]string{"label_id": labelID})
}

func (c *control) importMessage(w http.ResponseWriter, r *http.Request) {
	var req struct {
		Username     string    `json:"username"`
		Password     string    `json:"password"`
		AddressID    string    `json:"address_id"`
		LabelIDs     *[]string `json:"label_ids"`
		Unread       bool      `json:"unread"`
		Flags        string    `json:"flags"`
		RFC822Base64 string    `json:"rfc822_base64"`
	}
	if err := decode(r, &req); err != nil {
		writeErr(w, err)
		return
	}
	if req.Username == "" || req.Password == "" || req.RFC822Base64 == "" {
		writeErr(w, badRequest("username, password and rfc822_base64 are required"))
		return
	}
	literal, err := base64.StdEncoding.DecodeString(req.RFC822Base64)
	if err != nil {
		writeErr(w, badRequest("rfc822_base64: %v", err))
		return
	}
	var flags proton.MessageFlag
	switch req.Flags {
	case "received", "":
		flags = proton.MessageFlagReceived
	case "sent":
		flags = proton.MessageFlagSent
	default:
		writeErr(w, badRequest("flags must be \"received\" or \"sent\""))
		return
	}
	// Absent label_ids defaults to Inbox; an explicit [] means no labels
	// (the message is then only in All Mail).
	labelIDs := []string{proton.InboxLabel}
	if req.LabelIDs != nil {
		labelIDs = *req.LabelIDs
	}

	msgID, err := c.imp.importMessage(r.Context(), req.Username, req.Password, req.AddressID, proton.ImportMetadata{
		LabelIDs: labelIDs,
		Unread:   proton.Bool(req.Unread),
		Flags:    flags,
	}, literal)
	if err != nil {
		writeErr(w, err)
		return
	}
	writeJSON(w, http.StatusOK, map[string]string{"message_id": msgID})
}

func (c *control) refresh(w http.ResponseWriter, r *http.Request) {
	var req struct {
		UserID string `json:"user_id"`
	}
	if err := decode(r, &req); err != nil {
		writeErr(w, err)
		return
	}
	if err := c.srv.RefreshUser(req.UserID, proton.RefreshMail); err != nil {
		writeErr(w, httpError{http.StatusUnprocessableEntity, err})
		return
	}
	writeJSON(w, http.StatusOK, map[string]bool{"ok": true})
}

func (c *control) config(w http.ResponseWriter, r *http.Request) {
	var req struct {
		MinAppVersion      *string `json:"min_app_version"`
		AuthLifeSecs       *int    `json:"auth_life_secs"`
		MaxUpdatesPerEvent *int    `json:"max_updates_per_event"`
		Offline            *bool   `json:"offline"`
	}
	if err := decode(r, &req); err != nil {
		writeErr(w, err)
		return
	}
	applied := map[string]any{}
	if req.MinAppVersion != nil {
		if *req.MinAppVersion == "" {
			c.srv.SetMinAppVersion(nil)
		} else {
			v, err := semver.NewVersion(*req.MinAppVersion)
			if err != nil {
				writeErr(w, badRequest("min_app_version: %v", err))
				return
			}
			c.srv.SetMinAppVersion(v)
		}
		applied["min_app_version"] = *req.MinAppVersion
	}
	if req.AuthLifeSecs != nil {
		c.srv.SetAuthLife(time.Duration(*req.AuthLifeSecs) * time.Second)
		applied["auth_life_secs"] = *req.AuthLifeSecs
	}
	if req.MaxUpdatesPerEvent != nil {
		c.srv.SetMaxUpdatesPerEvent(*req.MaxUpdatesPerEvent)
		applied["max_updates_per_event"] = *req.MaxUpdatesPerEvent
	}
	if req.Offline != nil {
		c.srv.SetOffline(*req.Offline)
		applied["offline"] = *req.Offline
	}
	writeJSON(w, http.StatusOK, map[string]any{"ok": true, "applied": applied})
}
