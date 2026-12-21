// SPDX-License-Identifier: AGPL-3.0-or-later
//! Method dispatch.

use serde_json::{Map, Value};

use crate::envelope::Ctx;
use crate::error::{MResult, MethodError};
use crate::{
    email_get, email_query, email_set, mailbox, mailbox_set, misc, submission, submission_query,
};

pub async fn call(ctx: &mut Ctx, name: &str, args: Map<String, Value>) -> MResult<Value> {
    if name == "Core/echo" {
        return Ok(Value::Object(args));
    }
    ctx.check_account(&args)?;
    match name {
        "Mailbox/get" => mailbox::get(ctx, args),
        "Mailbox/changes" => misc::changes(ctx, args, pmbj_store::changes::kind::MAILBOX, true),
        "Mailbox/query" => mailbox::query(ctx, args),
        "Mailbox/queryChanges" => Err(MethodError::cannot_calculate_changes()),
        "Mailbox/set" => mailbox_set::set(ctx, args).await,
        "Email/get" => email_get::get(ctx, args).await,
        "Email/changes" => misc::changes(ctx, args, pmbj_store::changes::kind::EMAIL, false),
        "Email/query" => email_query::query(ctx, args),
        "Email/queryChanges" => email_query::query_changes(ctx, args),
        "Email/set" => email_set::set(ctx, args).await,
        "Email/import" => email_set::import(ctx, args).await,
        "Email/copy" => Err(MethodError::new(
            "unknownMethod",
            "Email/copy is not supported (single account)",
        )),
        "Email/parse" => email_get::parse(ctx, args).await,
        "Thread/get" => misc::thread_get(ctx, args),
        "Thread/changes" => misc::changes(ctx, args, pmbj_store::changes::kind::THREAD, false),
        "SearchSnippet/get" => misc::search_snippets(ctx, args).await,
        "Identity/get" => misc::identity_get(ctx, args),
        "Identity/changes" => misc::changes(ctx, args, pmbj_store::changes::kind::IDENTITY, false),
        "Identity/set" => Err(MethodError::new(
            "forbidden",
            "identities follow your Proton addresses",
        )),
        "EmailSubmission/get" => submission::get(ctx, args),
        "EmailSubmission/changes" => {
            misc::changes(ctx, args, pmbj_store::changes::kind::SUBMISSION, false)
        }
        "EmailSubmission/query" => submission_query::query(ctx, args),
        "EmailSubmission/set" => submission::set(ctx, args).await,
        _ => Err(MethodError::new(
            "unknownMethod",
            format!("unknown method {name}"),
        )),
    }
}
