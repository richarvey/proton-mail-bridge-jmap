// SPDX-License-Identifier: AGPL-3.0-or-later
//! Tray menu, actions and status. All menu objects live on the main thread.

use std::sync::{Arc, Mutex};

use links::Links;
use pmbj_store::Store;
use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, TrayIcon, TrayIconBuilder};

/// What the tray needs from the running server.
pub mod links {
    /// Builds sign-in links into the local admin UI.
    pub struct Links {
        pub base: String,
        pub web: pmbj_web::WebState,
    }

    impl Links {
        #[must_use]
        pub fn url(&self, next: &str) -> String {
            format!("{}{}", self.base, self.web.one_time_login_path(next))
        }
    }
}

/// Shared server status, written by the server thread.
#[derive(Default)]
pub struct Shared {
    pub error: Option<String>,
    pub links: Option<Links>,
    pub jmap_url: String,
}

pub struct Tray {
    _icon: TrayIcon,
    status: MenuItem,
    open: MenuItem,
    add: MenuItem,
    cert: MenuItem,
    copy: MenuItem,
    quit: MenuItem,
    store: Arc<Store>,
    shared: Arc<Mutex<Shared>>,
}

fn lock(s: &Mutex<Shared>) -> std::sync::MutexGuard<'_, Shared> {
    match s.lock() {
        Ok(g) => g,
        Err(p) => p.into_inner(),
    }
}

impl Tray {
    pub fn new(store: Arc<Store>, shared: Arc<Mutex<Shared>>) -> anyhow::Result<Self> {
        let status = MenuItem::new("Starting…", false, None);
        let open = MenuItem::new("Open dashboard", true, None);
        let add = MenuItem::new("Add a Proton account…", true, None);
        let cert = MenuItem::new("Download TLS certificate", true, None);
        let copy = MenuItem::new("Show JMAP address", true, None);
        let quit = MenuItem::new("Quit", true, None);
        let menu = Menu::new();
        menu.append_items(&[
            &status,
            &PredefinedMenuItem::separator(),
            &open,
            &add,
            &cert,
            &copy,
            &PredefinedMenuItem::separator(),
            &quit,
        ])?;
        let template = cfg!(target_os = "macos");
        let icon = Icon::from_rgba(crate::icon::envelope(32, template), 32, 32)?;
        let tooltip = format!("{} (unofficial)", pmbj_common::APP_NAME);
        let builder = TrayIconBuilder::new()
            .with_menu(Box::new(menu))
            .with_tooltip(tooltip);
        // macOS draws a template image in the menu bar's colour (light or dark).
        #[cfg(target_os = "macos")]
        let builder = builder.with_icon_templated(icon);
        #[cfg(not(target_os = "macos"))]
        let builder = builder.with_icon(icon);
        let tray = Self {
            _icon: builder.build()?,
            status,
            open,
            add,
            cert,
            copy,
            quit,
            store,
            shared,
        };
        tray.refresh();
        Ok(tray)
    }

    /// Updates the status line from the database and the server state.
    pub fn refresh(&self) {
        let text = {
            let s = lock(&self.shared);
            match &s.error {
                Some(e) => format!("Error: {e}"),
                None if s.links.is_none() => "Starting…".to_owned(),
                None => self.summary(),
            }
        };
        self.status.set_text(text);
    }

    fn summary(&self) -> String {
        let accounts = self.store.accounts().unwrap_or_default();
        if accounts.is_empty() {
            return "No accounts yet".to_owned();
        }
        let attention = accounts.iter().filter(|a| a.status != "active").count();
        let syncing = accounts
            .iter()
            .filter(|a| a.status == "active" && !a.sync_messages)
            .count();
        let n = accounts.len();
        let base = format!("{n} account{}", if n == 1 { "" } else { "s" });
        match (attention, syncing) {
            (0, 0) => format!("{base} · up to date"),
            (0, s) => format!("{base} · syncing {s}"),
            (a, _) => format!("{base} · {a} need attention"),
        }
    }

    fn open_admin(&self, next: &str) {
        let url = lock(&self.shared).links.as_ref().map(|l| l.url(next));
        match url {
            Some(u) => {
                if let Err(e) = open::that_detached(&u) {
                    tracing::warn!(error = %e, "could not open the browser");
                }
            }
            None => tracing::info!("server is not ready yet"),
        }
    }

    /// Handles a menu click. Returns false when the app should exit.
    pub fn handle(&self, ev: &MenuEvent) -> bool {
        if ev.id == *self.quit.id() {
            return false;
        }
        if ev.id == *self.open.id() {
            self.open_admin("/admin");
        } else if ev.id == *self.add.id() {
            self.open_admin("/admin/accounts/new");
        } else if ev.id == *self.cert.id() {
            self.open_admin("/admin/cert.pem");
        } else if ev.id == *self.copy.id() {
            let url = lock(&self.shared).jmap_url.clone();
            self.status
                .set_text(format!("JMAP: {url}/.well-known/jmap"));
            return true;
        }
        self.refresh();
        true
    }
}
