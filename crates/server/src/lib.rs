// SPDX-License-Identifier: AGPL-3.0-or-later
//! The server: engine, JMAP routes, admin UI and TLS, ready to run. Used by the
//! `proton-mail-bridge-jmap` CLI and by the desktop tray app.

use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result};
use axum_server::tls_rustls::RustlsConfig;
use pmbj_engine::{Engine, EngineConfig};
use pmbj_jmap::{AppState, Limits};
use pmbj_proton::ProtonConfig;
use pmbj_store::Store;
use pmbj_web::WebState;

pub mod tls;

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum TlsMode {
    SelfSigned,
    Files,
    Off,
}

#[derive(Clone, Debug)]
pub struct ServeOptions {
    pub listen: SocketAddr,
    pub tls: TlsMode,
    pub tls_cert: Option<PathBuf>,
    pub tls_key: Option<PathBuf>,
    pub tls_names: Vec<String>,
    pub public_url: Option<String>,
    pub admin_remote: bool,
    /// Extra plain-HTTP listener serving only the admin UI. Must be loopback.
    /// The desktop app uses it so the browser shows no certificate warning.
    pub admin_http: Option<SocketAddr>,
}

/// The platform's data directory for this app (XDG on Linux, Application
/// Support on macOS, AppData on Windows).
pub fn default_data_dir() -> Result<PathBuf> {
    dirs::data_dir()
        .map(|d| d.join(pmbj_common::APP_NAME))
        .context("cannot find a data directory; pass --data-dir")
}

pub fn engine(store: Arc<Store>, proton_api_url: &str, app_version: Option<String>) -> Arc<Engine> {
    let proton = ProtonConfig {
        base_url: proton_api_url.to_owned(),
        app_version: app_version.unwrap_or_else(pmbj_common::default_app_version),
        ..ProtonConfig::default()
    };
    Engine::new(
        store,
        EngineConfig {
            proton,
            ..EngineConfig::default()
        },
    )
}

/// A configured server, not yet listening.
pub struct Server {
    pub engine: Arc<Engine>,
    pub web: WebState,
    /// Admin UI state for the plain-HTTP admin listener, if configured.
    pub admin_web: Option<WebState>,
    store: Arc<Store>,
    opts: ServeOptions,
}

impl Server {
    #[must_use]
    pub fn new(engine: Arc<Engine>, opts: ServeOptions) -> Self {
        let store = engine.store().clone();
        let web = WebState::new(engine.clone(), opts.admin_remote, opts.tls != TlsMode::Off);
        let admin_web = opts
            .admin_http
            .map(|_| WebState::new(engine.clone(), false, false));
        Self {
            engine,
            web,
            admin_web,
            store,
            opts,
        }
    }

    /// Base URL a browser on this machine uses to reach the server.
    #[must_use]
    pub fn local_url(&self) -> String {
        let scheme = if self.opts.tls == TlsMode::Off {
            "http"
        } else {
            "https"
        };
        let host = if self.opts.listen.ip().is_unspecified() || self.opts.listen.ip().is_loopback()
        {
            "localhost".to_owned()
        } else {
            self.opts.listen.ip().to_string()
        };
        format!("{scheme}://{host}:{}", self.opts.listen.port())
    }

    /// URL of the plain-HTTP admin listener, if configured.
    #[must_use]
    pub fn admin_http_url(&self) -> Option<String> {
        self.opts
            .admin_http
            .map(|a| format!("http://localhost:{}", a.port()))
    }

    /// Starts background work (account reconciler, housekeeping) and serves
    /// until the listener fails.
    pub async fn run(self) -> Result<()> {
        pmbj_proton::http::install_crypto_provider();
        self.engine.spawn_reconciler(Duration::from_secs(15));
        let st = self.store.clone();
        tokio::spawn(async move {
            loop {
                if let Err(e) = st.prune_changelog(30 * 86_400) {
                    tracing::warn!(error = %e, "change log pruning failed");
                }
                let _ = st.prune_uploads(86_400);
                tokio::time::sleep(Duration::from_secs(3600)).await;
            }
        });
        let o = &self.opts;
        let tls_on = o.tls != TlsMode::Off;
        let state = AppState {
            engine: self.engine.clone(),
            limits: Limits::default(),
            public_url: o.public_url.clone(),
            tls: tls_on,
        };
        let app = pmbj_jmap::router(state).merge(pmbj_web::router(self.web.clone()));
        let svc = app.into_make_service_with_connect_info::<SocketAddr>();
        if let (Some(addr), Some(web)) = (o.admin_http, self.admin_web.clone()) {
            anyhow::ensure!(
                addr.ip().is_loopback(),
                "the plain-HTTP admin listener must be on a loopback address"
            );
            let listener = tokio::net::TcpListener::bind(addr)
                .await
                .with_context(|| format!("binding {addr}"))?;
            let admin = pmbj_web::router(web).into_make_service_with_connect_info::<SocketAddr>();
            tracing::info!("admin UI on http://{addr}/admin");
            tokio::spawn(async move {
                if let Err(e) = axum::serve(listener, admin).await {
                    tracing::error!(error = %e, "admin listener stopped");
                }
            });
        }
        if !o.listen.ip().is_loopback() {
            tracing::warn!(listen = %o.listen, "listening on a non-loopback address: anyone who can reach it and holds a token can read your mail");
        }
        match o.tls {
            TlsMode::Off => {
                if !o.listen.ip().is_loopback() {
                    tracing::warn!(
                        "TLS is off on a non-loopback address; only do this behind a TLS reverse proxy"
                    );
                }
                tracing::info!(
                    "serving JMAP on http://{}/.well-known/jmap and the admin UI on /admin",
                    o.listen
                );
                let listener = tokio::net::TcpListener::bind(o.listen)
                    .await
                    .with_context(|| format!("binding {}", o.listen))?;
                axum::serve(listener, svc).await?;
            }
            TlsMode::SelfSigned | TlsMode::Files => {
                let config = if o.tls == TlsMode::Files {
                    let c = o.tls_cert.as_ref().context("--tls-cert is required")?;
                    let k = o.tls_key.as_ref().context("--tls-key is required")?;
                    RustlsConfig::from_pem_file(c, k)
                        .await
                        .context("loading TLS certificate and key")?
                } else {
                    let (cert, key) = tls::load_or_create_self_signed(&self.store, &o.tls_names)?;
                    RustlsConfig::from_pem(cert.into_bytes(), key.into_bytes())
                        .await
                        .context("loading TLS certificate")?
                };
                tracing::info!(
                    "serving JMAP on https://{}/.well-known/jmap and the admin UI on /admin",
                    o.listen
                );
                axum_server::bind_rustls(o.listen, config)
                    .serve(svc)
                    .await
                    .with_context(|| format!("serving on {}", o.listen))?;
            }
        }
        Ok(())
    }
}
