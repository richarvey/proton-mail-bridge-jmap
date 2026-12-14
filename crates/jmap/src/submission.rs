// SPDX-License-Identifier: AGPL-3.0-or-later
//! EmailSubmission (Phase 4).

use serde_json::Value;

use crate::envelope::Ctx;
use crate::error::{MResult, MethodError};
use crate::util::Args;

pub fn get(_ctx: &mut Ctx, _args: Args) -> MResult<Value> {
    Err(MethodError::new("forbidden", "not implemented yet"))
}

pub fn query(_ctx: &mut Ctx, _args: Args) -> MResult<Value> {
    Err(MethodError::new("forbidden", "not implemented yet"))
}

pub async fn set(_ctx: &mut Ctx, _args: Args) -> MResult<Value> {
    Err(MethodError::new("forbidden", "not implemented yet"))
}
