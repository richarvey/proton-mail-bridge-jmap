// SPDX-License-Identifier: AGPL-3.0-or-later
//! Send-side crypto (filled in during Phase 4).

use proton_crypto::crypto::PGPProviderSync;

use crate::crypto::Keyring;

/// Operations needed to build Proton send packages.
pub trait SendCrypto: Send + Sync {}

impl<P: PGPProviderSync> SendCrypto for Keyring<P> {}
