//! Secrets in Credential Manager: generic credentials, kept on this machine (not roaming). One
//! credential holds at most 2,560 bytes, so a larger secret is split across numbered chunk
//! credentials written under a new generation before the header credential is switched to it;
//! a reader sees the old secret or the new one, never a mix. Chunks of other generations are
//! deleted after each write and with the secret.

use std::sync::{Mutex, PoisonError};

use ::windows::Win32::Foundation::{ERROR_NO_SUCH_LOGON_SESSION, ERROR_NOT_FOUND};
use ::windows::Win32::Security::Credentials::{
    CRED_PERSIST_LOCAL_MACHINE, CRED_TYPE_GENERIC, CREDENTIALW, CredDeleteW, CredEnumerateW,
    CredFree, CredReadW, CredWriteW,
};
use ::windows::core::{HSTRING, PWSTR};
use zeroize::{Zeroize, Zeroizing};

use super::os_error;
use crate::core::system::{Secret, SystemError};
use crate::platform::windows::app_services_rules::{
    Header, chunk_filter, chunk_target, credential_target, stale_chunk,
};

/// One secure-store operation at a time in this process, so two saves of one account cannot
/// interleave their chunks.
static LOCK: Mutex<()> = Mutex::new(());

fn credential_error(error: &::windows::core::Error) -> SystemError {
    if error.code() == ERROR_NO_SUCH_LOGON_SESSION.to_hresult() {
        SystemError::Unavailable(
            "Credential Manager; this logon session has no credential store".to_owned(),
        )
    } else {
        os_error("Credential Manager", error.code().0)
    }
}

fn not_found(error: &::windows::core::Error) -> bool {
    error.code() == ERROR_NOT_FOUND.to_hresult()
}

/// A credential Windows allocated: its blob is zeroed and it is freed on drop.
struct Read(*mut CREDENTIALW);

impl Read {
    fn blob(&self) -> &[u8] {
        // SAFETY: `self.0` is the live credential CredReadW returned.
        let credential = unsafe { &*self.0 };
        if credential.CredentialBlob.is_null() || credential.CredentialBlobSize == 0 {
            return &[];
        }
        // SAFETY: the blob is `CredentialBlobSize` bytes owned by the credential.
        unsafe {
            std::slice::from_raw_parts(
                credential.CredentialBlob,
                credential.CredentialBlobSize as usize,
            )
        }
    }
}

impl Drop for Read {
    fn drop(&mut self) {
        // SAFETY: `self.0` is the credential CredReadW returned; its blob is ours to wipe
        // before the one CredFree.
        unsafe {
            let credential = &mut *self.0;
            if !credential.CredentialBlob.is_null() {
                std::slice::from_raw_parts_mut(
                    credential.CredentialBlob,
                    credential.CredentialBlobSize as usize,
                )
                .zeroize();
            }
            CredFree(self.0.cast_const().cast());
        }
    }
}

fn read(target: &str) -> Result<Option<Zeroizing<Vec<u8>>>, SystemError> {
    let name = HSTRING::from(target);
    let mut credential: *mut CREDENTIALW = std::ptr::null_mut();
    // SAFETY: `name` is NUL-terminated; a success stores a credential freed by `Read`.
    match unsafe { CredReadW(&name, CRED_TYPE_GENERIC, None, &mut credential) } {
        Ok(()) if credential.is_null() => Ok(None),
        Ok(()) => Ok(Some(Zeroizing::new(Read(credential).blob().to_vec()))),
        Err(error) if not_found(&error) => Ok(None),
        Err(error) => Err(credential_error(&error)),
    }
}

fn write(target: &str, blob: &[u8]) -> Result<(), SystemError> {
    let mut name: Vec<u16> = target.encode_utf16().chain(std::iter::once(0)).collect();
    let size = u32::try_from(blob.len())
        .map_err(|_| SystemError::Failed("a credential blob is too large".to_owned()))?;
    let credential = CREDENTIALW {
        Type: CRED_TYPE_GENERIC,
        TargetName: PWSTR(name.as_mut_ptr()),
        CredentialBlobSize: size,
        CredentialBlob: blob.as_ptr().cast_mut(),
        Persist: CRED_PERSIST_LOCAL_MACHINE,
        ..Default::default()
    };
    // SAFETY: every pointer in `credential` lives through the call, which only reads them.
    unsafe { CredWriteW(&credential, 0) }.map_err(|error| credential_error(&error))
}

fn delete(target: &str) -> Result<bool, SystemError> {
    let name = HSTRING::from(target);
    // SAFETY: `name` is NUL-terminated.
    match unsafe { CredDeleteW(&name, CRED_TYPE_GENERIC, None) } {
        Ok(()) => Ok(true),
        Err(error) if not_found(&error) => Ok(false),
        Err(error) => Err(credential_error(&error)),
    }
}

/// The target names that match `filter`, blobs wiped before they are freed.
fn names(filter: &str) -> Result<Vec<String>, SystemError> {
    let filter = HSTRING::from(filter);
    let mut count = 0u32;
    let mut list: *mut *mut CREDENTIALW = std::ptr::null_mut();
    // SAFETY: `filter` is NUL-terminated; a success stores an array of `count` credentials,
    // freed below with one CredFree.
    match unsafe { CredEnumerateW(&filter, None, &mut count, &mut list) } {
        Ok(()) => {}
        Err(error) if not_found(&error) => return Ok(Vec::new()),
        Err(error) => return Err(credential_error(&error)),
    }
    if list.is_null() {
        return Ok(Vec::new());
    }
    let mut found = Vec::new();
    // SAFETY: `list` holds `count` live credential pointers until the CredFree below; each blob
    // is wiped before it is freed.
    unsafe {
        for &credential in std::slice::from_raw_parts(list, count as usize) {
            let Some(credential) = credential.as_mut() else {
                continue;
            };
            if !credential.CredentialBlob.is_null() {
                std::slice::from_raw_parts_mut(
                    credential.CredentialBlob,
                    credential.CredentialBlobSize as usize,
                )
                .zeroize();
            }
            if !credential.TargetName.is_null() {
                if let Ok(name) = credential.TargetName.to_string() {
                    found.push(name);
                }
            }
        }
        CredFree(list.cast_const().cast());
    }
    Ok(found)
}

/// Deletes every chunk under `target` that `header` does not point at. A failure here leaves
/// only unreachable chunks, which the next write or delete tries again.
fn sweep(target: &str, header: Option<&Header>) {
    if let Ok(found) = names(&chunk_filter(target)) {
        for name in found {
            if stale_chunk(target, &name, header) {
                let _ = delete(&name);
            }
        }
    }
}

fn header(target: &str) -> Result<Option<Header>, SystemError> {
    Ok(read(target)?.and_then(|blob| Header::decode(&blob).map(|(header, _)| header)))
}

pub(super) fn save(service: &str, account: &str, secret: &Secret) -> Result<(), SystemError> {
    let _guard = LOCK.lock().unwrap_or_else(PoisonError::into_inner);
    let target = credential_target(service, account);
    let generation = header(&target)?.map_or(1, |old| old.generation.wrapping_add(1));
    let bytes = secret.expose();
    let header = Header::plan(generation, bytes.len());
    let ranges = header.chunk_ranges();
    for (index, range) in ranges.iter().enumerate() {
        let name = chunk_target(&target, generation, index as u32);
        if let Err(error) = write(&name, &bytes[range.clone()]) {
            for written in 0..index {
                let _ = delete(&chunk_target(&target, generation, written as u32));
            }
            return Err(error);
        }
    }
    let inline: &[u8] = if ranges.is_empty() { bytes } else { &[] };
    let blob = Zeroizing::new(header.encode(inline));
    if let Err(error) = write(&target, &blob) {
        for index in 0..ranges.len() {
            let _ = delete(&chunk_target(&target, generation, index as u32));
        }
        return Err(error);
    }
    sweep(&target, Some(&header));
    Ok(())
}

pub(super) fn load(service: &str, account: &str) -> Result<Option<Secret>, SystemError> {
    let _guard = LOCK.lock().unwrap_or_else(PoisonError::into_inner);
    let target = credential_target(service, account);
    let Some(blob) = read(&target)? else {
        return Ok(None);
    };
    let (header, inline) = Header::decode(&blob).ok_or_else(|| {
        SystemError::Failed("the stored secret is not in the expected format".to_owned())
    })?;
    let mut secret = Zeroizing::new(Vec::with_capacity(header.len as usize));
    if header.chunks == 0 {
        secret.extend_from_slice(inline);
    } else {
        for index in 0..header.chunks {
            let chunk = read(&chunk_target(&target, header.generation, index))?
                .ok_or_else(|| SystemError::Failed("the stored secret is incomplete".to_owned()))?;
            secret.extend_from_slice(&chunk);
        }
    }
    if secret.len() != header.len as usize {
        return Err(SystemError::Failed(
            "the stored secret is incomplete".to_owned(),
        ));
    }
    Ok(Some(Secret::from(std::mem::take(&mut *secret))))
}

pub(super) fn delete_secret(service: &str, account: &str) -> Result<bool, SystemError> {
    let _guard = LOCK.lock().unwrap_or_else(PoisonError::into_inner);
    let target = credential_target(service, account);
    let existed = delete(&target)?;
    sweep(&target, None);
    Ok(existed)
}
