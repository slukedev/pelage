//! A sheet: a GPUI view presented over the window that asks for it, as iOS's page sheet with
//! detents, macOS's window sheet and Android's modal bottom sheet. The task resolves when the
//! sheet is gone, however it went.

// Detents and the grabber are read only by the iOS and Android realizers.
#![cfg_attr(not(any(target_os = "ios", target_os = "android")), allow(dead_code))]

use gpui::{App, Context, Pixels, Render, Size, Task, Window, px, size};

/// A height a sheet rests at; on iOS the person drags between them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Detent {
    /// About half the screen.
    Medium,
    /// The full height, the page behind it pushed back.
    Large,
    /// This tall, for content that knows its height.
    Height(Pixels),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Sheet {
    pub(crate) detents: Vec<Detent>,
    pub(crate) grabber: Option<bool>,
    pub(crate) dismissible: bool,
    pub(crate) size: Size<Pixels>,
}

/// A sheet at the large detent, dismissible by a swipe down or Escape.
///
/// On Android it is Material 3's modal bottom sheet drawn in the window, at most 640 dp wide with
/// 28 dp top corners over a 32% scrim, opening at the first detent. Its handle drags it between
/// detents, and a drag down past the lowest, a tap on the scrim and Back, with its predictive
/// preview, dismiss it.
pub fn sheet() -> Sheet {
    Sheet {
        detents: vec![Detent::Large],
        grabber: None,
        dismissible: true,
        size: size(px(480.), px(400.)),
    }
}

impl Sheet {
    /// iOS and Android only: the heights it rests at, smallest first; it opens at the first.
    pub fn detents(mut self, detents: impl IntoIterator<Item = Detent>) -> Self {
        let detents: Vec<Detent> = detents.into_iter().collect();
        if !detents.is_empty() {
            self.detents = detents;
        }
        self
    }

    /// The grabber at the top edge. iOS shows it by default when there is more than one detent
    /// to drag between; Android shows Material's drag handle, which drags it, unless turned off.
    pub fn grabber(mut self, grabber: bool) -> Self {
        self.grabber = Some(grabber);
        self
    }

    /// Whether a swipe down closes it. Off for a sheet with edits, whose Cancel asks first.
    pub fn dismissible(mut self, dismissible: bool) -> Self {
        self.dismissible = dismissible;
        self
    }

    /// macOS only: the sheet's content size.
    pub fn size(mut self, size: Size<Pixels>) -> Self {
        self.size = size;
        self
    }

    pub(crate) fn shows_grabber(&self) -> bool {
        self.grabber.unwrap_or(self.detents.len() > 1)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SheetError {
    /// Windows and Linux have no sheets: show the content in the window instead.
    Unsupported,
    /// The sheet's window could not be opened.
    Failed,
}

/// Presents `build`'s view as a sheet over `window`. The task resolves once the sheet is gone:
/// closed by [`dismiss_sheet`], a swipe down or Escape. On iOS the sheet is the presented page
/// sheet; on macOS it is a window sheet on the main window; on Android it is drawn over the
/// window's page, which Back, the scrim and the handle also close.
pub fn present_sheet<V: Render + 'static>(
    sheet: Sheet,
    window: &mut Window,
    cx: &mut App,
    build: impl FnOnce(&mut Window, &mut Context<V>) -> V + 'static,
) -> Task<Result<(), SheetError>> {
    #[cfg(any(target_os = "macos", target_os = "ios"))]
    {
        present(sheet, window, cx, build)
    }
    #[cfg(target_os = "android")]
    {
        crate::platform::android::sheet::present(sheet, window, cx, build)
    }
    #[cfg(not(any(target_os = "macos", target_os = "ios", target_os = "android")))]
    {
        let _ = (sheet, window, cx, build);
        Task::ready(Err(SheetError::Unsupported))
    }
}

/// Closes the sheet `window` is: its task resolves and, on iOS, the page sheet slides away. On
/// Android the sheet shares its page's window, so this closes the sheet over `window` with its
/// exit motion.
pub fn dismiss_sheet(window: &mut Window, cx: &mut App) {
    #[cfg(target_os = "android")]
    crate::platform::android::sheet::dismiss(window, cx);
    #[cfg(not(target_os = "android"))]
    {
        let _ = cx;
        window.remove_window();
    }
}

#[cfg(any(target_os = "macos", target_os = "ios"))]
fn present<V: Render + 'static>(
    sheet: Sheet,
    window: &mut Window,
    cx: &mut App,
    build: impl FnOnce(&mut Window, &mut Context<V>) -> V + 'static,
) -> Task<Result<(), SheetError>> {
    use std::cell::RefCell;
    use std::rc::Rc;

    use futures_channel::oneshot;
    use gpui::{AppContext, Bounds, WindowBounds, WindowKind, WindowOptions};

    let options = WindowOptions {
        kind: WindowKind::Dialog,
        titlebar: None,
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None, sheet.size, cx,
        ))),
        ..WindowOptions::default()
    };
    let handle = match cx.open_window(options, |window, cx| cx.new(|cx| build(window, cx))) {
        Ok(handle) => handle,
        Err(_) => return Task::ready(Err(SheetError::Failed)),
    };
    let id = handle.window_id();
    #[cfg(target_os = "ios")]
    crate::platform::ios::sheet::present(window, handle.into(), &sheet, cx);
    #[cfg(target_os = "macos")]
    let _ = (window, &sheet);

    let (sender, receiver) = oneshot::channel::<()>();
    let sender = Rc::new(RefCell::new(Some(sender)));
    let subscription = Rc::new(RefCell::new(None));
    let held = subscription.clone();
    *subscription.borrow_mut() = Some(cx.on_window_closed(move |cx, closed| {
        if closed != id {
            return;
        }
        if let Some(sender) = sender.borrow_mut().take() {
            let _ = sender.send(());
        }
        // Dropped after this callback returns: it no longer needs to hear closes.
        let held = held.clone();
        cx.defer(move |_| drop(held.borrow_mut().take()));
    }));
    cx.spawn(async move |_| receiver.await.map_err(|_| SheetError::Failed))
}
