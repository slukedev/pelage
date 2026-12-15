//! A sheet: a GPUI view presented over the window that asks for it, with the platform's own
//! chrome around it: iOS's page sheet with detents and a navigation bar, a window sheet on
//! macOS, an `AdwDialog` on Linux, a `ContentDialog` on Windows, and Material 3's modal bottom
//! sheet or full-screen dialog on Android. The task resolves when the sheet is gone, however it
//! went.

// Detents and the grabber are read only by the iOS and Android realizers.
#![cfg_attr(not(any(target_os = "ios", target_os = "android")), allow(dead_code))]

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gpui::{
    AnyView, AnyWindowHandle, App, AppContext, Context, Entity, Pixels, Render, SharedString, Task,
    Window,
};

use crate::core::motion::Animation;

#[cfg(target_os = "ios")]
thread_local! {
    /// The windows that are sheets, which leave the app's safe area to the window under them.
    static SHEET_WINDOWS: RefCell<std::collections::HashSet<gpui::WindowId>> =
        RefCell::default();
}

/// Whether `window` is a sheet's own window (or a page pushed in one) rather than a page's.
#[cfg(target_os = "ios")]
pub(crate) fn is_sheet_window(window: &Window) -> bool {
    let id = window.window_handle().window_id();
    SHEET_WINDOWS.with_borrow(|windows| windows.contains(&id))
}

#[cfg(target_os = "ios")]
pub(crate) fn mark_sheet_window(id: gpui::WindowId, sheet: bool) {
    SHEET_WINDOWS.with_borrow_mut(|windows| {
        if sheet {
            windows.insert(id);
        } else {
            windows.remove(&id);
        }
    });
}

/// A height a sheet rests at; on iOS and Android the person drags between them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Detent {
    /// About half the screen.
    Medium,
    /// The full height, the page behind it pushed back.
    Large,
    /// This tall, for content that knows its height.
    Height(Pixels),
    /// As tall as the content and its chrome, following it as it grows and shrinks.
    Fit,
}

/// How the sheet presents on a phone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SheetStyle {
    /// A sheet that rests at its detents over the page.
    Sheet,
    /// A long task: iOS's page sheet at its full height, Android's full-screen dialog.
    Dialog,
}

type Dismissed = Rc<RefCell<Option<Box<dyn FnOnce(&mut App)>>>>;

#[derive(Clone)]
pub struct Sheet {
    pub(crate) style: SheetStyle,
    pub(crate) detents: Vec<Detent>,
    pub(crate) grabber: Option<bool>,
    pub(crate) dismissible: bool,
    pub(crate) width: Pixels,
    pub(crate) height: Option<Pixels>,
    pub(crate) title: Option<SharedString>,
    pub(crate) subtitle: Option<SharedString>,
    pub(crate) cancel: Option<SharedString>,
    pub(crate) cancel_done: bool,
    pub(crate) done_trailing: bool,
    pub(crate) primary: Option<SharedString>,
    pub(crate) primary_enabled: bool,
    pub(crate) on_dismiss: Option<Dismissed>,
}

impl std::fmt::Debug for Sheet {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Sheet")
            .field("style", &self.style)
            .field("detents", &self.detents)
            .field("title", &self.title)
            .field("cancel", &self.cancel)
            .field("primary", &self.primary)
            .finish_non_exhaustive()
    }
}

/// A sheet at the large detent, dismissible by a swipe down, a tap outside, Back or Escape.
pub fn sheet() -> Sheet {
    Sheet {
        style: SheetStyle::Sheet,
        detents: vec![Detent::Large],
        grabber: None,
        dismissible: true,
        width: gpui::px(480.),
        height: None,
        title: None,
        subtitle: None,
        cancel: None,
        cancel_done: false,
        done_trailing: false,
        primary: None,
        primary_enabled: true,
        on_dismiss: None,
    }
}

/// A sheet for a long task, such as a form of many sections: iOS's page sheet at its full height
/// and Android's full-screen dialog, which slides up over the whole window with its close button,
/// title and action in a top app bar. On macOS, Windows and Linux it is the same as [`sheet`].
pub fn dialog() -> Sheet {
    Sheet {
        style: SheetStyle::Dialog,
        ..sheet()
    }
}

impl Sheet {
    /// iOS and Android only: the heights it rests at, smallest first; it opens at the first.
    /// A [`dialog`] is always full height.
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

    /// Whether a swipe down, a tap outside or Back may close it. Cancel and Escape always may.
    /// For a sheet that asks before losing edits, use [`SheetHandle::set_has_edits`] instead.
    pub fn dismissible(mut self, dismissible: bool) -> Self {
        self.dismissible = dismissible;
        self
    }

    /// The navigation bar's title on iOS; on macOS it is drawn at the top of the content on its
    /// margin, as a macOS 27 sheet names itself. The header bar's on Linux, the dialog's on
    /// Windows and, on Android, a headline over the content or the full-screen dialog's bar.
    pub fn title(mut self, title: impl Into<SharedString>) -> Self {
        self.title = Some(title.into());
        self
    }

    /// A smaller line under the title: iOS's navigation bar subtitle, the header bar's subtitle on
    /// Linux, and a line under the title elsewhere.
    pub fn subtitle(mut self, subtitle: impl Into<SharedString>) -> Self {
        self.subtitle = Some(subtitle.into());
        self
    }

    /// A button that closes the sheet without saving, labelled `label`: iOS's close button (the
    /// label is what VoiceOver reads), a push button on macOS and Windows, the header bar's start
    /// on Linux and Android's close button. Escape presses it everywhere.
    pub fn cancel(mut self, label: impl Into<SharedString>) -> Self {
        self.cancel = Some(label.into());
        self
    }

    /// A button that closes a sheet with nothing to lose, labelled `label` (usually Done): iOS's
    /// Done button in the bar's leading place, and the same button as [`Self::cancel`]
    /// elsewhere. A form can start with Done and switch to Cancel once it has edits, with
    /// [`SheetHandle::set_cancel`].
    pub fn done(mut self, label: impl Into<SharedString>) -> Self {
        self.cancel = Some(label.into());
        self.cancel_done = true;
        self.done_trailing = false;
        self
    }

    /// As [`Self::done`], with iOS's Done in the bar's trailing place, where Settings puts it,
    /// for a sheet with no [`Self::primary`], and at the end of Linux's header bar. The same
    /// button as [`Self::done`] elsewhere.
    pub fn done_trailing(mut self, label: impl Into<SharedString>) -> Self {
        self.cancel = Some(label.into());
        self.cancel_done = true;
        self.done_trailing = true;
        self
    }

    /// The action the sheet is for, such as Add or Save, run by [`SheetHandle::on_primary`]:
    /// iOS's confirm button (the label is what VoiceOver reads), the default push button on
    /// macOS, the accent button on Windows, the suggested action on Linux and the action at the
    /// end of Android's bar. Return presses it on the desktop while it is enabled.
    pub fn primary(mut self, label: impl Into<SharedString>) -> Self {
        self.primary = Some(label.into());
        self
    }

    /// Whether the primary button starts enabled; [`SheetHandle::set_primary_enabled`] changes it.
    pub fn primary_enabled(mut self, enabled: bool) -> Self {
        self.primary_enabled = enabled;
        self
    }

    /// The content's width on macOS, Windows and Linux's floating dialog, 480 px unless set. Its
    /// height follows the content up to what the window can show, and the content scrolls past
    /// that.
    pub fn width(mut self, width: Pixels) -> Self {
        self.width = width;
        self
    }

    /// A fixed height for the content on macOS, Windows and Linux, for content that fills what it
    /// is given, such as a list, rather than having a height of its own.
    pub fn height(mut self, height: Pixels) -> Self {
        self.height = Some(height);
        self
    }

    /// Runs once the sheet is gone, however it went, as the task [`present_sheet`] returns
    /// resolves.
    pub fn on_dismiss(mut self, run: impl FnOnce(&mut App) + 'static) -> Self {
        self.on_dismiss = Some(Rc::new(RefCell::new(Some(Box::new(run)))));
        self
    }

    pub(crate) fn shows_grabber(&self) -> bool {
        self.grabber.unwrap_or(self.detents.len() > 1)
    }

    /// Whether the platform draws a bar or header around the content.
    pub(crate) fn has_chrome(&self) -> bool {
        self.title.is_some() || self.cancel.is_some() || self.primary.is_some()
    }

    /// The content's width before the platform has laid the sheet out once.
    pub(crate) fn first_metrics(&self) -> SheetMetrics {
        SheetMetrics {
            content_width: self.width,
            max_height: self.height.unwrap_or(gpui::px(0.)),
        }
    }

    pub(crate) fn fire_dismissed(&self, cx: &mut App) {
        let run = self
            .on_dismiss
            .as_ref()
            .and_then(|run| run.borrow_mut().take());
        if let Some(run) = run {
            run(cx);
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SheetError {
    /// The sheet's window could not be opened.
    Failed,
}

pub(crate) type Callback = Rc<dyn Fn(&mut Window, &mut App)>;

/// The room a sheet gives its content, as the platform last laid it out. Read it with
/// [`SheetHandle::metrics`] to size the content to the sheet instead of working out each
/// platform's margins.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SheetMetrics {
    /// The width the content is laid out in: the sheet's width less nothing the content must pad
    /// for itself, so a form fills it as it would a page.
    pub content_width: Pixels,
    /// The most the content can show before it scrolls, zero until the sheet has laid out once.
    pub max_height: Pixels,
}

/// A page pushed inside a sheet: its title, an optional smaller line under it, and, for a step
/// of a flow, its own close button and action.
#[derive(Clone)]
pub struct SheetPage {
    pub(crate) title: SharedString,
    pub(crate) subtitle: Option<SharedString>,
    pub(crate) cancel: Option<SharedString>,
    pub(crate) cancel_done: bool,
    pub(crate) done_trailing: bool,
    pub(crate) can_pop: bool,
    pub(crate) primary: Option<SharedString>,
    pub(crate) primary_enabled: bool,
    pub(crate) on_primary: Option<Callback>,
}

impl std::fmt::Debug for SheetPage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SheetPage")
            .field("title", &self.title)
            .field("subtitle", &self.subtitle)
            .field("cancel", &self.cancel)
            .field("done_trailing", &self.done_trailing)
            .field("can_pop", &self.can_pop)
            .field("primary", &self.primary)
            .field("primary_enabled", &self.primary_enabled)
            .finish_non_exhaustive()
    }
}

/// A page to push with [`SheetHandle::push_page`], titled `title`.
pub fn sheet_page(title: impl Into<SharedString>) -> SheetPage {
    SheetPage {
        title: title.into(),
        subtitle: None,
        cancel: None,
        cancel_done: false,
        done_trailing: false,
        can_pop: true,
        primary: None,
        primary_enabled: true,
        on_primary: None,
    }
}

impl SheetPage {
    pub fn subtitle(mut self, subtitle: impl Into<SharedString>) -> Self {
        self.subtitle = Some(subtitle.into());
        self
    }

    /// The page's own button that closes the whole sheet, beside its back button, as each step
    /// of a flow offers Close: the root's [`Sheet::cancel`], asking first while there are edits.
    /// Without it a page shows what the platform shows on every page.
    pub fn cancel(mut self, label: impl Into<SharedString>) -> Self {
        self.cancel = Some(label.into());
        self.cancel_done = false;
        self
    }

    /// As [`Self::cancel`], drawn as [`Sheet::done`] is: iOS's Done.
    pub fn done(mut self, label: impl Into<SharedString>) -> Self {
        self.cancel = Some(label.into());
        self.cancel_done = true;
        self.done_trailing = false;
        self
    }

    /// As [`Self::done`], with iOS's Done in the bar's trailing place, as [`Sheet::done_trailing`]
    /// puts the root's, for a page with no [`Self::primary`]. Linux puts a page's Done at the
    /// end of its header bar either way, and the other platforms draw it as [`Self::done`].
    pub fn done_trailing(mut self, label: impl Into<SharedString>) -> Self {
        self.cancel = Some(label.into());
        self.cancel_done = true;
        self.done_trailing = true;
        self
    }

    /// Whether the person can go back from this page, as `AdwNavigationPage`'s `can-pop`:
    /// `false` hides the back button and stops Alt+Left, Command-[, the mouse's back button,
    /// Android's back gesture and iOS's edge swipe popping it, for a step that cannot be
    /// undone, such as a finished flow. [`SheetHandle::pop_page`] still pops it, and Escape and
    /// the page's own close still close the sheet.
    pub fn can_pop(mut self, can_pop: bool) -> Self {
        self.can_pop = can_pop;
        self
    }

    /// The page's own action, such as Next, where the root page shows its primary: iOS's
    /// confirm button, the default button on macOS, the accent button on Windows, the suggested
    /// action on Linux and the action at the end of Android's bar. `run` runs on a click, or
    /// Return on the desktop, while it is enabled; the sheet stays up.
    pub fn primary(
        mut self,
        label: impl Into<SharedString>,
        run: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Self {
        self.primary = Some(label.into());
        self.on_primary = Some(Rc::new(run));
        self
    }

    /// Whether the page's action starts enabled; [`SheetHandle::set_page_primary_enabled`]
    /// changes it while the page is on top.
    pub fn primary_enabled(mut self, enabled: bool) -> Self {
        self.primary_enabled = enabled;
        self
    }
}

/// A pushed page: what its bar shows and what draws it. On iOS each page is a GPUI window of its
/// own in the sheet's navigation controller; elsewhere a view the sheet draws over the root.
#[derive(Clone)]
pub(crate) struct PageEntry {
    pub(crate) page: SheetPage,
    #[cfg_attr(target_os = "ios", allow(dead_code))]
    pub(crate) view: Option<AnyView>,
    #[cfg(target_os = "ios")]
    pub(crate) window: Option<AnyWindowHandle>,
}

/// Which way the pages last moved.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PageOp {
    Push,
    Pop,
}

/// A push or pop on its way: the page leaving, kept until it has moved out.
#[derive(Clone)]
pub(crate) struct PageMove {
    pub(crate) op: PageOp,
    pub(crate) animation: Animation,
    pub(crate) leaving: Option<AnyView>,
}

/// What the chrome shows, as the content last set it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Chrome {
    pub(crate) title: Option<SharedString>,
    pub(crate) subtitle: Option<SharedString>,
    pub(crate) cancel: Option<SharedString>,
    pub(crate) cancel_done: bool,
    pub(crate) done_trailing: bool,
    pub(crate) primary: Option<SharedString>,
    pub(crate) primary_enabled: bool,
    pub(crate) has_edits: bool,
    pub(crate) dismissible: bool,
}

/// Where a sheet lives: the window that draws its content and how to close it there.
pub(crate) struct Mount {
    pub(crate) window: AnyWindowHandle,
    pub(crate) close: Callback,
    /// iOS: pushes a changed title, button or edits to UIKit's bar and presentation.
    pub(crate) changed: Option<Rc<dyn Fn(&Chrome)>>,
}

pub(crate) struct SheetState {
    chrome: RefCell<Chrome>,
    on_primary: RefCell<Option<Callback>>,
    on_attempt: RefCell<Option<Callback>>,
    mount: RefCell<Option<Mount>>,
    closing: Cell<bool>,
    /// The content's height with its chrome, for [`Detent::Fit`], and who to tell it changed.
    fit: Cell<f32>,
    on_fit: RefCell<Option<Rc<dyn Fn()>>>,
    metrics: Cell<SheetMetrics>,
    pages: RefCell<Vec<PageEntry>>,
    moving: RefCell<Option<PageMove>>,
    /// The motion the platform moves pages with, read when one is pushed or popped.
    page_easing: Cell<Option<crate::core::motion::Easing>>,
    /// iOS: pushes and pops the sheet's navigation controller.
    #[cfg(target_os = "ios")]
    navigator: RefCell<Option<Rc<dyn crate::platform::ios::sheet::PageNavigator>>>,
}

/// The content's hold on its sheet: the title and buttons it shows, whether it has edits, what
/// its buttons do, and a way to close it. Cheap to clone; every clone is the same sheet.
#[derive(Clone)]
pub struct SheetHandle(pub(crate) Rc<SheetState>);

impl std::fmt::Debug for SheetHandle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("SheetHandle")
            .field(&*self.0.chrome.borrow())
            .finish()
    }
}

impl SheetHandle {
    pub(crate) fn new(sheet: &Sheet) -> Self {
        Self(Rc::new(SheetState {
            chrome: RefCell::new(Chrome {
                title: sheet.title.clone(),
                subtitle: sheet.subtitle.clone(),
                cancel: sheet.cancel.clone(),
                cancel_done: sheet.cancel_done,
                done_trailing: sheet.done_trailing,
                primary: sheet.primary.clone(),
                primary_enabled: sheet.primary_enabled,
                has_edits: false,
                dismissible: sheet.dismissible,
            }),
            on_primary: RefCell::new(None),
            on_attempt: RefCell::new(None),
            mount: RefCell::new(None),
            closing: Cell::new(false),
            fit: Cell::new(0.),
            on_fit: RefCell::new(None),
            metrics: Cell::new(sheet.first_metrics()),
            pages: RefCell::new(Vec::new()),
            moving: RefCell::new(None),
            page_easing: Cell::new(None),
            #[cfg(target_os = "ios")]
            navigator: RefCell::new(None),
        }))
    }

    /// Runs `run` on the content when the primary button is pressed, or Return on the desktop.
    /// The sheet stays up: call [`Self::dismiss`] once the work is saved.
    pub fn on_primary<V: 'static>(
        &self,
        cx: &mut Context<V>,
        run: impl Fn(&mut V, &mut Window, &mut Context<V>) + 'static,
    ) {
        *self.0.on_primary.borrow_mut() = Some(callback(cx.entity(), run));
    }

    /// Runs `run` on the content when the person tries to close a sheet that has edits: Cancel,
    /// Escape, a swipe down, a tap outside or Back. Ask whether to discard them, then call
    /// [`Self::dismiss`] to close it. Without it, those do nothing while there are edits.
    pub fn on_attempt_dismiss<V: 'static>(
        &self,
        cx: &mut Context<V>,
        run: impl Fn(&mut V, &mut Window, &mut Context<V>) + 'static,
    ) {
        *self.0.on_attempt.borrow_mut() = Some(callback(cx.entity(), run));
    }

    /// Whether the content holds edits that closing would lose. While it does, the sheet cannot
    /// be swiped away and every way out but [`Self::dismiss`] calls
    /// [`Self::on_attempt_dismiss`].
    pub fn set_has_edits(&self, has_edits: bool, cx: &mut App) {
        self.update(cx, |chrome| chrome.has_edits = has_edits);
    }

    /// Enables or disables the primary button, as the content becomes ready to save.
    pub fn set_primary_enabled(&self, enabled: bool, cx: &mut App) {
        self.update(cx, |chrome| chrome.primary_enabled = enabled);
    }

    pub fn set_title(&self, title: impl Into<SharedString>, cx: &mut App) {
        let title = title.into();
        self.update(cx, |chrome| chrome.title = Some(title));
    }

    /// The line under the root page's title; `None` removes it.
    pub fn set_subtitle(&self, subtitle: Option<SharedString>, cx: &mut App) {
        self.update(cx, |chrome| chrome.subtitle = subtitle);
    }

    /// Relabels the primary button after presenting, such as Add becoming Save.
    pub fn set_primary(&self, label: impl Into<SharedString>, cx: &mut App) {
        let label = label.into();
        self.update(cx, |chrome| chrome.primary = Some(label));
    }

    /// Relabels the button that closes without saving: `done` shows it as a Done button (iOS's
    /// checkmark), as a sheet with nothing to lose does, and `false` as Cancel.
    pub fn set_cancel(&self, label: impl Into<SharedString>, done: bool, cx: &mut App) {
        let label = label.into();
        self.update(cx, |chrome| {
            chrome.cancel = Some(label);
            chrome.cancel_done = done;
        });
    }

    /// Enables or disables the top pushed page's own action ([`SheetPage::primary`]), as its
    /// step becomes ready. Does nothing on the root page; use [`Self::set_primary_enabled`].
    pub fn set_page_primary_enabled(&self, enabled: bool, cx: &mut App) {
        let changed = {
            let mut pages = self.0.pages.borrow_mut();
            match pages.last_mut() {
                Some(entry) if entry.page.primary_enabled != enabled => {
                    entry.page.primary_enabled = enabled;
                    true
                }
                _ => false,
            }
        };
        if !changed {
            return;
        }
        #[cfg(target_os = "ios")]
        {
            let _ = cx;
            let navigator = self.0.navigator.borrow().clone();
            if let Some(navigator) = navigator {
                navigator.page_primary_enabled(self.depth(), enabled);
            }
        }
        #[cfg(not(target_os = "ios"))]
        self.refresh(cx);
    }

    /// The room the sheet gives its content as last laid out: lay the content out in
    /// `content_width` rather than working out each platform's margins. Read it in `render`;
    /// the sheet redraws its content when it changes.
    pub fn metrics(&self) -> SheetMetrics {
        self.0.metrics.get()
    }

    /// Pushes a page over the sheet's current one, with a back button in the sheet's bar that
    /// pops it, and the platform's push motion: a `UINavigationController` push on iOS, the
    /// sheet's own page stack elsewhere (`AdwNavigationView`'s slide on Linux, a Frame's slide on
    /// Windows, Material's shared axis on Android and a slide on macOS). The back button,
    /// Alt+Left (Linux and Windows), Command-[ (macOS), Android's back gesture and iOS's edge
    /// swipe pop it; Escape still closes the sheet. While a page is pushed the bar shows its
    /// title and the back button, and the page's own [`SheetPage::cancel`] and
    /// [`SheetPage::primary`] when it has them; the root's primary action stays on the root.
    pub fn push_page<V: Render + 'static>(
        &self,
        page: SheetPage,
        window: &mut Window,
        cx: &mut App,
        build: impl FnOnce(&SheetHandle, &mut Window, &mut Context<V>) -> V + 'static,
    ) {
        if self.0.closing.get() {
            return;
        }
        #[cfg(target_os = "ios")]
        {
            let navigator = self.0.navigator.borrow().clone();
            if let Some(navigator) = navigator {
                let handle = self.clone();
                let opened = crate::platform::ios::sheet::open_page(
                    &handle,
                    page.clone(),
                    window,
                    cx,
                    build,
                );
                if let Some(window) = opened {
                    self.0.pages.borrow_mut().push(PageEntry {
                        page,
                        view: None,
                        window: Some(window),
                    });
                    navigator.push(window, cx);
                }
            }
        }
        #[cfg(not(target_os = "ios"))]
        {
            let handle = self.clone();
            let view: AnyView = cx.new(|cx| build(&handle, window, cx)).into();
            self.0.pages.borrow_mut().push(PageEntry {
                page,
                view: Some(view),
            });
            self.start_move(PageOp::Push, None);
            self.refresh(cx);
        }
    }

    /// Changes the top pushed page's bar in place, keeping its content: its title, subtitle,
    /// buttons and whether it can go back, as a step that finishes becomes its result without
    /// pushing another page. Does nothing on the root page; use [`Self::set_title`] and the
    /// other setters there.
    pub fn replace_top_page(&self, page: SheetPage, cx: &mut App) {
        let replaced = {
            let mut pages = self.0.pages.borrow_mut();
            match pages.last_mut() {
                Some(entry) => {
                    entry.page = page;
                    Some(entry.clone())
                }
                None => None,
            }
        };
        let Some(entry) = replaced else {
            return;
        };
        #[cfg(target_os = "ios")]
        if let Some(window) = entry.window {
            crate::platform::ios::sheet::apply_page(self, window, &entry.page, cx);
        }
        #[cfg(not(target_os = "ios"))]
        {
            let _ = entry;
            self.refresh(cx);
        }
    }

    /// Pops the top page, as its back button does. Does nothing on the root page.
    pub fn pop_page(&self, cx: &mut App) {
        if self.depth() == 0 {
            return;
        }
        #[cfg(target_os = "ios")]
        {
            let navigator = self.0.navigator.borrow().clone();
            if let Some(navigator) = navigator {
                let dropped = navigator.pop(1, cx);
                self.close_unshown(dropped, cx);
            }
        }
        #[cfg(not(target_os = "ios"))]
        {
            let leaving = self.0.pages.borrow_mut().pop().and_then(|entry| entry.view);
            self.start_move(PageOp::Pop, leaving);
            self.refresh(cx);
        }
    }

    /// Pops every pushed page, back to the root.
    pub fn pop_to_root(&self, cx: &mut App) {
        let depth = self.depth();
        if depth == 0 {
            return;
        }
        #[cfg(target_os = "ios")]
        {
            let navigator = self.0.navigator.borrow().clone();
            if let Some(navigator) = navigator {
                let dropped = navigator.pop(depth, cx);
                self.close_unshown(dropped, cx);
            }
        }
        #[cfg(not(target_os = "ios"))]
        {
            let leaving = {
                let mut pages = self.0.pages.borrow_mut();
                let top = pages.pop().and_then(|entry| entry.view);
                pages.clear();
                top
            };
            self.start_move(PageOp::Pop, leaving);
            self.refresh(cx);
        }
    }

    /// How many pages are pushed over the root: 0 on the root page.
    pub fn depth(&self) -> usize {
        self.0.pages.borrow().len()
    }
    pub fn has_edits(&self) -> bool {
        self.0.chrome.borrow().has_edits
    }

    pub fn primary_enabled(&self) -> bool {
        self.0.chrome.borrow().primary_enabled
    }

    /// Closes the sheet with its exit motion, edits or not. The task resolves once it is gone.
    pub fn dismiss(&self, cx: &mut App) {
        if self.0.closing.replace(true) {
            return;
        }
        let Some((window, close)) = self
            .0
            .mount
            .borrow()
            .as_ref()
            .map(|mount| (mount.window, mount.close.clone()))
        else {
            return;
        };
        // Deferred: the content usually asks from inside its own window's update.
        cx.defer(move |cx| {
            let _ = window.update(cx, |_, window, cx| close(window, cx));
        });
    }

    pub(crate) fn chrome(&self) -> Chrome {
        self.0.chrome.borrow().clone()
    }

    pub(crate) fn pages(&self) -> Vec<PageEntry> {
        self.0.pages.borrow().clone()
    }

    /// Whether a person can pop the top page: there is one, and it allows it
    /// ([`SheetPage::can_pop`]).
    pub(crate) fn can_go_back(&self) -> bool {
        self.0
            .pages
            .borrow()
            .last()
            .is_some_and(|entry| entry.page.can_pop)
    }

    /// The top pushed page, or `None` on the root.
    pub(crate) fn top_page(&self) -> Option<PageEntry> {
        self.0.pages.borrow().last().cloned()
    }

    /// The title of the page under the top one, which a back button names.
    pub(crate) fn back_title(&self) -> Option<SharedString> {
        let pages = self.0.pages.borrow();
        match pages.len() {
            0 => None,
            1 => self.0.chrome.borrow().title.clone(),
            n => Some(pages[n - 2].page.title.clone()),
        }
    }

    /// The page move under way, if any; finished moves are dropped here.
    pub(crate) fn page_move(&self) -> Option<PageMove> {
        let mut moving = self.0.moving.borrow_mut();
        if moving
            .as_ref()
            .is_some_and(|m| m.animation.is_done(std::time::Instant::now()))
        {
            *moving = None;
        }
        moving.clone()
    }

    /// The platform's page motion, set before the first push draws.
    pub(crate) fn set_page_easing(&self, easing: crate::core::motion::Easing) {
        self.0.page_easing.set(Some(easing));
    }

    #[cfg_attr(target_os = "ios", allow(dead_code))]
    fn start_move(&self, op: PageOp, leaving: Option<AnyView>) {
        let easing = self
            .0
            .page_easing
            .get()
            .unwrap_or(crate::core::motion::Motion::native().standard);
        let reduced = crate::core::motion::system_reduces_motion();
        *self.0.moving.borrow_mut() = Some(PageMove {
            op,
            animation: Animation::new(easing, reduced),
            leaving,
        });
    }

    /// The pages changed: the window redraws, and iOS's bar follows.
    #[cfg_attr(target_os = "ios", allow(dead_code))]
    fn refresh(&self, cx: &mut App) {
        let window = self.0.mount.borrow().as_ref().map(|mount| mount.window);
        if let Some(window) = window {
            cx.defer(move |cx| {
                let _ = window.update(cx, |_, window, _| window.refresh());
            });
        }
    }

    /// The platform laid the content out with this much room; `true` when that changed, so the
    /// caller draws once more for content that reads it.
    pub(crate) fn set_metrics(&self, metrics: SheetMetrics) -> bool {
        self.0.metrics.replace(metrics) != metrics
    }

    /// iOS: pages popped by UIKit (the back button or the edge swipe) leave the stack here.
    #[cfg(target_os = "ios")]
    pub(crate) fn truncate_pages(&self, depth: usize) -> Vec<PageEntry> {
        let mut pages = self.0.pages.borrow_mut();
        if depth >= pages.len() {
            return Vec::new();
        }
        pages.split_off(depth)
    }

    /// iOS: closes the top `count` pages, which were popped before UIKit ever showed them.
    #[cfg(target_os = "ios")]
    fn close_unshown(&self, count: usize, cx: &mut App) {
        if count == 0 {
            return;
        }
        let keep = self.depth().saturating_sub(count);
        for window in self
            .truncate_pages(keep)
            .into_iter()
            .filter_map(|entry| entry.window)
        {
            crate::platform::ios::sheet::mark_window_closed(window, cx);
        }
    }

    #[cfg(target_os = "ios")]
    pub(crate) fn set_navigator(
        &self,
        navigator: Rc<dyn crate::platform::ios::sheet::PageNavigator>,
    ) {
        *self.0.navigator.borrow_mut() = Some(navigator);
    }

    /// Back on a pushed page (Escape, Alt+Left, a back gesture): pops it. `false` on the root.
    pub(crate) fn back(&self, cx: &mut App) -> bool {
        if !self.can_go_back() || self.0.closing.get() {
            return false;
        }
        self.pop_page(cx);
        true
    }

    pub(crate) fn is_closing(&self) -> bool {
        self.0.closing.get()
    }

    /// Marks it closing without asking its mount: the platform closed it itself.
    pub(crate) fn closed(&self) {
        self.0.closing.set(true);
    }

    pub(crate) fn mount(&self, mount: Mount) {
        *self.0.mount.borrow_mut() = Some(mount);
    }

    pub(crate) fn fit(&self) -> f32 {
        self.0.fit.get()
    }

    /// The content and chrome laid out this tall: a [`Detent::Fit`] sheet follows it.
    pub(crate) fn set_fit(&self, height: f32) {
        if (self.0.fit.replace(height) - height).abs() < 0.5 {
            return;
        }
        let hook = self.0.on_fit.borrow().clone();
        if let Some(hook) = hook {
            hook();
        }
    }

    pub(crate) fn on_fit(&self, hook: Rc<dyn Fn()>) {
        *self.0.on_fit.borrow_mut() = Some(hook);
    }

    pub(crate) fn same(&self, other: &SheetHandle) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }

    /// Whether a swipe, a tap outside or Back closes it right now, rather than asking.
    pub(crate) fn closes_freely(&self) -> bool {
        let chrome = self.0.chrome.borrow();
        chrome.dismissible && !chrome.has_edits
    }

    /// Whether those gestures are heard at all: they close it, or they ask the content.
    pub(crate) fn hears_dismissal(&self) -> bool {
        let chrome = self.0.chrome.borrow();
        if chrome.has_edits {
            self.0.on_attempt.borrow().is_some()
        } else {
            chrome.dismissible
        }
    }

    /// Cancel, Escape or a dismissing gesture: closes it, or asks the content while it has
    /// edits. `explicit` is Cancel or Escape, which close even a sheet that is not dismissible.
    pub(crate) fn request_dismiss(&self, explicit: bool, window: &mut Window, cx: &mut App) {
        if self.0.closing.get() {
            return;
        }
        let (has_edits, dismissible) = {
            let chrome = self.0.chrome.borrow();
            (chrome.has_edits, chrome.dismissible)
        };
        if has_edits {
            let attempt = self.0.on_attempt.borrow().clone();
            if let Some(attempt) = attempt {
                attempt(window, cx);
            }
        } else if dismissible || explicit {
            self.dismiss(cx);
        }
    }

    /// The primary button or Return: runs the content's handler while it is enabled, or the
    /// top page's own when it has one.
    pub(crate) fn activate_primary(&self, window: &mut Window, cx: &mut App) {
        if self.0.closing.get() {
            return;
        }
        if let Some(page) = self
            .top_page()
            .map(|entry| entry.page)
            .filter(|page| page.primary.is_some())
        {
            if let Some(run) = page.on_primary.filter(|_| page.primary_enabled) {
                run(window, cx);
            }
            return;
        }
        if !self.primary_enabled() {
            return;
        }
        let run = self.0.on_primary.borrow().clone();
        if let Some(run) = run {
            run(window, cx);
        }
    }

    fn update(&self, cx: &mut App, change: impl FnOnce(&mut Chrome)) {
        let chrome = {
            let mut chrome = self.0.chrome.borrow_mut();
            let before = chrome.clone();
            change(&mut chrome);
            if *chrome == before {
                return;
            }
            chrome.clone()
        };
        let mount = self.0.mount.borrow();
        let Some(mount) = mount.as_ref() else {
            return;
        };
        if let Some(changed) = &mount.changed {
            changed(&chrome);
        }
        let window = mount.window;
        cx.defer(move |cx| {
            let _ = window.update(cx, |_, window, _| window.refresh());
        });
    }
}

fn callback<V: 'static>(
    entity: Entity<V>,
    run: impl Fn(&mut V, &mut Window, &mut Context<V>) + 'static,
) -> Callback {
    let entity = entity.downgrade();
    Rc::new(move |window: &mut Window, cx: &mut App| {
        let _ = entity.update(cx, |view, cx| run(view, window, cx));
    })
}

/// Presents `build`'s view as a sheet over `window`, with the chrome `sheet` asks for. `build`
/// gets the sheet's [`SheetHandle`]: keep it to say what the primary button does, enable it as
/// the content becomes valid, mark edits, and close the sheet once its work is done.
///
/// The task resolves once the sheet is gone: closed by [`SheetHandle::dismiss`], Cancel, a swipe
/// down, a tap outside, Back or Escape.
///
/// - iOS: the GPUI window's view controller as a page sheet with detents and a grabber, inside a
///   navigation controller when it has a title or buttons. The content keeps above the keyboard.
/// - macOS: a GPUI window attached to the main window as a sheet and sized to its content, the
///   title drawn on the content's margin and the buttons along the bottom.
/// - Windows: WinUI 3's `ContentDialog`, drawn in the window over its smoke layer.
/// - Linux: an adaptive `AdwDialog` drawn in the window: floating where the window is wide, a
///   bottom sheet where it is 450 px wide or less.
/// - Android: Material 3's modal bottom sheet or, for a [`dialog`], its full-screen dialog,
///   drawn in the window over the page, with predictive back.
pub fn present_sheet<V: Render + 'static>(
    sheet: Sheet,
    window: &mut Window,
    cx: &mut App,
    build: impl FnOnce(&SheetHandle, &mut Window, &mut Context<V>) -> V + 'static,
) -> Task<Result<(), SheetError>> {
    let handle = SheetHandle::new(&sheet);
    #[cfg(any(target_os = "macos", target_os = "ios"))]
    {
        present_window(sheet, handle, window, cx, build)
    }
    #[cfg(not(any(target_os = "macos", target_os = "ios")))]
    {
        let held = handle.clone();
        let view = cx.new(|cx| build(&held, window, cx)).into();
        crate::platform::sheets::present(sheet, handle, view, window, cx)
    }
}

/// Closes the sheet `window` is (iOS and macOS), or the topmost sheet over `window` (Windows,
/// Linux and Android). Its task resolves once it is gone.
pub fn dismiss_sheet(window: &mut Window, cx: &mut App) {
    #[cfg(any(target_os = "macos", target_os = "ios"))]
    {
        let _ = cx;
        window.remove_window();
    }
    #[cfg(not(any(target_os = "macos", target_os = "ios")))]
    crate::platform::sheets::dismiss_top(window, cx);
}

#[cfg(any(target_os = "macos", target_os = "ios"))]
fn present_window<V: Render + 'static>(
    sheet: Sheet,
    handle: SheetHandle,
    window: &mut Window,
    cx: &mut App,
    build: impl FnOnce(&SheetHandle, &mut Window, &mut Context<V>) -> V + 'static,
) -> Task<Result<(), SheetError>> {
    use futures_channel::oneshot;
    use gpui::{Bounds, WindowBounds, WindowKind, WindowOptions, px, size};

    // The height follows the content once it has laid out.
    let height = sheet.height.unwrap_or(px(160.));
    let options = WindowOptions {
        kind: WindowKind::Dialog,
        titlebar: None,
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(sheet.width, height),
            cx,
        ))),
        ..WindowOptions::default()
    };
    let held = handle.clone();
    let framed = sheet.clone();
    // Attached to the window that asked, which need not be the app's main window.
    #[cfg(target_os = "macos")]
    let parent = crate::platform::macos::appkit::gpui_window(window);
    #[cfg(target_os = "macos")]
    gpui_macos::set_next_sheet_parent(objc2::rc::Retained::as_ptr(&parent) as *mut _);
    let opened = cx.open_window(options, move |window, cx| {
        // Known before the first frame, which publishes the safe area.
        #[cfg(target_os = "ios")]
        SHEET_WINDOWS.with_borrow_mut(|windows| {
            windows.insert(window.window_handle().window_id());
        });
        let content = cx.new(|cx| build(&held, window, cx));
        cx.new(|cx| crate::platform::apple::sheet_frame::SheetRoot::new(framed, held, content, cx))
    });
    #[cfg(target_os = "macos")]
    {
        // Cleared in case the window failed before taking it.
        gpui_macos::set_next_sheet_parent(std::ptr::null_mut());
        drop(parent);
    }
    let opened = match opened {
        Ok(opened) => opened,
        Err(_) => return Task::ready(Err(SheetError::Failed)),
    };
    let sheet_window: AnyWindowHandle = opened.into();
    handle.mount(Mount {
        window: sheet_window,
        close: Rc::new(|window, _| window.remove_window()),
        changed: None,
    });
    #[cfg(target_os = "ios")]
    crate::platform::ios::sheet::present(window, sheet_window, &sheet, &handle, cx);

    let (sender, receiver) = oneshot::channel::<()>();
    let sender = Rc::new(RefCell::new(Some(sender)));
    let subscription = Rc::new(RefCell::new(None));
    let held = subscription.clone();
    let id = sheet_window.window_id();
    *subscription.borrow_mut() = Some(cx.on_window_closed(move |cx, closed| {
        if closed != id {
            return;
        }
        #[cfg(target_os = "ios")]
        {
            SHEET_WINDOWS.with_borrow_mut(|windows| {
                windows.remove(&closed);
            });
            // The pushed pages' windows go with the sheet.
            let pages = handle.truncate_pages(0);
            cx.defer(move |cx| {
                for window in pages.into_iter().filter_map(|entry| entry.window) {
                    crate::platform::ios::sheet::mark_window_closed(window, cx);
                }
            });
        }
        handle.closed();
        sheet.fire_dismissed(cx);
        if let Some(sender) = sender.borrow_mut().take() {
            let _ = sender.send(());
        }
        // Dropped after this callback returns: it no longer needs to hear closes.
        let held = held.clone();
        cx.defer(move |_| drop(held.borrow_mut().take()));
    }));
    cx.spawn(async move |_| receiver.await.map_err(|_| SheetError::Failed))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_chrome_starts_from_the_builder() {
        let sheet = sheet()
            .title("New Expense")
            .cancel("Cancel")
            .primary("Add")
            .primary_enabled(false);
        assert!(sheet.has_chrome());
        let handle = SheetHandle::new(&sheet);
        let chrome = handle.chrome();
        assert_eq!(chrome.title.as_deref(), Some("New Expense"));
        assert_eq!(chrome.cancel.as_deref(), Some("Cancel"));
        assert_eq!(chrome.primary.as_deref(), Some("Add"));
        assert!(!chrome.primary_enabled);
        assert!(!chrome.has_edits);
        assert!(handle.closes_freely());
        assert!(!super::sheet().has_chrome());
    }

    #[test]
    fn done_can_sit_trailing_and_done_alone_leads() {
        let chrome = SheetHandle::new(&sheet().done_trailing("Done")).chrome();
        assert_eq!(chrome.cancel.as_deref(), Some("Done"));
        assert!(chrome.cancel_done && chrome.done_trailing);
        let chrome = SheetHandle::new(&sheet().done_trailing("Done").done("Done")).chrome();
        assert!(chrome.cancel_done && !chrome.done_trailing);
    }

    #[test]
    fn a_page_keeps_its_own_close_and_action() {
        let page = sheet_page("Choose")
            .cancel("Close")
            .primary("Next", |_, _| {})
            .primary_enabled(false);
        assert_eq!(page.cancel.as_deref(), Some("Close"));
        assert!(!page.cancel_done);
        assert_eq!(page.primary.as_deref(), Some("Next"));
        assert!(page.on_primary.is_some() && !page.primary_enabled);
        assert!(sheet_page("Plain").primary_enabled);
    }

    #[test]
    fn a_page_can_put_done_last_and_refuse_to_pop() {
        let page = sheet_page("Day Closed")
            .done_trailing("Done")
            .can_pop(false);
        assert!(page.cancel_done && page.done_trailing && !page.can_pop);
        let page = sheet_page("Review").done_trailing("Done").done("Done");
        assert!(page.cancel_done && !page.done_trailing && page.can_pop);
    }

    #[test]
    fn back_only_pops_a_page_that_allows_it() {
        let handle = SheetHandle::new(&sheet());
        assert!(!handle.can_go_back(), "nothing pushed");
        let push = |page: SheetPage| {
            handle.0.pages.borrow_mut().push(PageEntry {
                page,
                view: None,
                #[cfg(target_os = "ios")]
                window: None,
            })
        };
        push(sheet_page("Review"));
        assert!(handle.can_go_back());
        push(sheet_page("Day Closed").can_pop(false));
        assert!(!handle.can_go_back());
    }

    #[test]
    fn edits_stop_gestures_which_are_heard_only_with_a_handler() {
        let handle = SheetHandle::new(&sheet());
        handle.0.chrome.borrow_mut().has_edits = true;
        assert!(!handle.closes_freely());
        assert!(
            !handle.hears_dismissal(),
            "nothing to ask, so nothing to hear"
        );
        *handle.0.on_attempt.borrow_mut() = Some(Rc::new(|_, _| {}));
        assert!(handle.hears_dismissal());

        let fixed = SheetHandle::new(&sheet().dismissible(false));
        assert!(!fixed.closes_freely());
        assert!(!fixed.hears_dismissal());
    }

    #[test]
    fn a_closing_sheet_takes_no_more_presses() {
        let handle = SheetHandle::new(&sheet().primary("Save"));
        assert!(!handle.is_closing());
        handle.closed();
        assert!(handle.is_closing());
        assert!(handle.same(&handle.clone()));
        assert!(!handle.same(&SheetHandle::new(&sheet())));
    }

    #[test]
    fn a_dialog_keeps_the_sheet_defaults() {
        let dialog = dialog().title("Edit Class");
        assert_eq!(dialog.style, SheetStyle::Dialog);
        assert!(dialog.dismissible);
        assert_eq!(dialog.detents, vec![Detent::Large]);
        assert!(!dialog.shows_grabber());
        assert!(
            sheet()
                .detents([Detent::Medium, Detent::Large])
                .shows_grabber()
        );
    }

    #[test]
    fn on_dismiss_runs_at_most_once_across_clones() {
        let sheet = sheet().on_dismiss(|_| {});
        let copy = sheet.clone();
        let taken = sheet.on_dismiss.as_ref().unwrap().borrow_mut().take();
        assert!(taken.is_some());
        assert!(copy.on_dismiss.unwrap().borrow_mut().take().is_none());
    }
}
