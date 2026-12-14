// SPDX-License-Identifier: AGPL-3.0-or-later
//! `serve`: JMAP + admin UI over HTTPS (or HTTP behind a proxy).

use std::sync::Arc;

use anyhow::{Result, bail};
use pmbj_server::{ServeOptions, Server};
use pmbj_store::Store;

use crate::{Cli, Command, TlsMode, setup};

pub async fn serve(cli: &Cli, store: Arc<Store>) -> Result<()> {
    let Command::Serve {
        listen,
        tls,
        tls_cert,
        tls_key,
        tls_names,
        public_url,
        admin_remote,
    } = &cli.command
    else {
        bail!("not a serve command");
    };
    let opts = ServeOptions {
        listen: *listen,
        tls: match tls {
            TlsMode::SelfSigned => pmbj_server::TlsMode::SelfSigned,
            TlsMode::Files => pmbj_server::TlsMode::Files,
            TlsMode::Off => pmbj_server::TlsMode::Off,
        },
        tls_cert: tls_cert.clone(),
        tls_key: tls_key.clone(),
        tls_names: tls_names.clone(),
        public_url: public_url.clone(),
        admin_remote: *admin_remote,
        admin_http: None,
    };
    let server = Server::new(setup::engine(cli, store), opts);
    println!(
        "{} {} — {}",
        pmbj_common::APP_NAME,
        pmbj_common::APP_VERSION,
        pmbj_common::UNOFFICIAL_NOTICE
    );
    println!(
        "JMAP: {}/.well-known/jmap   Admin UI: {}/admin",
        server.local_url(),
        server.local_url()
    );
    if *tls == TlsMode::SelfSigned {
        println!(
            "The certificate is self-signed: export it with `cert export` and trust it in your client."
        );
    }
    server.run().await
}
