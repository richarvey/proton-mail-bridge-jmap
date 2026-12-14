// SPDX-License-Identifier: AGPL-3.0-or-later
//! Email/set and Email/import (Phase 3).

use serde_json::Value;

use crate::envelope::Ctx;
use crate::error::{MResult, MethodError};
use crate::util::Args;

pub async fn set(_ctx: &mut Ctx, _args: Args) -> MResult<Value> {
    Err(MethodError::new("forbidden", "not implemented yet"))
}

pub async fn import(_ctx: &mut Ctx, _args: Args) -> MResult<Value> {
    Err(MethodError::new("forbidden", "not implemented yet"))
}
