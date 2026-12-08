//! Progress on the taskbar button (`ITaskbarList3::SetProgressState` and `SetProgressValue`).

use ::windows::Win32::UI::Shell::TBPFLAG;
use gpui::Window;

use super::{badge, os_error, window_hwnd};
use crate::core::system::{SystemError, TaskbarProgress};
use crate::platform::windows::integration_rules::{PROGRESS_STEPS, taskbar_progress};

/// Shows `progress` on the window's taskbar button. On the UI thread, where the window and
/// GPUI's OLE apartment live.
pub(super) fn set(progress: TaskbarProgress, window: &Window) -> Result<(), SystemError> {
    let hwnd = window_hwnd(window)?;
    let taskbar = badge::taskbar()?;
    let (state, steps) = taskbar_progress(progress);
    // SAFETY: `hwnd` is GPUI's live window and `taskbar` a live ITaskbarList3 on this thread.
    unsafe { taskbar.SetProgressState(hwnd, TBPFLAG(state)) }
        .map_err(|error| os_error("ITaskbarList3.SetProgressState", error.code().0))?;
    if let Some(steps) = steps {
        // SAFETY: as above; the value is at most the total.
        unsafe { taskbar.SetProgressValue(hwnd, steps, PROGRESS_STEPS) }
            .map_err(|error| os_error("ITaskbarList3.SetProgressValue", error.code().0))?;
    }
    Ok(())
}
