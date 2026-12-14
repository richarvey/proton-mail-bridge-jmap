# ADR 0005: The GUI is a web admin UI in the same binary; optional tray build

Status: accepted · 2026-12-14 (approved in Phase 0 review)

## Context
The brief wants both a CLI and a GUI "like the official Bridge" and one
statically linked binary. Bridge's GUI is a separate C++/Qt6 process that talks
gRPC to the Go core (Bridge `internal/frontend/bridge-gui/README.md`). Native
Rust toolkits (egui, iced, Slint, Tauri) all `dlopen` X11, Wayland or GL, so
none can live in a static musl binary. The server also has to run headless
in Docker (research 04 §7).

## Decision
- The **GUI is a web admin UI** served by the same axum process at `/admin`,
  loopback-only by default, with assets embedded (rust-embed). Pages: accounts
  (add with SRP login + TOTP; remove; resync), status and sync progress,
  JMAP tokens (create, list, revoke), client set-up snippets (aerc), TLS cert
  export, and logs (redacted). Semantic HTML, no framework, WCAG 2.2 AA.
- CLI and admin UI call the same internal service API, so they can't drift.
- **Optional `gui` cargo feature** builds `proton-mail-bridge-jmap-desktop`:
  a tray icon (ksni on Linux, tray-icon on macOS/Windows) with Open dashboard,
  Pause sync and Quit, plus OS keychain storage of the database key
  (keyring). It is dynamically linked and isn't part of the Docker image.
- Not chosen: egui windows (a second UI to maintain), Tauri (webkit2gtk plus a
  JS toolchain), iced (no screen-reader support found), Slint (GPL-3.0-only
  pins the licence).

## Consequences
The static, headless binary has every GUI function. The desktop build is
small, and its only job is integrating with the OS.
