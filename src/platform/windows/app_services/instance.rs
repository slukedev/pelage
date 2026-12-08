//! One instance per user session, through a named pipe. The first launch creates the pipe,
//! which only its user can open, and listens on a thread of its own; a later launch finds it,
//! writes its command line's links and files, lets the first take the foreground, and exits.
//! What arrives is parsed as untrusted, from a client checked to be in the same session.

use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;

use ::windows::Win32::Foundation::{
    CloseHandle, ERROR_ACCESS_DENIED, ERROR_BROKEN_PIPE, ERROR_PIPE_BUSY, ERROR_PIPE_CONNECTED,
    GetLastError, HANDLE, HLOCAL, INVALID_HANDLE_VALUE, LocalFree,
};
use ::windows::Win32::Security::Authorization::{
    ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
};
use ::windows::Win32::Security::{
    GetTokenInformation, PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES, TOKEN_QUERY, TOKEN_USER,
    TokenUser,
};
use ::windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_FLAGS_AND_ATTRIBUTES, FILE_GENERIC_WRITE,
    FILE_SHARE_NONE, OPEN_EXISTING, PIPE_ACCESS_INBOUND, ReadFile, WriteFile,
};
use ::windows::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, GetNamedPipeClientSessionId,
    GetNamedPipeServerProcessId, GetNamedPipeServerSessionId, PIPE_READMODE_BYTE,
    PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_WAIT, WaitNamedPipeW,
};
use ::windows::Win32::System::RemoteDesktop::ProcessIdToSessionId;
use ::windows::Win32::System::Threading::{
    GetCurrentProcess, GetCurrentProcessId, OpenProcessToken,
};
use ::windows::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow;
use ::windows::core::{HSTRING, PWSTR};

use crate::core::system::{
    FORWARD_MAX_BYTES, SystemError, Target, activations_for, decode_forward, deliver_activation,
    encode_forward, targets_from_args,
};
use crate::platform::windows::activation_rules::{pipe_name, pipe_sddl};
use crate::system::Instance;

/// How long a second launch waits for a busy pipe, in milliseconds.
const BUSY_WAIT_MS: u32 = 2000;

pub(super) fn single_instance(app_id: &str) -> Result<Instance, SystemError> {
    let args: Vec<OsString> = std::env::args_os().skip(1).collect();
    let cwd = std::env::current_dir().ok();
    let targets = targets_from_args(&args, cwd.as_deref());
    let claimed = claim(app_id, &targets);
    if !matches!(claimed, Ok(Instance::Forwarded)) {
        deliver_own(targets);
    }
    claimed
}

fn deliver_own(targets: Vec<Target>) {
    if targets.is_empty() {
        return;
    }
    for activation in activations_for(targets) {
        deliver_activation(activation, false);
    }
}

fn claim(app_id: &str, targets: &[Target]) -> Result<Instance, SystemError> {
    let sid = user_sid()?;
    let session = session_id()?;
    let name = pipe_name(app_id, &sid, session)
        .ok_or_else(|| SystemError::Failed("the app id does not fit a pipe name".into()))?;
    let name = HSTRING::from(name);
    match create_pipe(&name, &sid) {
        Ok(pipe) => {
            let pipe = Pipe(pipe);
            std::thread::Builder::new()
                .name("pelage-instance".into())
                .spawn(move || serve(pipe, session))
                .map_err(|_| SystemError::Failed("could not start a thread".into()))?;
            Ok(Instance::Primary)
        }
        Err(error) if error == ERROR_ACCESS_DENIED || error == ERROR_PIPE_BUSY => {
            forward(&name, session, targets)?;
            Ok(Instance::Forwarded)
        }
        Err(error) => Err(SystemError::Failed(format!(
            "CreateNamedPipeW failed ({:#010X})",
            error.0
        ))),
    }
}

/// A pipe handle, closed on drop. Moved to the listening thread.
struct Pipe(HANDLE);

// SAFETY: a pipe handle is a kernel object any thread may use; only the listening thread does.
unsafe impl Send for Pipe {}

impl Drop for Pipe {
    fn drop(&mut self) {
        // SAFETY: the handle is open and owned here.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

/// The pipe's first instance, for this user only; `Err` with the last error when another
/// process created it first.
fn create_pipe(
    name: &HSTRING,
    sid: &str,
) -> Result<HANDLE, ::windows::Win32::Foundation::WIN32_ERROR> {
    let mut descriptor = PSECURITY_DESCRIPTOR::default();
    // SAFETY: a NUL-terminated SDDL string and an out pointer the call fills in.
    unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            &HSTRING::from(pipe_sddl(sid)),
            SDDL_REVISION_1,
            &mut descriptor,
            None,
        )
    }
    .map_err(|_| ::windows::Win32::Foundation::ERROR_INVALID_PARAMETER)?;
    let attributes = SECURITY_ATTRIBUTES {
        nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: descriptor.0,
        bInheritHandle: false.into(),
    };
    // SAFETY: a NUL-terminated name and security attributes that live through the call.
    let pipe = unsafe {
        CreateNamedPipeW(
            name,
            PIPE_ACCESS_INBOUND | FILE_FLAG_FIRST_PIPE_INSTANCE,
            PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
            1,
            0,
            FORWARD_MAX_BYTES as u32,
            0,
            Some(&attributes),
        )
    };
    // SAFETY: read right after the failing call, on the same thread.
    let error = unsafe { GetLastError() };
    // SAFETY: the descriptor was allocated by the conversion above and is freed once.
    unsafe { LocalFree(Some(HLOCAL(descriptor.0))) };
    if pipe == INVALID_HANDLE_VALUE {
        Err(error)
    } else {
        Ok(pipe)
    }
}

/// Takes one launch at a time for the life of the process.
fn serve(pipe: Pipe, session: u32) {
    loop {
        // SAFETY: a valid pipe handle, no overlapped I/O.
        let connected = unsafe { ConnectNamedPipe(pipe.0, None) };
        // SAFETY: read right after the call, on the same thread.
        if connected.is_err() && unsafe { GetLastError() } != ERROR_PIPE_CONNECTED {
            return;
        }
        let mut client_session = u32::MAX;
        // SAFETY: a connected pipe handle and a valid out pointer.
        let same_session = unsafe { GetNamedPipeClientSessionId(pipe.0, &mut client_session) }
            .is_ok()
            && client_session == session;
        if same_session {
            if let Some(targets) = read_message(&pipe).and_then(|bytes| decode_forward(&bytes)) {
                for activation in activations_for(targets) {
                    deliver_activation(activation, true);
                }
            }
        }
        // SAFETY: a valid pipe handle.
        let _ = unsafe { DisconnectNamedPipe(pipe.0) };
    }
}

/// Everything the client writes until it closes, or `None` past [`FORWARD_MAX_BYTES`].
fn read_message(pipe: &Pipe) -> Option<Vec<u8>> {
    let mut message = Vec::new();
    let mut buffer = [0u8; 4096];
    loop {
        let mut read = 0u32;
        // SAFETY: a connected pipe handle, a live buffer and an out pointer for the count.
        let result = unsafe { ReadFile(pipe.0, Some(&mut buffer), Some(&mut read), None) };
        let read = read as usize;
        message.extend_from_slice(&buffer[..read.min(buffer.len())]);
        if message.len() > FORWARD_MAX_BYTES {
            return None;
        }
        match result {
            Ok(()) if read == 0 => return Some(message),
            Ok(()) => {}
            // SAFETY: read right after the failing call, on the same thread.
            Err(_) if unsafe { GetLastError() } == ERROR_BROKEN_PIPE => return Some(message),
            Err(_) => return None,
        }
    }
}

/// Writes `targets` to the first instance, after checking it runs in this session, and lets it
/// take the foreground.
fn forward(name: &HSTRING, session: u32, targets: &[Target]) -> Result<(), SystemError> {
    let pipe = open_pipe(name)?;
    let mut server_session = u32::MAX;
    // SAFETY: an open pipe handle and a valid out pointer.
    let same = unsafe { GetNamedPipeServerSessionId(pipe.0, &mut server_session) }.is_ok()
        && server_session == session;
    if !same {
        return Err(SystemError::Failed(
            "the running instance is in another session".into(),
        ));
    }
    let mut server = 0u32;
    // SAFETY: an open pipe handle and a valid out pointer.
    if unsafe { GetNamedPipeServerProcessId(pipe.0, &mut server) }.is_ok() {
        // SAFETY: a process id; failing only means the first instance may not take focus.
        let _ = unsafe { AllowSetForegroundWindow(server) };
    }
    let message = encode_forward(targets);
    let mut written = 0u32;
    // SAFETY: an open pipe handle, a live buffer and an out pointer for the count.
    unsafe { WriteFile(pipe.0, Some(&message), Some(&mut written), None) }.map_err(|error| {
        SystemError::Failed(format!("WriteFile failed ({:#010X})", error.code().0))
    })
}

fn open_pipe(name: &HSTRING) -> Result<Pipe, SystemError> {
    for _ in 0..2 {
        // SAFETY: a NUL-terminated name; no security attributes or template.
        let opened = unsafe {
            CreateFileW(
                name,
                FILE_GENERIC_WRITE.0,
                FILE_SHARE_NONE,
                None,
                OPEN_EXISTING,
                FILE_FLAGS_AND_ATTRIBUTES(0),
                None,
            )
        };
        match opened {
            Ok(handle) => return Ok(Pipe(handle)),
            // SAFETY: a NUL-terminated name; the wait is bounded.
            Err(_) if unsafe { GetLastError() } == ERROR_PIPE_BUSY => unsafe {
                let _ = WaitNamedPipeW(name, BUSY_WAIT_MS);
            },
            Err(error) => {
                return Err(SystemError::Failed(format!(
                    "the running instance could not be reached ({:#010X})",
                    error.code().0
                )));
            }
        }
    }
    Err(SystemError::Failed("the running instance is busy".into()))
}

/// This process's user, as an SID string such as `S-1-5-21-…`.
fn user_sid() -> Result<String, SystemError> {
    let failed = |what: &str| SystemError::Failed(format!("{what} failed"));
    let mut token = HANDLE::default();
    // SAFETY: the current process's pseudo handle and an out pointer for the token.
    unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) }
        .map_err(|_| failed("OpenProcessToken"))?;
    let token = Pipe(token);
    let mut length = 0u32;
    // SAFETY: with no buffer the call only reports the length it needs.
    let _ = unsafe { GetTokenInformation(token.0, TokenUser, None, 0, &mut length) };
    let mut buffer = vec![0u64; (length as usize).div_ceil(8).max(1)];
    // SAFETY: `buffer` holds at least `length` bytes, aligned for TOKEN_USER.
    unsafe {
        GetTokenInformation(
            token.0,
            TokenUser,
            Some(buffer.as_mut_ptr().cast()),
            length,
            &mut length,
        )
    }
    .map_err(|_| failed("GetTokenInformation"))?;
    // SAFETY: the call filled the buffer with a TOKEN_USER and the SID it points into.
    let user = unsafe { &*buffer.as_ptr().cast::<TOKEN_USER>() };
    let mut text = PWSTR::null();
    // SAFETY: a valid SID from the token and an out pointer for the string.
    unsafe { ConvertSidToStringSidW(user.User.Sid, &mut text) }
        .map_err(|_| failed("ConvertSidToStringSidW"))?;
    // SAFETY: the call returned a NUL-terminated string, read before it is freed below.
    let sid = OsString::from_wide(unsafe { text.as_wide() })
        .to_string_lossy()
        .into_owned();
    // SAFETY: the string was allocated by ConvertSidToStringSidW and is freed once.
    unsafe { LocalFree(Some(HLOCAL(text.0.cast()))) };
    Ok(sid)
}

fn session_id() -> Result<u32, SystemError> {
    let mut session = 0u32;
    // SAFETY: this process's id and a valid out pointer.
    unsafe { ProcessIdToSessionId(GetCurrentProcessId(), &mut session) }
        .map_err(|_| SystemError::Failed("ProcessIdToSessionId failed".into()))?;
    Ok(session)
}
