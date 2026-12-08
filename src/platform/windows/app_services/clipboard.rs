//! What GPUI's clipboard leaves out on Windows: files as `CF_HDROP`, and text marked so clipboard
//! history, cloud sync and clipboard monitors leave it alone. Plain text, links and images go
//! through GPUI.

use std::os::windows::ffi::OsStrExt;

use ::windows::Win32::Foundation::{GlobalFree, HANDLE, HGLOBAL};
use ::windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardSequenceNumber, OpenClipboard,
    RegisterClipboardFormatW, SetClipboardData,
};
use ::windows::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock};
use ::windows::Win32::System::Ole::{CF_HDROP, CF_UNICODETEXT};
use ::windows::core::w;
use gpui::App;

use crate::core::system::{ClipboardContent, ClipboardWrite, SystemError};
use crate::platform::windows::integration_rules::{drop_files, unicode_text};

pub(super) fn write(write: ClipboardWrite, cx: &App) -> Result<(), SystemError> {
    let sensitive = write.options().is_sensitive();
    match write.into_content() {
        ClipboardContent::Files(paths) => {
            let wide: Vec<Vec<u16>> = paths
                .iter()
                .map(|path| path.as_os_str().encode_wide().collect())
                .collect();
            Open::clipboard()?.set(CF_HDROP.0.into(), &drop_files(&wide))
        }
        ClipboardContent::Text(text) | ClipboardContent::Url(text) if sensitive => {
            let open = Open::clipboard()?;
            let units = unicode_text(&text);
            // SAFETY: `units` is a live slice; its bytes are only read.
            let bytes =
                unsafe { std::slice::from_raw_parts(units.as_ptr().cast::<u8>(), units.len() * 2) };
            open.set(CF_UNICODETEXT.0.into(), bytes)?;
            // The formats Windows documents for keeping a copy out of clipboard history, cloud
            // clipboard and monitoring apps; their data is a DWORD 0, or anything.
            for format in [
                w!("ExcludeClipboardContentFromMonitorProcessing"),
                w!("CanIncludeInClipboardHistory"),
                w!("CanUploadToCloudClipboard"),
            ] {
                // SAFETY: `format` is a static NUL-terminated name.
                let id = unsafe { RegisterClipboardFormatW(format) };
                if id != 0 {
                    open.set(id, &0u32.to_le_bytes())?;
                }
            }
            Ok(())
        }
        content => crate::system::write_with_gpui(content, cx),
    }
}

/// `GetClipboardSequenceNumber`, which every change to the clipboard moves on.
pub(super) fn change_count() -> Result<u64, SystemError> {
    // SAFETY: the call takes nothing and only reads the window station's counter.
    match unsafe { GetClipboardSequenceNumber() } {
        0 => Err(SystemError::Denied),
        count => Ok(u64::from(count)),
    }
}

/// The clipboard, opened and emptied for writing; closed on drop.
struct Open;

impl Open {
    fn clipboard() -> Result<Self, SystemError> {
        // SAFETY: no owner window, as GPUI writes; the clipboard is closed on drop.
        unsafe { OpenClipboard(None) }
            .map_err(|_| SystemError::Failed("another app has the clipboard open".into()))?;
        let open = Self;
        // SAFETY: the clipboard is open on this thread.
        unsafe { EmptyClipboard() }
            .map_err(|error| super::os_error("EmptyClipboard", error.code().0))?;
        Ok(open)
    }

    /// Puts `bytes` on the clipboard as `format`; the clipboard owns the memory once it takes it.
    fn set(&self, format: u32, bytes: &[u8]) -> Result<(), SystemError> {
        // SAFETY: a movable block of the right size, freed below unless the clipboard takes it.
        let memory: HGLOBAL = unsafe { GlobalAlloc(GMEM_MOVEABLE, bytes.len().max(1)) }
            .map_err(|error| super::os_error("GlobalAlloc", error.code().0))?;
        // SAFETY: `memory` is a live movable block of at least `bytes.len()` bytes.
        let target = unsafe { GlobalLock(memory) };
        if target.is_null() {
            // SAFETY: the block is ours and freed once.
            let _ = unsafe { GlobalFree(Some(memory)) };
            return Err(SystemError::Failed("GlobalLock failed".into()));
        }
        // SAFETY: `target` points at the locked block, which holds `bytes.len()` bytes and does
        // not overlap `bytes`.
        unsafe {
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), target.cast::<u8>(), bytes.len());
            let _ = GlobalUnlock(memory);
        }
        // SAFETY: the clipboard is open and emptied by this thread; on success it owns `memory`.
        if let Err(error) = unsafe { SetClipboardData(format, Some(HANDLE(memory.0))) } {
            // SAFETY: the clipboard refused the block, so it is still ours, freed once.
            let _ = unsafe { GlobalFree(Some(memory)) };
            return Err(super::os_error("SetClipboardData", error.code().0));
        }
        Ok(())
    }
}

impl Drop for Open {
    fn drop(&mut self) {
        // SAFETY: this thread opened the clipboard.
        let _ = unsafe { CloseClipboard() };
    }
}
