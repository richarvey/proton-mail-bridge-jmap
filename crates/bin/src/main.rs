// SPDX-License-Identifier: AGPL-3.0-or-later
//! proton-mail-bridge-jmap: an unofficial JMAP server for Proton Mail.

use std::net::SocketAddr;
use std::path::PathBuf;

use clap::{Parser, Subcommand, ValueEnum};

mod commands;
mod login_cmd;
mod serve;
mod setup;

#[derive(Parser, Debug)]
#[command(name = pmbj_common::APP_NAME, version, about = "Unofficial JMAP server for Proton Mail.", long_about = None)]
pub struct Cli {
    /// Directory holding the encrypted database, TLS files and salt.
    #[arg(long, env = "PMBJ_DATA_DIR", global = true)]
    pub data_dir: Option<PathBuf>,
    /// File with the 32-byte master key (raw or 64 hex chars). Preferred for Docker secrets.
    #[arg(long, env = "PMBJ_KEY_FILE", global = true)]
    pub key_file: Option<PathBuf>,
    /// Proton API base URL.
    #[arg(
        long,
        env = "PMBJ_PROTON_API_URL",
        default_value = "https://mail.proton.me/api",
        global = true
    )]
    pub proton_api_url: String,
    /// Value of the x-pm-appversion header. Must identify this project honestly.
    #[arg(long, env = "PMBJ_APP_VERSION", global = true)]
    pub app_version: Option<String>,
    /// Log filter, e.g. `info` or `pmbj_engine=debug`.
    #[arg(long, env = "PMBJ_LOG", default_value = "info", global = true)]
    pub log: String,
    #[command(subcommand)]
    pub command: Command,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, ValueEnum)]
pub enum TlsMode {
    /// Generate and keep a self-signed certificate (export with `cert export`).
    SelfSigned,
    /// Use --tls-cert and --tls-key.
    Files,
    /// Plain HTTP; only behind a TLS reverse proxy.
    Off,
}

#[derive(Subcommand, Debug)]
pub enum Command {
    /// Create the data directory and a master key file.
    Init,
    /// Log in to a Proton account (SRP, TOTP, mailbox password), sync, and print client credentials.
    Login {
        /// Proton username or email (prompted if omitted).
        #[arg(long, env = "PMBJ_PROTON_USERNAME")]
        username: Option<String>,
        /// Read the Proton password from stdin instead of prompting.
        #[arg(long)]
        password_stdin: bool,
        /// Name for the client token this login issues.
        #[arg(long, default_value = "default")]
        token_name: String,
        /// Skip the initial sync (the server does it on start).
        #[arg(long)]
        no_sync: bool,
    },
    /// Remove an account: log out of Proton and delete its local data.
    Logout { email: String },
    /// List accounts.
    Accounts,
    /// Show sync state, last event and counts.
    Status,
    /// Manage JMAP client tokens.
    Token {
        #[command(subcommand)]
        action: TokenCmd,
    },
    /// TLS certificate helpers.
    Cert {
        #[command(subcommand)]
        action: CertCmd,
    },
    /// Set the password for the admin web UI.
    AdminPassword,
    /// Run the JMAP server and the admin UI.
    Serve {
        /// Address to listen on. Loopback by default; see the README before exposing it.
        #[arg(long, env = "PMBJ_LISTEN", default_value = "127.0.0.1:8443")]
        listen: SocketAddr,
        #[arg(long, env = "PMBJ_TLS", value_enum, default_value_t = TlsMode::SelfSigned)]
        tls: TlsMode,
        #[arg(long, env = "PMBJ_TLS_CERT")]
        tls_cert: Option<PathBuf>,
        #[arg(long, env = "PMBJ_TLS_KEY")]
        tls_key: Option<PathBuf>,
        /// Extra DNS names / IPs for the self-signed certificate (comma separated).
        #[arg(long, env = "PMBJ_TLS_NAMES", value_delimiter = ',')]
        tls_names: Vec<String>,
        /// Public base URL clients use, if behind a proxy (e.g. https://mail.example.org).
        #[arg(long, env = "PMBJ_PUBLIC_URL")]
        public_url: Option<String>,
        /// Serve the admin UI on non-loopback addresses too (off by default).
        #[arg(long, env = "PMBJ_ADMIN_REMOTE")]
        admin_remote: bool,
    },
}

#[derive(Subcommand, Debug)]
pub enum TokenCmd {
    /// Create a token for one account. The dashboard can show it again later.
    Create {
        /// Account email.
        #[arg(long)]
        account: String,
        /// Device or client name.
        #[arg(long)]
        name: String,
        /// Expire after this many days.
        #[arg(long)]
        expires: Option<u32>,
    },
    /// List tokens (never shows the secrets).
    List {
        #[arg(long)]
        account: Option<String>,
    },
    /// Revoke a token by id.
    Revoke { id: String },
}

#[derive(Subcommand, Debug)]
pub enum CertCmd {
    /// Print the self-signed certificate (PEM) for clients to trust.
    Export,
}

fn main() -> std::process::ExitCode {
    let cli = Cli::parse();
    setup::init_logging(&cli.log);
    let rt = match tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
    {
        Ok(rt) => rt,
        Err(e) => {
            eprintln!("error: could not start runtime: {e}");
            return std::process::ExitCode::FAILURE;
        }
    };
    match rt.block_on(commands::run(cli)) {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e:#}");
            std::process::ExitCode::FAILURE
        }
    }
}
