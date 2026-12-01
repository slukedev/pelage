//! One `NativeGpuiActivity` as Rust sees it: its Kotlin callbacks, its latest configuration and
//! its `SurfaceView`'s native window. Kotlin addresses it by a handle from [`register`].

use super::java::ActivityRef;
use crate::{config::HostConfig, handles::HandleSlab};
use raw_window_handle::{
    AndroidDisplayHandle, AndroidNdkWindowHandle, DisplayHandle, HandleError, HasDisplayHandle,
    HasWindowHandle, RawDisplayHandle, RawWindowHandle, WindowHandle,
};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

/// The `SurfaceView`'s `ANativeWindow`, held (one reference) while Android says the surface
/// exists. The renderer's Vulkan or GL surface is dropped before this is.
#[derive(Clone, Debug)]
pub(crate) struct Surface(pub(crate) ndk::native_window::NativeWindow);

impl HasWindowHandle for Surface {
    fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
        let raw = RawWindowHandle::AndroidNdk(AndroidNdkWindowHandle::new(self.0.ptr().cast()));
        // SAFETY: the pointer is a live ANativeWindow for as long as `self` holds its reference.
        Ok(unsafe { WindowHandle::borrow_raw(raw) })
    }
}

impl HasDisplayHandle for Surface {
    fn display_handle(&self) -> Result<DisplayHandle<'_>, HandleError> {
        // SAFETY: Android's display handle carries no pointers.
        Ok(unsafe {
            DisplayHandle::borrow_raw(RawDisplayHandle::Android(AndroidDisplayHandle::new()))
        })
    }
}

pub(crate) struct Host {
    pub(crate) handle: Cell<i64>,
    pub(crate) activity: ActivityRef,
    pub(crate) config: Cell<HostConfig>,
    /// Set once Kotlin has reported a configuration; until then `config` holds defaults.
    pub(crate) configured: Cell<bool>,
    pub(crate) surface: RefCell<Option<Surface>>,
    /// The surface's size in physical pixels, from `surfaceChanged`.
    pub(crate) surface_size: Cell<(i32, i32)>,
    /// Kotlin has a Choreographer callback posted that will call `nativeFrame`.
    pub(crate) frame_pending: Cell<bool>,
    pub(crate) high_frame_rate: Cell<bool>,
    pub(crate) back_enabled: Cell<Option<bool>>,
    /// Between `onStart` and `onStop`.
    pub(crate) started: Cell<bool>,
    /// Between `onResume` and `onPause`.
    pub(crate) resumed: Cell<bool>,
}

impl Host {
    pub(crate) fn new(activity: ActivityRef) -> Self {
        Self {
            handle: Cell::new(0),
            activity,
            config: Cell::new(HostConfig::default()),
            configured: Cell::new(false),
            surface: RefCell::new(None),
            surface_size: Cell::new((0, 0)),
            frame_pending: Cell::new(false),
            high_frame_rate: Cell::new(false),
            back_enabled: Cell::new(None),
            started: Cell::new(false),
            resumed: Cell::new(false),
        }
    }

    pub(crate) fn has_surface(&self) -> bool {
        self.surface.borrow().is_some()
    }

    /// Asks Kotlin for a Choreographer frame, once until it arrives.
    pub(crate) fn request_frame(&self) {
        if !self.frame_pending.replace(true) {
            self.activity.request_frame();
        }
    }

    /// Votes for the display's top refresh rate while content moves, and withdraws the vote at
    /// rest so the display can drop to its idle rate.
    pub(crate) fn set_high_frame_rate(&self, high: bool) {
        if self.high_frame_rate.replace(high) != high {
            self.activity.set_high_frame_rate(high);
        }
    }

    pub(crate) fn set_back_enabled(&self, enabled: bool) {
        if self.back_enabled.replace(Some(enabled)) != Some(enabled) {
            self.activity.set_back_enabled(enabled);
        }
    }
}

thread_local! {
    static HOSTS: RefCell<HandleSlab<Rc<Host>>> = RefCell::new(HandleSlab::default());
}

pub(crate) fn register(host: Rc<Host>) -> i64 {
    let handle = HOSTS.with(|hosts| hosts.borrow_mut().insert(host.clone()));
    host.handle.set(handle);
    handle
}

pub(crate) fn lookup(handle: i64) -> Option<Rc<Host>> {
    HOSTS.with(|hosts| hosts.borrow().get(handle).cloned())
}

/// Every registered activity.
pub(crate) fn all() -> Vec<Rc<Host>> {
    HOSTS.with(|hosts| hosts.borrow().values().cloned().collect())
}

pub(crate) fn release(handle: i64) -> Option<Rc<Host>> {
    HOSTS.with(|hosts| hosts.borrow_mut().remove(handle))
}
