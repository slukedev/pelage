//! The hooks the NativeGPUI realizer uses to host Compose controls over a GPUI window. M1 exposes
//! the window's geometry; the control layer's batch and events arrive with M2.

use super::{platform::platform_state, window::WindowState};
use gpui::{AnyWindowHandle, WindowInsets};
use std::rc::{Rc, Weak};

/// A GPUI window's Android side. Main thread only. It holds the window weakly, so callbacks may
/// capture it freely; once the window closes every getter returns `None`.
#[derive(Clone)]
pub struct NativeWindow {
    window: Weak<WindowState>,
}

impl NativeWindow {
    /// The Android window behind `handle`, or `None` for a window this platform did not open.
    pub fn for_window(handle: AnyWindowHandle) -> Option<Self> {
        let window = platform_state()?
            .live_windows()
            .into_iter()
            .find(|window| window.handle == handle)?;
        Some(Self {
            window: Rc::downgrade(&window),
        })
    }

    fn open(&self) -> Option<Rc<WindowState>> {
        self.window.upgrade().filter(|window| !window.is_closed())
    }

    /// System bars, display cutout and keyboard, in GPUI pixels (dp).
    pub fn insets(&self) -> Option<WindowInsets> {
        Some(self.open()?.insets())
    }

    /// Physical pixels per dp.
    pub fn density(&self) -> Option<f32> {
        Some(self.open()?.scale())
    }

    /// The display's font scale, for sizing text the way `sp` does.
    pub fn font_scale(&self) -> Option<f32> {
        Some(self.open()?.host()?.config.get().font_scale)
    }

    /// Asks for a Choreographer frame, as GPUI's own invalidation does.
    pub fn request_frame(&self) {
        if let Some(window) = self.open() {
            window.request_frame();
        }
    }
}
