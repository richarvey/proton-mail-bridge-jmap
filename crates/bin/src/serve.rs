// SPDX-License-Identifier: AGPL-3.0-or-later
//! `serve`: JMAP + admin UI over HTTPS (or HTTP behind a proxy).

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result, bail};
use axum_server::tls_rustls::RustlsConfig;
use pmbj_jmap::{AppState, Limits};
use pmbj_store::Store;

use crate::{Cli, Command, TlsMode, setup, tls};

pub async fn serve(cli: &Cli, store: Arc<Store>) -> Result<()> {
    let Command::Serve {
        listen,
        tls: mode,
        tls_cert,
        tls_key,
        tls_names,
        public_url,
        admin_remote,
    } = &cli.command
    else {
        bail!("not a serve command");
    };
    pmbj_proton::http::install_crypto_provider();
    let engine = setup::engine(cli, store.clone());
    engine.spawn_reconciler(Duration::from_secs(15));

    // Housekeeping: prune the change log (30 days) and stale uploads (1 day).
    let st = store.clone();
    tokio::spawn(async move {
        loop {
            if let Err(e) = st.prune_changelog(30 * 86_400) {
                tracing::warn!(error = %e, "change log pruning failed");
            }
            let _ = st.prune_uploads(86_400);
            tokio::time::sleep(Duration::from_secs(3600)).await;
        }
    });

    let tls_on = *mode != TlsMode::Off;
    let state = AppState {
        engine: engine.clone(),
        limits: Limits::default(),
        public_url: public_url.clone(),
        tls: tls_on,
    };
    let app = pmbj_jmap::router(state).merge(pmbj_web::router(pmbj_web::WebState::new(
        engine.clone(),
        *admin_remote,
        tls_on,
    )));
    let svc = app.into_make_service_with_connect_info::<SocketAddr>();

    if !listen.ip().is_loopback() {
        tracing::warn!(%listen, "listening on a non-loopback address: anyone who can reach it and holds a token can read your mail");
    }
    println!(
        "{} {} — {}",
        pmbj_common::APP_NAME,
        pmbj_common::APP_VERSION,
        pmbj_common::UNOFFICIAL_NOTICE
    );
    match mode {
        TlsMode::Off => {
            if !listen.ip().is_loopback() {
                tracing::warn!(
                    "TLS is off on a non-loopback address; only do this behind a TLS reverse proxy"
                );
            }
            println!(
                "Serving JMAP on http://{listen}/.well-known/jmap and the admin UI on http://{listen}/admin"
            );
            let listener = tokio::net::TcpListener::bind(listen)
                .await
                .with_context(|| format!("binding {listen}"))?;
            axum::serve(listener, svc).await?;
        }
        TlsMode::SelfSigned | TlsMode::Files => {
            let config = match mode {
                TlsMode::Files => {
                    let (c, k) = (
                        tls_cert.as_ref().context("--tls-cert is required")?,
                        tls_key.as_ref().context("--tls-key is required")?,
                    );
                    RustlsConfig::from_pem_file(c, k)
                        .await
                        .context("loading TLS certificate and key")?
                }
                _ => {
                    let (cert, key) = tls::load_or_create_self_signed(&store, tls_names)?;
                    RustlsConfig::from_pem(cert.into_bytes(), key.into_bytes())
                        .await
                        .context("loading TLS certificate")?
                }
            };
            println!(
                "Serving JMAP on https://{listen}/.well-known/jmap and the admin UI on https://{listen}/admin"
            );
            if *mode == TlsMode::SelfSigned {
                println!(
                    "The certificate is self-signed: export it with `cert export` and trust it in your client."
                );
            }
            axum_server::bind_rustls(*listen, config).serve(svc).await?;
        }
    }
    Ok(())
}
