//! Secrets in the Keychain: generic passwords named by service and account. Every call runs on
//! the background executor: `securityd` can be slow, and the login keychain can show a prompt.
//!
//! Items go to the data protection keychain, as on iOS: kept on this device, readable once the
//! user has unlocked it after a restart. It needs a signed app with an application identifier
//! or keychain access group entitlement; a build without one (unsigned or ad hoc signed, as with
//! `cargo run`) gets `errSecMissingEntitlement`, and from then on the process uses the
//! file-based login keychain instead. That one is also encrypted and never leaves the Mac, but
//! takes no accessibility class, and apps of the same user are kept apart only by each item's
//! access list. Items saved by one keychain are not seen by the other.

use std::sync::atomic::{AtomicBool, Ordering};

use gpui::{App, Task};

use crate::core::system::{Secret, SystemError};
use crate::platform::apple::app_services::keychain::{self, Attempt};
use crate::platform::apple::app_services::rules::Keychain;

/// Set once the data protection keychain refused this process for want of the entitlement.
static LOGIN_KEYCHAIN_ONLY: AtomicBool = AtomicBool::new(false);

/// Runs `op` on the data protection keychain, else on the login keychain.
fn in_keychain<T>(
    op: impl Fn(Keychain) -> Result<Attempt<T>, SystemError>,
) -> Result<T, SystemError> {
    if !LOGIN_KEYCHAIN_ONLY.load(Ordering::Relaxed) {
        match op(Keychain::DataProtection)? {
            Attempt::Done(value) => return Ok(value),
            Attempt::MissingEntitlement => LOGIN_KEYCHAIN_ONLY.store(true, Ordering::Relaxed),
        }
    }
    op(Keychain::Login)?.entitled()
}

pub(crate) fn secure_save(
    service: String,
    account: String,
    secret: Secret,
    cx: &App,
) -> Task<Result<(), SystemError>> {
    cx.background_executor()
        .spawn(async move { secure_save_blocking(&service, &account, &secret) })
}

pub(crate) fn secure_load(
    service: String,
    account: String,
    cx: &App,
) -> Task<Result<Option<Secret>, SystemError>> {
    cx.background_executor()
        .spawn(async move { secure_load_blocking(&service, &account) })
}

pub(crate) fn secure_delete(
    service: String,
    account: String,
    cx: &App,
) -> Task<Result<bool, SystemError>> {
    cx.background_executor()
        .spawn(async move { secure_delete_blocking(&service, &account) })
}

pub(crate) fn secure_save_blocking(
    service: &str,
    account: &str,
    secret: &Secret,
) -> Result<(), SystemError> {
    in_keychain(|chain| keychain::save(chain, service, account, secret))
}

pub(crate) fn secure_load_blocking(
    service: &str,
    account: &str,
) -> Result<Option<Secret>, SystemError> {
    in_keychain(|chain| keychain::load(chain, service, account))
}

pub(crate) fn secure_delete_blocking(service: &str, account: &str) -> Result<bool, SystemError> {
    in_keychain(|chain| keychain::delete(chain, service, account))
}
