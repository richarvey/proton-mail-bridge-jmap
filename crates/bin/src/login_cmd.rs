// SPDX-License-Identifier: AGPL-3.0-or-later
//! `login`: interactive SRP login with TOTP, mailbox password and human verification.

use std::io::{BufRead, Write};
use std::sync::Arc;

use anyhow::{Result, bail};
use pmbj_engine::Engine;
use pmbj_engine::login::{LoginSession, LoginStep};
use secrecy::SecretString;

fn prompt(label: &str) -> Result<String> {
    print!("{label}");
    std::io::stdout().flush()?;
    let mut line = String::new();
    std::io::stdin().lock().read_line(&mut line)?;
    Ok(line.trim().to_owned())
}

fn secret(label: &str) -> Result<SecretString> {
    Ok(SecretString::from(rpassword::prompt_password(label)?))
}

pub async fn login(
    engine: Arc<Engine>,
    username: Option<String>,
    password_stdin: bool,
    token_name: &str,
    sync: bool,
) -> Result<()> {
    println!("{}", pmbj_common::UNOFFICIAL_NOTICE);
    let username = match username {
        Some(u) => u,
        None => prompt("Proton username or email: ")?,
    };
    let password = if password_stdin {
        let mut line = String::new();
        std::io::stdin().lock().read_line(&mut line)?;
        SecretString::from(line.trim_end_matches(['\r', '\n']).to_owned())
    } else {
        secret("Proton password: ")?
    };

    let started = LoginSession::start(
        engine.clone(),
        &username,
        password.clone(),
        None,
        token_name,
    )
    .await;
    let (mut session, mut step) = match started {
        Ok(v) => v,
        Err(pmbj_engine::Error::Proton(pmbj_proton::Error::HumanVerification(hv))) => {
            println!();
            println!(
                "Proton is asking for human verification ({}).",
                hv.human_verification_methods.join(", ")
            );
            println!(
                "This program will not attempt it. Open this link in your own browser and complete it:"
            );
            println!();
            println!("    {}", hv.verify_url());
            println!();
            let answer = prompt("Press Enter once you have finished (or type 'q' to stop): ")?;
            if answer.eq_ignore_ascii_case("q") {
                bail!("login cancelled");
            }
            match LoginSession::start(engine.clone(), &username, password, Some(&hv), token_name)
                .await
            {
                Ok(v) => v,
                Err(pmbj_engine::Error::Proton(pmbj_proton::Error::HumanVerification(_))) => {
                    bail!("Proton still requires human verification; stopping. Try again later.")
                }
                Err(e) => return Err(e.into()),
            }
        }
        Err(e) => return Err(e.into()),
    };

    loop {
        step = match step {
            LoginStep::NeedTotp => {
                let code = prompt("Two-factor code: ")?;
                session.totp(&code).await?
            }
            LoginStep::NeedMailboxPassword => {
                let pw = secret("Mailbox password: ")?;
                session.mailbox_password(pw).await?
            }
            LoginStep::Done { account, token } => {
                println!();
                println!("Logged in as {}.", account.email);
                if sync {
                    println!("Running the initial sync (labels and message metadata)...");
                    engine.reconcile().await?;
                    wait_for_sync(&engine, &account.id).await?;
                }
                print_credentials(&account.email, &account.id, &token);
                return Ok(());
            }
        };
    }
}

async fn wait_for_sync(engine: &Arc<Engine>, id: &str) -> Result<()> {
    let mut last = 0i64;
    loop {
        let a = engine.store().account(id)?;
        if a.sync_messages {
            println!("Sync complete.");
            return Ok(());
        }
        if a.status == "error" || a.status == "needs_login" {
            bail!("sync stopped: {}", a.status_detail);
        }
        let n = engine
            .store()
            .mailbox_counts(id)?
            .values()
            .map(|c| c.total_emails)
            .max()
            .unwrap_or(0);
        if n != last {
            println!("  {n} messages so far");
            last = n;
        }
        tokio::time::sleep(std::time::Duration::from_secs(2)).await;
    }
}

fn print_credentials(email: &str, account_id: &str, token: &str) {
    println!();
    println!("Client credentials for {email} (shown once; store them in your mail client):");
    println!();
    println!("    Account id : {account_id}");
    println!("    Token      : {token}");
    println!();
    println!("aerc example (accounts.conf):");
    println!("    source   = jmap+oauthbearer://:{token}@127.0.0.1:8443/.well-known/jmap");
    println!("    outgoing = jmap://");
    println!();
    println!("Create more tokens with `token create --account {email} --name <device>`.");
}
