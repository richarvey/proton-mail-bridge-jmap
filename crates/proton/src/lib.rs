// SPDX-License-Identifier: AGPL-3.0-or-later
//! Proton REST client and crypto for proton-mail-bridge-jmap.
//!
//! The HTTP layer and types are ported from go-proton-api (MIT, © 2020 James
//! Houlahan). Cryptography uses Proton's proton-crypto-rs crates (MIT) with the
//! pure-Rust OpenPGP backend only.

pub mod api;
pub mod api_send;
pub mod auth;
pub mod crypto;
pub mod crypto_send;
pub mod error;
pub mod http;
pub mod types;

pub use error::{Error, HvDetails, Result};
pub use http::{ProtonConfig, ProtonHttp, Session};
