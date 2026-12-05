//! Generic password items in the app's Keychain: this device only, readable after the first
//! unlock, never synced. Every call blocks on `securityd` and runs on the background executor.

use std::ptr::{self, NonNull};

use objc2_core_foundation::{CFBoolean, CFData, CFDictionary, CFRetained, CFString, CFType};
use objc2_security::{
    SecItemAdd, SecItemCopyMatching, SecItemDelete, SecItemUpdate, errSecDuplicateItem,
    errSecInteractionNotAllowed, errSecItemNotFound, errSecMissingEntitlement, errSecSuccess,
    errSecUserCanceled, kSecAttrAccessible, kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly,
    kSecAttrAccount, kSecAttrService, kSecAttrSynchronizable, kSecClass, kSecClassGenericPassword,
    kSecMatchLimit, kSecMatchLimitOne, kSecReturnData, kSecValueData,
};

use crate::core::system::{Secret, SystemError};
use crate::platform::ios::app_services_rules::{
    ERR_SEC_DUPLICATE_ITEM, ERR_SEC_INTERACTION_NOT_ALLOWED, ERR_SEC_ITEM_NOT_FOUND,
    ERR_SEC_MISSING_ENTITLEMENT, ERR_SEC_SUCCESS, ERR_SEC_USER_CANCELED, keychain_error,
    stored_secret_fits,
};

// The pure rules name these codes without the framework; they must agree with it.
const _: () = assert!(ERR_SEC_SUCCESS == errSecSuccess);
const _: () = assert!(ERR_SEC_USER_CANCELED == errSecUserCanceled);
const _: () = assert!(ERR_SEC_DUPLICATE_ITEM == errSecDuplicateItem);
const _: () = assert!(ERR_SEC_ITEM_NOT_FOUND == errSecItemNotFound);
const _: () = assert!(ERR_SEC_INTERACTION_NOT_ALLOWED == errSecInteractionNotAllowed);
const _: () = assert!(ERR_SEC_MISSING_ENTITLEMENT == errSecMissingEntitlement);

/// An item's service and account, as the Keychain takes them.
struct Item {
    service: CFRetained<CFString>,
    account: CFRetained<CFString>,
}

impl Item {
    fn new(service: &str, account: &str) -> Self {
        Self {
            service: CFString::from_str(service),
            account: CFString::from_str(account),
        }
    }

    /// The pairs that name this item: its class, service and account, and only items kept on
    /// this device.
    fn identity(&self) -> Vec<(&CFType, &CFType)> {
        // SAFETY: the Security framework's constant keys and values, valid for the process.
        unsafe {
            vec![
                (ty(kSecClass), ty(kSecClassGenericPassword)),
                (ty(kSecAttrService), ty(&self.service)),
                (ty(kSecAttrAccount), ty(&self.account)),
                (ty(kSecAttrSynchronizable), ty(CFBoolean::new(false))),
            ]
        }
    }
}

fn ty(value: &CFType) -> &CFType {
    value
}

fn dictionary(pairs: &[(&CFType, &CFType)]) -> CFRetained<CFDictionary<CFType, CFType>> {
    let keys: Vec<&CFType> = pairs.iter().map(|(key, _)| *key).collect();
    let values: Vec<&CFType> = pairs.iter().map(|(_, value)| *value).collect();
    CFDictionary::from_slices(&keys, &values)
}

fn untyped(dictionary: &CFDictionary<CFType, CFType>) -> &CFDictionary {
    dictionary.as_ref()
}

/// The data and the protection a saved item gets.
fn contents(data: &CFData) -> Vec<(&CFType, &CFType)> {
    // SAFETY: the Security framework's constant keys and values, valid for the process.
    unsafe {
        vec![
            (ty(kSecValueData), ty(data)),
            (
                ty(kSecAttrAccessible),
                ty(kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly),
            ),
        ]
    }
}

pub(super) fn save(service: &str, account: &str, secret: &Secret) -> Result<(), SystemError> {
    let item = Item::new(service, account);
    // `CFData` copies the bytes into memory this crate cannot wipe; the Keychain takes them so.
    let data = CFData::from_bytes(secret.expose());
    let mut added = item.identity();
    added.extend(contents(&data));
    // SAFETY: a dictionary of CF keys and values; no result is asked for, so none is written.
    let status = unsafe { SecItemAdd(untyped(&dictionary(&added)), ptr::null_mut()) };
    match status {
        ERR_SEC_SUCCESS => Ok(()),
        ERR_SEC_DUPLICATE_ITEM => {
            let query = dictionary(&item.identity());
            let update = dictionary(&contents(&data));
            // SAFETY: two dictionaries of CF keys and values.
            match unsafe { SecItemUpdate(untyped(&query), untyped(&update)) } {
                ERR_SEC_SUCCESS => Ok(()),
                status => Err(keychain_error(status)),
            }
        }
        status => Err(keychain_error(status)),
    }
}

pub(super) fn load(service: &str, account: &str) -> Result<Option<Secret>, SystemError> {
    let item = Item::new(service, account);
    let mut query = item.identity();
    // SAFETY: the Security framework's constant keys and values, valid for the process.
    unsafe {
        query.push((ty(kSecReturnData), ty(CFBoolean::new(true))));
        query.push((ty(kSecMatchLimit), ty(kSecMatchLimitOne)));
    }
    let mut result: *const CFType = ptr::null();
    // SAFETY: a dictionary of CF keys and values and a valid out-pointer; on success the
    // result is a +1 reference this function takes over.
    let status = unsafe { SecItemCopyMatching(untyped(&dictionary(&query)), &mut result) };
    // SAFETY: what `SecItemCopyMatching` wrote is null or a +1 reference, released with `found`.
    let found =
        NonNull::new(result.cast_mut()).map(|result| unsafe { CFRetained::from_raw(result) });
    match status {
        ERR_SEC_SUCCESS => {}
        ERR_SEC_ITEM_NOT_FOUND => return Ok(None),
        status => return Err(keychain_error(status)),
    }
    let data = found
        .and_then(|found| found.downcast::<CFData>().ok())
        .ok_or_else(|| {
            SystemError::Failed("the Keychain answered without the item's data".into())
        })?;
    if !stored_secret_fits(data.len()) {
        return Err(SystemError::Failed(
            "the Keychain item is larger than a secret may be".into(),
        ));
    }
    Ok(Some(Secret::from(data.to_vec())))
}

pub(super) fn delete(service: &str, account: &str) -> Result<bool, SystemError> {
    let item = Item::new(service, account);
    // SAFETY: a dictionary of CF keys and values.
    let status = unsafe { SecItemDelete(untyped(&dictionary(&item.identity()))) };
    match status {
        ERR_SEC_SUCCESS => Ok(true),
        ERR_SEC_ITEM_NOT_FOUND => Ok(false),
        status => Err(keychain_error(status)),
    }
}
