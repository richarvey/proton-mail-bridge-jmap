// SPDX-License-Identifier: AGPL-3.0-or-later
//! Command dispatch and the small admin commands.

use anyhow::{Context, Result, bail};
use chrono::{DateTime, Utc};

use crate::{CertCmd, Cli, Command, TokenCmd, login_cmd, serve, setup};
use pmbj_server::tls;

fn when(t: Option<i64>) -> String {
    t.and_then(|t| DateTime::<Utc>::from_timestamp(t, 0))
        .map_or_else(
            || "never".to_owned(),
            |d| d.format("%Y-%m-%d %H:%M UTC").to_string(),
        )
}

pub async fn run(cli: Cli) -> Result<()> {
    if matches!(cli.command, Command::Init) {
        return setup::init(&cli);
    }
    let (dir, store) = setup::open_store(&cli)?;
    match &cli.command {
        Command::Init => Ok(()),
        Command::Login {
            username,
            password_stdin,
            token_name,
            no_sync,
        } => {
            let engine = setup::engine(&cli, store);
            login_cmd::login(
                engine,
                username.clone(),
                *password_stdin,
                token_name,
                !no_sync,
            )
            .await
        }
        Command::Logout { email } => {
            let a = store
                .account_by_email(email)?
                .with_context(|| format!("no account {email}"))?;
            let engine = setup::engine(&cli, store.clone());
            // Connect briefly so the Proton session is ended too.
            let _ = engine.reconcile().await;
            engine.remove_account(&a.id).await?;
            println!("Removed {email} and its local data; its tokens no longer work.");
            Ok(())
        }
        Command::Accounts => {
            for a in store.accounts()? {
                println!(
                    "{}  {}  status={}  synced={}",
                    a.id, a.email, a.status, a.sync_messages
                );
            }
            Ok(())
        }
        Command::Status => {
            println!(
                "{} {} ({})",
                pmbj_common::APP_NAME,
                pmbj_common::APP_VERSION,
                pmbj_common::UNOFFICIAL_NOTICE
            );
            println!("data: {}", dir.display());
            for a in store.accounts()? {
                let counts = store.mailbox_counts(&a.id)?;
                let mailboxes = store.mailboxes(&a.id)?;
                let all = mailboxes.iter().find(|m| m.role.as_deref() == Some("all"));
                let total = all
                    .and_then(|m| counts.get(&m.id))
                    .map_or(0, |c| c.total_emails);
                println!();
                println!("{} ({})", a.email, a.id);
                println!(
                    "  status      : {}{}",
                    a.status,
                    if a.status_detail.is_empty() {
                        String::new()
                    } else {
                        format!(" - {}", a.status_detail)
                    }
                );
                println!(
                    "  sync        : labels={} messages={}",
                    a.sync_labels, a.sync_messages
                );
                println!("  last sync   : {}", when(a.last_sync_at));
                println!("  last event  : {}", when(a.last_event_at));
                println!("  mailboxes   : {}", mailboxes.len());
                println!("  messages    : {total}");
                println!(
                    "  tokens      : {}",
                    store
                        .tokens(Some(&a.id))?
                        .iter()
                        .filter(|t| !t.revoked)
                        .count()
                );
            }
            Ok(())
        }
        Command::Token { action } => match action {
            TokenCmd::Create {
                account,
                name,
                expires,
            } => {
                let a = store
                    .account_by_email(account)?
                    .with_context(|| format!("no account {account}"))?;
                let (info, token) = store.create_token(&a.id, name, *expires)?;
                println!(
                    "Token {} for {} (the dashboard can show it again):",
                    info.id, a.email
                );
                println!("{token}");
                Ok(())
            }
            TokenCmd::List { account } => {
                let id = match account {
                    Some(e) => Some(
                        store
                            .account_by_email(e)?
                            .with_context(|| format!("no account {e}"))?
                            .id,
                    ),
                    None => None,
                };
                for t in store.tokens(id.as_deref())? {
                    println!(
                        "{}  {}  {:<20} created {}  last used {}  expires {}{}",
                        t.id,
                        t.account_email,
                        t.name,
                        when(Some(t.created_at)),
                        when(t.last_used),
                        when(t.expires_at),
                        if t.revoked { "  REVOKED" } else { "" }
                    );
                }
                Ok(())
            }
            TokenCmd::Revoke { id } => {
                if !store.revoke_token(id)? {
                    bail!("no token {id}");
                }
                println!("Revoked {id}.");
                Ok(())
            }
        },
        Command::Cert {
            action: CertCmd::Export,
        } => {
            let (cert, _) = tls::load_or_create_self_signed(&store, &[])?;
            print!("{cert}");
            Ok(())
        }
        Command::AdminPassword => {
            let p1 = rpassword::prompt_password("New admin UI password: ")?;
            let p2 = rpassword::prompt_password("Repeat: ")?;
            if p1 != p2 {
                bail!("passwords differ");
            }
            pmbj_web::set_admin_password(&store, &p1)?;
            println!("Admin UI password set.");
            Ok(())
        }
        Command::Serve { .. } => serve::serve(&cli, store).await,
    }
}
