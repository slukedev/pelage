//! The hooks the NativeGPUI realizer uses to host Compose controls over a GPUI window: the
//! window's geometry, the [`ControlLayer`] that hands each frame's batch to Kotlin and takes its
//! events back, and control measurement.

use super::{platform::platform_state, window::WindowState};
use gpui::{AnyWindowHandle, WindowInsets};
use std::rc::{Rc, Weak};

/// The realizer's side of a window's hosted controls. Main thread only.
pub trait ControlLayer {
    /// Called after each Choreographer frame GPUI drew in: hands `out` the batch to apply, with the
    /// capacity of the storage it lives in, or calls nothing when the frame changed no control.
    /// The bytes must stay where they are, unwritten, until the next call.
    fn take_batch(&self, out: &mut dyn FnMut(&[u8], usize));

    /// An event buffer Kotlin wrote. Never called while GPUI is drawing; the realizer must not
    /// call into GPUI from here either, only schedule work for it.
    fn deliver(&self, events: &[u8]);

    /// The window moved to a new activity whose Compose tree starts empty: everything the layer
    /// shows must be sent again. Never called while GPUI is drawing.
    fn reattached(&self) {}
}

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

    /// `Build.VERSION.SDK_INT` of the device.
    pub fn sdk_int(&self) -> Option<i32> {
        Some(self.open()?.host()?.config.get().sdk_int)
    }

    /// Plays `HapticFeedbackConstants` `constant` on the activity's decor view, which honours
    /// the user's touch feedback setting; whether it played.
    pub fn perform_haptic(&self, constant: i32) -> bool {
        self.open()
            .and_then(|window| window.host())
            .is_some_and(|host| host.activity.perform_haptic(constant))
    }

    /// Speaks `text` to TalkBack, politely, when an accessibility service is on.
    pub fn announce(&self, text: &str) {
        if let Some(host) = self.open().and_then(|window| window.host()) {
            host.activity.announce(text);
        }
    }

    /// Hosts `layer`'s controls over this window, replacing any layer set before.
    pub fn set_control_layer(&self, layer: Option<Rc<dyn ControlLayer>>) {
        if let Some(window) = self.open() {
            window.set_control_layer(layer);
        }
    }

    /// A control's fitting size in dp for `kind` and its encoded `props`, as the Kotlin library's
    /// `Metrics` measures it. `None` when no activity can answer.
    pub fn measure(&self, kind: u16, props: &[u8]) -> Option<(f32, f32)> {
        self.open()?.host()?.activity.measure(kind, props)
    }

    /// An accessibility service came or went; GPUI builds its tree only while one is on.
    pub fn set_a11y_active(&self, active: bool) {
        if let Some(window) = self.open() {
            window.a11y.set_active(active);
            window.force_full_frame();
        }
    }

    /// A service asked for `action` on GPUI's node `id`, with an optional text argument.
    pub fn a11y_action(&self, id: u64, action: gpui::accesskit::Action, value: Option<String>) {
        if let Some(window) = self.open() {
            window.a11y.action(id, action, value);
            window.request_frame();
        }
    }

    /// GPUI's tree in reading order, once per change, for the realizer's mirror.
    pub fn take_a11y_mirror(&self) -> Option<Vec<super::accessibility::MirrorNode>> {
        let window = self.open()?;
        if !window.a11y.is_active() {
            return window.a11y.take_mirror(window.scale()).map(|_| Vec::new());
        }
        window.a11y.take_mirror(window.scale())
    }

    /// Asks for a Choreographer frame, as GPUI's own invalidation does.
    pub fn request_frame(&self) {
        if let Some(window) = self.open() {
            window.request_frame();
        }
    }
}
