// SPDX-License-Identifier: AGPL-3.0-or-later
//! proton-mail-bridge-jmap desktop app: runs the JMAP server in the background
//! and shows a tray icon (macOS menu bar, Windows notification area, Linux
//! StatusNotifierItem). Unofficial; not affiliated with Proton AG.

#![cfg_attr(windows, windows_subsystem = "windows")]

use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::{Context, Result};
use pmbj_server::{ServeOptions, Server, TlsMode};
use pmbj_store::Store;

mod icon;
mod keystore;
mod tray;

use tray::links::Links;
use tray::{Shared, Tray};

fn env_addr(name: &str, default: &str) -> Result<SocketAddr> {
    std::env::var(name)
        .unwrap_or_else(|_| default.to_owned())
        .parse()
        .with_context(|| format!("{name} is not an address"))
}

fn init_logging(dir: &std::path::Path) {
    let filter = tracing_subscriber::EnvFilter::try_new(
        std::env::var("PMBJ_LOG").unwrap_or_else(|_| "info".into()),
    )
    .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info"));
    match std::fs::File::create(dir.join("desktop.log")) {
        Ok(f) => {
            let _ = tracing_subscriber::fmt()
                .with_env_filter(filter)
                .with_ansi(false)
                .with_writer(Mutex::new(f))
                .try_init();
        }
        Err(_) => {
            let _ = tracing_subscriber::fmt().with_env_filter(filter).try_init();
        }
    }
}

/// Opens the store and starts the server on a background runtime.
fn start(shared: Arc<Mutex<Shared>>) -> Result<Arc<Store>> {
    let dir = match std::env::var_os("PMBJ_DATA_DIR") {
        Some(d) => d.into(),
        None => pmbj_server::default_data_dir()?,
    };
    std::fs::create_dir_all(&dir).with_context(|| format!("creating {}", dir.display()))?;
    init_logging(&dir);
    tracing::info!(
        "{} desktop {}",
        pmbj_common::APP_NAME,
        pmbj_common::APP_VERSION
    );
    let (key, source) = keystore::master_key(&dir)?;
    tracing::info!(?source, "database key loaded");
    let store = Arc::new(Store::open(&dir.join("data.db"), &key).context("opening the database")?);
    let opts = ServeOptions {
        listen: env_addr("PMBJ_LISTEN", "127.0.0.1:8443")?,
        tls: TlsMode::SelfSigned,
        tls_cert: None,
        tls_key: None,
        tls_names: Vec::new(),
        public_url: None,
        admin_remote: false,
        admin_http: Some(env_addr("PMBJ_ADMIN_LISTEN", "127.0.0.1:8444")?),
    };
    let api = std::env::var("PMBJ_PROTON_API_URL")
        .unwrap_or_else(|_| "https://mail.proton.me/api".into());
    let engine = pmbj_server::engine(store.clone(), &api, std::env::var("PMBJ_APP_VERSION").ok());
    let server = Server::new(engine, opts);
    {
        let mut s = shared
            .lock()
            .map_err(|_| anyhow::anyhow!("state lock poisoned"))?;
        s.jmap_url = server.local_url();
        if let (Some(base), Some(web)) = (server.admin_http_url(), server.admin_web.clone()) {
            s.links = Some(Links { base, web });
        }
    }
    let shared_err = shared.clone();
    std::thread::Builder::new()
        .name("server".into())
        .spawn(move || {
            let rt = match tokio::runtime::Builder::new_multi_thread()
                .enable_all()
                .build()
            {
                Ok(rt) => rt,
                Err(e) => {
                    if let Ok(mut s) = shared_err.lock() {
                        s.error = Some(e.to_string());
                    }
                    return;
                }
            };
            if let Err(e) = rt.block_on(server.run()) {
                tracing::error!(error = %e, "server stopped");
                if let Ok(mut s) = shared_err.lock() {
                    s.error = Some(format!("{e:#}"));
                }
            }
        })?;
    Ok(store)
}

fn main() {
    let shared = Arc::new(Mutex::new(Shared::default()));
    let store = match start(shared.clone()) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("error: {e:#}");
            std::process::exit(1);
        }
    };
    if let Err(e) = run_tray(store, shared) {
        eprintln!("error: {e:#}");
        std::process::exit(1);
    }
}

/// Linux: the KSNI tray runs its own D-Bus thread; we only wait for menu events.
#[cfg(target_os = "linux")]
fn run_tray(store: Arc<Store>, shared: Arc<Mutex<Shared>>) -> Result<()> {
    use tray_icon::menu::MenuEvent;
    let tray = Tray::new(store, shared)?;
    loop {
        match MenuEvent::receiver().recv_timeout(Duration::from_secs(5)) {
            Ok(ev) => {
                if !tray.handle(&ev) {
                    return Ok(());
                }
            }
            Err(_) => tray.refresh(),
        }
    }
}

/// macOS and Windows: a tao event loop on the main thread drives the tray.
#[cfg(not(target_os = "linux"))]
fn run_tray(store: Arc<Store>, shared: Arc<Mutex<Shared>>) -> Result<()> {
    use std::time::Instant;
    use tao::event::{Event, StartCause};
    use tao::event_loop::{ControlFlow, EventLoopBuilder};
    use tray_icon::menu::MenuEvent;

    let mut builder = EventLoopBuilder::<MenuEvent>::with_user_event();
    #[cfg_attr(not(target_os = "macos"), allow(unused_mut))]
    let mut event_loop = builder.build();
    #[cfg(target_os = "macos")]
    {
        use tao::platform::macos::{ActivationPolicy, EventLoopExtMacOS};
        // A menu-bar app: no Dock icon, no app menu.
        event_loop.set_activation_policy(ActivationPolicy::Accessory);
    }
    let proxy = event_loop.create_proxy();
    MenuEvent::set_event_handler(Some(std::sync::Arc::new(move |ev| {
        let _ = proxy.send_event(ev);
    })));
    let mut tray: Option<Tray> = None;
    let mut pending = Some((store, shared));
    event_loop.run(move |event, _, control_flow| {
        *control_flow = ControlFlow::WaitUntil(Instant::now() + Duration::from_secs(5));
        match event {
            // The tray must be created once the loop is running (macOS requirement).
            Event::NewEvents(StartCause::Init) => {
                if let Some((store, shared)) = pending.take() {
                    match Tray::new(store, shared) {
                        Ok(t) => tray = Some(t),
                        Err(e) => {
                            tracing::error!(error = %e, "could not create the tray icon");
                            *control_flow = ControlFlow::Exit;
                        }
                    }
                }
            }
            Event::NewEvents(StartCause::ResumeTimeReached { .. }) => {
                if let Some(t) = &tray {
                    t.refresh();
                }
            }
            Event::UserEvent(ev) => {
                if let Some(t) = &tray
                    && !t.handle(&ev)
                {
                    tray = None;
                    *control_flow = ControlFlow::Exit;
                }
            }
            _ => {}
        }
    })
}
