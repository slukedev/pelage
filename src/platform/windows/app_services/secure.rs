//! Secrets in Credential Manager: generic credentials, kept on this machine (not roaming). One
//! credential holds at most 2,560 bytes, so a larger secret is split across numbered chunk
//! credentials written under a new, random generation before the header credential is switched
//! to it. The header keeps the secret's SHA-256, so a reader gets the old secret, the new one or
//! an error, never a mix. Operations on one account run one at a time across the processes of
//! this session (a named mutex), and chunks the stored header does not point at are deleted
//! after each write and with the secret.

use std::sync::{Mutex, PoisonError};

use ::windows::Win32::Foundation::{
    CloseHandle, ERROR_NO_SUCH_LOGON_SESSION, ERROR_NOT_FOUND, HANDLE, WAIT_ABANDONED,
    WAIT_OBJECT_0,
};
use ::windows::Win32::Security::Credentials::{
    CRED_PERSIST_LOCAL_MACHINE, CRED_TYPE_GENERIC, CREDENTIALW, CredDeleteW, CredEnumerateW,
    CredFree, CredReadW, CredWriteW,
};
use ::windows::Win32::Security::Cryptography::{
    BCRYPT_SHA256_ALG_HANDLE, BCRYPT_USE_SYSTEM_PREFERRED_RNG, BCryptGenRandom, BCryptHash,
};
use ::windows::Win32::System::Threading::{CreateMutexW, ReleaseMutex, WaitForSingleObject};
use ::windows::core::{HSTRING, PWSTR};
use zeroize::{Zeroize, Zeroizing};

use super::os_error;
use crate::core::system::{Secret, SystemError};
use crate::platform::windows::app_services_rules::{
    DIGEST_LEN, Header, chunk_filter, chunk_target, credential_target, lock_name, matches_header,
    stale_chunk,
};

/// One secure-store operation at a time in this process; the named mutex in [`Exclusive`]
/// extends that to other processes.
static LOCK: Mutex<()> = Mutex::new(());

/// How long an operation waits for another process working on the same account.
const CROSS_PROCESS_WAIT_MS: u32 = 10_000;

fn sha256(bytes: &[u8]) -> Result<[u8; DIGEST_LEN], SystemError> {
    let mut digest = [0u8; DIGEST_LEN];
    // SAFETY: the SHA-256 pseudo-handle needs no setup; both slices live through the call.
    unsafe { BCryptHash(BCRYPT_SHA256_ALG_HANDLE, None, bytes, &mut digest) }
        .ok()
        .map_err(|error| os_error("BCryptHash", error.code().0))?;
    Ok(digest)
}

fn random_generation() -> Result<u64, SystemError> {
    let mut bytes = [0u8; 8];
    // SAFETY: `bytes` lives through the call, which fills it from the system RNG.
    unsafe { BCryptGenRandom(None, &mut bytes, BCRYPT_USE_SYSTEM_PREFERRED_RNG) }
        .ok()
        .map_err(|error| os_error("BCryptGenRandom", error.code().0))?;
    Ok(u64::from_le_bytes(bytes))
}

/// The session-wide mutex for one credential target, held until drop. When the mutex cannot be
/// created (another user made one of that name), only the in-process lock applies; the random
/// generations and the digest still keep a reader from seeing a mix.
struct Exclusive(Option<HANDLE>);

impl Exclusive {
    fn acquire(target: &str) -> Result<Self, SystemError> {
        let name = HSTRING::from(lock_name(&sha256(target.as_bytes())?));
        // SAFETY: `name` is NUL-terminated; a success answers a handle closed in `drop`.
        let Ok(handle) = (unsafe { CreateMutexW(None, false, &name) }) else {
            log::warn!("secure storage: no cross-process lock; saves from two processes may race");
            return Ok(Self(None));
        };
        // SAFETY: `handle` is the live mutex created above.
        let waited = unsafe { WaitForSingleObject(handle, CROSS_PROCESS_WAIT_MS) };
        if waited == WAIT_OBJECT_0 || waited == WAIT_ABANDONED {
            Ok(Self(Some(handle)))
        } else {
            // SAFETY: `handle` is open and closed once here; it was never owned.
            let _ = unsafe { CloseHandle(handle) };
            Err(SystemError::Unavailable(
                "Credential Manager; another process is using this secret".to_owned(),
            ))
        }
    }
}

impl Drop for Exclusive {
    fn drop(&mut self) {
        if let Some(handle) = self.0 {
            // SAFETY: this thread owns the mutex (acquired above, on the same thread, since the
            // guard never leaves the synchronous operation) and closes its handle once.
            unsafe {
                let _ = ReleaseMutex(handle);
                let _ = CloseHandle(handle);
            }
        }
    }
}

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

/// Deletes every chunk under `target` that the header stored now does not point at. A failure
/// here leaves only unreachable chunks, which the next write or delete tries again.
fn sweep(target: &str) {
    let Ok(stored) = header(target) else {
        return;
    };
    if let Ok(found) = names(&chunk_filter(target)) {
        for name in found {
            if stale_chunk(target, &name, stored.as_ref()) {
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
    let _exclusive = Exclusive::acquire(&target)?;
    let bytes = secret.expose();
    let generation = random_generation()?;
    let header = Header::plan(generation, bytes.len(), sha256(bytes)?);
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
    sweep(&target);
    Ok(())
}

pub(super) fn load(service: &str, account: &str) -> Result<Option<Secret>, SystemError> {
    let _guard = LOCK.lock().unwrap_or_else(PoisonError::into_inner);
    let target = credential_target(service, account);
    let _exclusive = Exclusive::acquire(&target)?;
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
    if !matches_header(&header, secret.len(), &sha256(&secret)?) {
        return Err(SystemError::Failed(
            "the stored secret is incomplete or damaged".to_owned(),
        ));
    }
    Ok(Some(Secret::from(std::mem::take(&mut *secret))))
}

pub(super) fn delete_secret(service: &str, account: &str) -> Result<bool, SystemError> {
    let _guard = LOCK.lock().unwrap_or_else(PoisonError::into_inner);
    let target = credential_target(service, account);
    let _exclusive = Exclusive::acquire(&target)?;
    let existed = delete(&target)?;
    sweep(&target);
    Ok(existed)
}
