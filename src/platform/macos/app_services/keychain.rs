//! Secrets in the Keychain: generic passwords named by service and account, kept on this
//! device and readable once the user has unlocked it after a restart. Every call runs on the
//! background executor: `securityd` can be slow, and the login keychain can show a prompt.
//!
//! Items go to the data protection keychain, as on iOS. It needs a signed app with an
//! application identifier or keychain access group entitlement; a build without one (unsigned
//! or ad hoc signed, as with `cargo run`) gets `errSecMissingEntitlement`, and from then on the
//! process uses the file-based login keychain instead, which is also encrypted and never
//! leaves the Mac. Items saved by one are not seen by the other.

use std::ptr::{self, NonNull};
use std::sync::atomic::{AtomicBool, Ordering};

use gpui::{App, Task};
use objc2_core_foundation::{CFBoolean, CFData, CFDictionary, CFRetained, CFString, CFType};
use objc2_security::{
    SecItemAdd, SecItemCopyMatching, SecItemDelete, SecItemUpdate, kSecAttrAccessible,
    kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly, kSecAttrAccount, kSecAttrService,
    kSecAttrSynchronizable, kSecClass, kSecClassGenericPassword, kSecMatchLimit, kSecMatchLimitOne,
    kSecReturnData, kSecUseDataProtectionKeychain, kSecValueData,
};

use super::rules::{Keychain, KeychainStatus, keychain_status};
use crate::core::system::{Secret, SystemError};

/// Set once the data protection keychain refused this process for want of the entitlement.
static LOGIN_KEYCHAIN_ONLY: AtomicBool = AtomicBool::new(false);

/// What one keychain answered: a result, or that this process may not use it.
enum Attempt<T> {
    Done(T),
    MissingEntitlement,
}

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
    match op(Keychain::Login)? {
        Attempt::Done(value) => Ok(value),
        Attempt::MissingEntitlement => Err(SystemError::Unavailable(
            "a keychain this app is entitled to".into(),
        )),
    }
}

fn cf<T: AsRef<CFType> + ?Sized>(value: &T) -> &CFType {
    value.as_ref()
}

type Pairs<'a> = Vec<(&'a CFString, &'a CFType)>;

fn dictionary(pairs: &[(&CFString, &CFType)]) -> CFRetained<CFDictionary<CFString, CFType>> {
    let (keys, values): (Vec<&CFString>, Vec<&CFType>) = pairs.iter().copied().unzip();
    CFDictionary::from_slices(&keys, &values)
}

/// The item's class, service and account, in `keychain`, plus `extra`.
fn item_query(
    keychain: Keychain,
    service: &CFString,
    account: &CFString,
    extra: &[(&CFString, &CFType)],
) -> CFRetained<CFDictionary<CFString, CFType>> {
    // SAFETY: the `kSec` keys and values are immutable CFStrings Security.framework exports.
    let mut pairs: Pairs<'_> = unsafe {
        vec![
            (kSecClass, cf(kSecClassGenericPassword)),
            (kSecAttrService, cf(service)),
            (kSecAttrAccount, cf(account)),
        ]
    };
    if keychain == Keychain::DataProtection {
        // SAFETY: as above.
        pairs.push((
            unsafe { kSecUseDataProtectionKeychain },
            cf(CFBoolean::new(true)),
        ));
    }
    pairs.extend_from_slice(extra);
    dictionary(&pairs)
}

/// Found or not; `None` when this keychain refused the process.
fn found(status: i32) -> Result<Option<bool>, SystemError> {
    match keychain_status(status) {
        KeychainStatus::Done => Ok(Some(true)),
        KeychainStatus::NotFound => Ok(Some(false)),
        KeychainStatus::MissingEntitlement => Ok(None),
        KeychainStatus::Duplicate => Err(SystemError::Failed("Keychain error -25299".into())),
        KeychainStatus::Error(error) => Err(error),
    }
}

fn save(
    keychain: Keychain,
    service: &CFString,
    account: &CFString,
    secret: &Secret,
) -> Result<Attempt<()>, SystemError> {
    // A copy CF frees without wiping, for the length of the call; `secret` itself is zeroed.
    let data = CFData::from_bytes(secret.expose());
    let protected = keychain == Keychain::DataProtection;
    // SAFETY: the `kSec` keys and values are immutable CFStrings Security.framework exports.
    let (value_key, accessible_key, accessible, synchronizable) = unsafe {
        (
            kSecValueData,
            kSecAttrAccessible,
            kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly,
            kSecAttrSynchronizable,
        )
    };
    let mut changes: Pairs<'_> = vec![(value_key, cf(&*data))];
    if protected {
        changes.push((accessible_key, cf(accessible)));
    }
    let search = item_query(keychain, service, account, &[]);
    let changes = dictionary(&changes);
    let update = || {
        // SAFETY: both dictionaries hold CFString keys and CF values, as SecItemUpdate expects.
        found(unsafe { SecItemUpdate(search.as_opaque(), changes.as_opaque()) })
    };

    match update()? {
        None => return Ok(Attempt::MissingEntitlement),
        Some(true) => return Ok(Attempt::Done(())),
        Some(false) => {}
    }

    let mut attributes: Pairs<'_> = vec![(value_key, cf(&*data))];
    if protected {
        attributes.push((accessible_key, cf(accessible)));
        attributes.push((synchronizable, cf(CFBoolean::new(false))));
    }
    let add = item_query(keychain, service, account, &attributes);
    // SAFETY: the dictionary holds CFString keys and CF values; no result is asked for.
    let status = unsafe { SecItemAdd(add.as_opaque(), ptr::null_mut()) };
    match keychain_status(status) {
        // Another writer added it since the update: update that one.
        KeychainStatus::Duplicate => match update()? {
            None => Ok(Attempt::MissingEntitlement),
            Some(true) => Ok(Attempt::Done(())),
            Some(false) => Err(SystemError::Failed(
                "the Keychain item changed during the save".into(),
            )),
        },
        _ => match found(status)? {
            None => Ok(Attempt::MissingEntitlement),
            Some(_) => Ok(Attempt::Done(())),
        },
    }
}

fn load(
    keychain: Keychain,
    service: &CFString,
    account: &CFString,
) -> Result<Attempt<Option<Secret>>, SystemError> {
    // SAFETY: the `kSec` keys and values are immutable CFStrings Security.framework exports.
    let extra = unsafe {
        [
            (kSecReturnData, cf(CFBoolean::new(true))),
            (kSecMatchLimit, cf(kSecMatchLimitOne)),
        ]
    };
    let query = item_query(keychain, service, account, &extra);
    let mut result: *const CFType = ptr::null();
    // SAFETY: the dictionary holds CFString keys and CF values; `result` is a valid out pointer.
    let status = unsafe { SecItemCopyMatching(query.as_opaque(), &mut result) };
    // SAFETY: a non-null `result` is a +1 reference the caller owns (the Copy rule).
    let result =
        NonNull::new(result.cast_mut()).map(|result| unsafe { CFRetained::from_raw(result) });
    match found(status)? {
        None => Ok(Attempt::MissingEntitlement),
        Some(false) => Ok(Attempt::Done(None)),
        Some(true) => {
            let data = result
                .and_then(|result| result.downcast::<CFData>().ok())
                .ok_or_else(|| SystemError::Failed("the Keychain returned no data".into()))?;
            Ok(Attempt::Done(Some(Secret::from(data.to_vec()))))
        }
    }
}

fn delete(
    keychain: Keychain,
    service: &CFString,
    account: &CFString,
) -> Result<Attempt<bool>, SystemError> {
    let query = item_query(keychain, service, account, &[]);
    // SAFETY: the dictionary holds CFString keys and CF values.
    match found(unsafe { SecItemDelete(query.as_opaque()) })? {
        None => Ok(Attempt::MissingEntitlement),
        Some(deleted) => Ok(Attempt::Done(deleted)),
    }
}

pub(crate) fn secure_save(
    service: String,
    account: String,
    secret: Secret,
    cx: &App,
) -> Task<Result<(), SystemError>> {
    cx.background_executor().spawn(async move {
        let (service, account) = (CFString::from_str(&service), CFString::from_str(&account));
        in_keychain(|keychain| save(keychain, &service, &account, &secret))
    })
}

pub(crate) fn secure_load(
    service: String,
    account: String,
    cx: &App,
) -> Task<Result<Option<Secret>, SystemError>> {
    cx.background_executor().spawn(async move {
        let (service, account) = (CFString::from_str(&service), CFString::from_str(&account));
        in_keychain(|keychain| load(keychain, &service, &account))
    })
}

pub(crate) fn secure_delete(
    service: String,
    account: String,
    cx: &App,
) -> Task<Result<bool, SystemError>> {
    cx.background_executor().spawn(async move {
        let (service, account) = (CFString::from_str(&service), CFString::from_str(&account));
        in_keychain(|keychain| delete(keychain, &service, &account))
    })
}
