//! Generic password items, named by service and account, in one keychain. Every call blocks on
//! `securityd`; callers run them on the background executor.
//!
//! In the data protection keychain an item stays on this device, is readable after the first
//! unlock and never syncs. The macOS login keychain takes no accessibility class: its items are
//! readable while that keychain is unlocked, which is normally while the user is logged in.

use std::ptr::{self, NonNull};

use objc2_core_foundation::{CFBoolean, CFData, CFDictionary, CFRetained, CFString, CFType};
use objc2_security::{
    SecItemAdd, SecItemCopyMatching, SecItemDelete, SecItemUpdate, errSecAuthFailed,
    errSecDuplicateItem, errSecInteractionNotAllowed, errSecItemNotFound, errSecMissingEntitlement,
    errSecNotAvailable, errSecSuccess, errSecUserCanceled, kSecAttrAccessible,
    kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly, kSecAttrAccount, kSecAttrService,
    kSecAttrSynchronizable, kSecClass, kSecClassGenericPassword, kSecMatchLimit, kSecMatchLimitOne,
    kSecReturnData, kSecUseDataProtectionKeychain, kSecValueData,
};

use super::rules::{
    ERR_SEC_AUTH_FAILED, ERR_SEC_DUPLICATE_ITEM, ERR_SEC_INTERACTION_NOT_ALLOWED,
    ERR_SEC_ITEM_NOT_FOUND, ERR_SEC_MISSING_ENTITLEMENT, ERR_SEC_NOT_AVAILABLE, ERR_SEC_SUCCESS,
    ERR_SEC_USER_CANCELED, Keychain, KeychainStatus, keychain_status, missing_entitlement,
    stored_secret_fits,
};
use crate::core::system::{Secret, SystemError};

// The pure rules name these codes without the framework; they must agree with it.
const _: () = assert!(ERR_SEC_SUCCESS == errSecSuccess);
const _: () = assert!(ERR_SEC_USER_CANCELED == errSecUserCanceled);
const _: () = assert!(ERR_SEC_NOT_AVAILABLE == errSecNotAvailable);
const _: () = assert!(ERR_SEC_AUTH_FAILED == errSecAuthFailed);
const _: () = assert!(ERR_SEC_DUPLICATE_ITEM == errSecDuplicateItem);
const _: () = assert!(ERR_SEC_ITEM_NOT_FOUND == errSecItemNotFound);
const _: () = assert!(ERR_SEC_INTERACTION_NOT_ALLOWED == errSecInteractionNotAllowed);
const _: () = assert!(ERR_SEC_MISSING_ENTITLEMENT == errSecMissingEntitlement);

/// What one keychain answered: a result, or that this process may not use it.
pub(crate) enum Attempt<T> {
    Done(T),
    MissingEntitlement,
}

impl<T> Attempt<T> {
    /// The result, with a missing entitlement as [`SystemError::Unavailable`].
    pub(crate) fn entitled(self) -> Result<T, SystemError> {
        match self {
            Self::Done(value) => Ok(value),
            Self::MissingEntitlement => Err(missing_entitlement()),
        }
    }

    fn map<U>(self, f: impl FnOnce(T) -> U) -> Attempt<U> {
        match self {
            Self::Done(value) => Attempt::Done(f(value)),
            Self::MissingEntitlement => Attempt::MissingEntitlement,
        }
    }
}

type Pairs<'a> = Vec<(&'a CFString, &'a CFType)>;
type Dictionary = CFRetained<CFDictionary<CFString, CFType>>;

fn cf<T: AsRef<CFType> + ?Sized>(value: &T) -> &CFType {
    value.as_ref()
}

fn dictionary(pairs: &[(&CFString, &CFType)]) -> Dictionary {
    let (keys, values): (Vec<&CFString>, Vec<&CFType>) = pairs.iter().copied().unzip();
    CFDictionary::from_slices(&keys, &values)
}

/// An item's keychain, service and account, as the Security framework takes them.
struct Item {
    keychain: Keychain,
    service: CFRetained<CFString>,
    account: CFRetained<CFString>,
}

impl Item {
    fn new(keychain: Keychain, service: &str, account: &str) -> Self {
        Self {
            keychain,
            service: CFString::from_str(service),
            account: CFString::from_str(account),
        }
    }

    /// The pairs that name this item: its class, service and account; in the data protection
    /// keychain, only items kept on this device.
    fn query<'a>(&'a self, extra: &[(&'a CFString, &'a CFType)]) -> Dictionary {
        // SAFETY: the Security framework's constant keys and values, valid for the process.
        let mut pairs: Pairs<'a> = unsafe {
            vec![
                (kSecClass, cf(kSecClassGenericPassword)),
                (kSecAttrService, cf(&*self.service)),
                (kSecAttrAccount, cf(&*self.account)),
            ]
        };
        if self.keychain == Keychain::DataProtection {
            // SAFETY: as above.
            unsafe {
                pairs.push((kSecUseDataProtectionKeychain, cf(CFBoolean::new(true))));
                pairs.push((kSecAttrSynchronizable, cf(CFBoolean::new(false))));
            }
        }
        pairs.extend_from_slice(extra);
        dictionary(&pairs)
    }

    /// The data, and in the data protection keychain the protection, a saved item gets.
    fn contents<'a>(&self, data: &'a CFData) -> Pairs<'a> {
        // SAFETY: the Security framework's constant keys and values, valid for the process.
        let mut pairs: Pairs<'a> = unsafe { vec![(kSecValueData, cf(data))] };
        if self.keychain == Keychain::DataProtection {
            // SAFETY: as above.
            unsafe {
                pairs.push((
                    kSecAttrAccessible,
                    cf(kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly),
                ));
            }
        }
        pairs
    }

    fn add(&self, data: &CFData) -> KeychainStatus {
        let add = self.query(&self.contents(data));
        // SAFETY: the dictionary holds CFString keys and CF values; no result is asked for, so
        // none is written.
        keychain_status(unsafe { SecItemAdd(add.as_opaque(), ptr::null_mut()) })
    }

    fn update(&self, data: &CFData) -> KeychainStatus {
        let search = self.query(&[]);
        let changes = dictionary(&self.contents(data));
        // SAFETY: both dictionaries hold CFString keys and CF values.
        keychain_status(unsafe { SecItemUpdate(search.as_opaque(), changes.as_opaque()) })
    }

    fn delete(&self) -> KeychainStatus {
        let query = self.query(&[]);
        // SAFETY: the dictionary holds CFString keys and CF values.
        keychain_status(unsafe { SecItemDelete(query.as_opaque()) })
    }
}

/// Found or not, or that this keychain refused the process.
fn found(status: KeychainStatus) -> Result<Attempt<bool>, SystemError> {
    match status {
        KeychainStatus::Done => Ok(Attempt::Done(true)),
        KeychainStatus::NotFound => Ok(Attempt::Done(false)),
        KeychainStatus::MissingEntitlement => Ok(Attempt::MissingEntitlement),
        KeychainStatus::Duplicate => Err(SystemError::Failed(format!(
            "the Keychain failed (OSStatus {ERR_SEC_DUPLICATE_ITEM})"
        ))),
        KeychainStatus::Error(error) => Err(error),
    }
}

fn changed_during_save() -> SystemError {
    SystemError::Failed("the Keychain item changed during the save".into())
}

/// Saves `secret`, replacing what the item held.
///
/// In the data protection keychain an existing item is updated in place: only this app (or
/// its access group) can see it. In the macOS login keychain an existing item is deleted and
/// added again instead, so it gets a fresh access list that trusts only this app. Updating it
/// would keep the access list of whoever made it, which may be another app that planted an
/// item under the same service and account to read what this one writes.
pub(crate) fn save(
    keychain: Keychain,
    service: &str,
    account: &str,
    secret: &Secret,
) -> Result<Attempt<()>, SystemError> {
    let item = Item::new(keychain, service, account);
    // `CFData` copies the bytes into memory this crate cannot wipe; the Keychain takes them so.
    let data = CFData::from_bytes(secret.expose());
    match item.add(&data) {
        KeychainStatus::Duplicate => {}
        status => return found(status).map(|attempt| attempt.map(|_| ())),
    }
    let replaced = match keychain {
        Keychain::DataProtection => item.update(&data),
        #[cfg(target_os = "macos")]
        Keychain::Login => match found(item.delete())? {
            Attempt::MissingEntitlement => return Ok(Attempt::MissingEntitlement),
            Attempt::Done(_) => match item.add(&data) {
                KeychainStatus::Duplicate => return Err(changed_during_save()),
                status => status,
            },
        },
    };
    match found(replaced)? {
        Attempt::Done(false) => Err(changed_during_save()),
        attempt => Ok(attempt.map(|_| ())),
    }
}

/// The item's secret, `None` when there is no such item.
pub(crate) fn load(
    keychain: Keychain,
    service: &str,
    account: &str,
) -> Result<Attempt<Option<Secret>>, SystemError> {
    let item = Item::new(keychain, service, account);
    // SAFETY: the Security framework's constant keys and values, valid for the process.
    let extra = unsafe {
        [
            (kSecReturnData, cf(CFBoolean::new(true))),
            (kSecMatchLimit, cf(kSecMatchLimitOne)),
        ]
    };
    let query = item.query(&extra);
    let mut result: *const CFType = ptr::null();
    // SAFETY: the dictionary holds CFString keys and CF values; `result` is a valid out pointer.
    let status = unsafe { SecItemCopyMatching(query.as_opaque(), &mut result) };
    // SAFETY: a non-null `result` is a +1 reference the caller owns (the Copy rule).
    let result =
        NonNull::new(result.cast_mut()).map(|result| unsafe { CFRetained::from_raw(result) });
    match found(keychain_status(status))? {
        Attempt::MissingEntitlement => Ok(Attempt::MissingEntitlement),
        Attempt::Done(false) => Ok(Attempt::Done(None)),
        Attempt::Done(true) => {
            let data = result
                .and_then(|result| result.downcast::<CFData>().ok())
                .ok_or_else(|| {
                    SystemError::Failed("the Keychain answered without the item's data".into())
                })?;
            if !stored_secret_fits(data.len()) {
                return Err(SystemError::Failed(
                    "the Keychain item is larger than a secret may be".into(),
                ));
            }
            Ok(Attempt::Done(Some(Secret::from(data.to_vec()))))
        }
    }
}

/// Deletes the item; `false` when there was none.
pub(crate) fn delete(
    keychain: Keychain,
    service: &str,
    account: &str,
) -> Result<Attempt<bool>, SystemError> {
    found(Item::new(keychain, service, account).delete())
}
