//! The hosted half of the realizer: one XAML island per slot.
//!
//! Each slot's clip container is a `DesktopWindowXamlSource` island, a child window of GPUI's,
//! sized to the slot's visible part. Its root is a `Canvas` holding the control at the slot's offset,
//! so a control scrolled half out of view is cut where GPUI cuts it. Islands are stacked in paint
//! order with `SetWindowPos`, and Tab walks them in paint order and back to GPUI.
//!
//! An island costs a child window, a content island and a XAML root, so creating one takes a few
//! milliseconds; nothing about it costs anything per frame unless a prop or frame changed.

use std::any::Any;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::hash::Hash;
use std::rc::{Rc, Weak};

use ::windows::Win32::Foundation::HWND;
use ::windows::Win32::UI::Input::KeyboardAndMouse::{
    GetFocus, GetKeyState, SetFocus, VIRTUAL_KEY, VK_CONTROL, VK_ESCAPE, VK_MENU, VK_RETURN,
    VK_SHIFT, VK_TAB,
};
use ::windows::Win32::UI::WindowsAndMessaging::{
    GA_ROOT, GetAncestor, IsChild, MSG, WM_CHAR, WM_KEYDOWN, WM_KEYUP,
};
use gpui::{App, AsyncWindowContext, Bounds, FocusHandle, Pixels, Point, Style, Window, px, size};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use winui::bindings::{
    Canvas, E_FAIL, FlyoutBase, FlyoutShowMode, FlyoutShowOptions, FrameworkElement, Grid, Panel,
    Point as Point_, Size as XamlSize, UIElement, XamlSourceFocusNavigationReason,
};
use winui::windows_core::{EventRevoker, Interface, Result};

use crate::core::host::{Dispatch, Edge, Host, Read, Surface};
use crate::core::theme::{Appearance, Theme};
use crate::core::value::{Layer, NativeValue, ValueKind, hash_of};
use crate::platform::windows::focus::{Direction, FocusRing, PANE, Stop, TERMINUS, walk_stops};
use crate::platform::windows::geometry::{PhysicalRect, sane_scale, to_physical};
use crate::platform::windows::xaml::{contain, element_theme, report};
use crate::platform::windows::{runtime, sidebar, theme, window};

pub(crate) type WinHost = Host<IslandSurface>;
pub(crate) type Slot<'a> = crate::core::element::Slot<'a, WinHost>;

/// A platform callback hands the value it read to its slot's handler, deferred a turn: XAML raises
/// events while GPUI may hold its `App` borrow, during a property write in paint for one.
#[derive(Clone)]
pub(crate) struct Events {
    dispatch: Weak<Dispatch<dyn Any>>,
    cx: AsyncWindowContext,
}

impl Events {
    /// Whether a handler was there to take it.
    pub(crate) fn fire(&self, tag: u64, value: &dyn Any) -> bool {
        let Some(dispatch) = self.dispatch.upgrade() else {
            return false;
        };
        let Some((read, handler)) = dispatch.route(tag) else {
            return false;
        };
        let value = read(value);
        defer(&self.cx, move |window, cx| handler(value, window, cx));
        true
    }
}

pub(crate) fn defer(cx: &AsyncWindowContext, run: impl FnOnce(&mut Window, &mut App) + 'static) {
    cx.spawn(async move |cx| {
        let _ = cx.update(run);
    })
    .detach();
}

/// A reader that hands on a value of type `T` the callback already read.
pub(crate) fn pass<T: Clone + 'static>() -> Read<dyn Any> {
    Rc::new(|sender: &dyn Any| match sender.downcast_ref::<T>() {
        Some(value) => Box::new(value.clone()),
        None => Box::new(()),
    })
}

pub struct IslandNode {
    id: u64,
    island: RefCell<Option<winui::Island>>,
    root: Canvas,
    root_element: FrameworkElement,
    frame: Cell<Bounds<Pixels>>,
    placed: Cell<Option<PhysicalRect>>,
    hidden: Cell<bool>,
}

impl IslandNode {
    fn with<R>(&self, run: impl FnOnce(&winui::Island) -> R) -> Option<R> {
        self.island.borrow().as_ref().map(run)
    }

    fn place(&self, scale: f32) {
        let rect = to_physical(self.frame.get(), scale);
        if self.placed.replace(Some(rect)) == Some(rect) {
            return;
        }
        if let Some(result) = self.with(|island| island.move_and_resize(win32_rect(rect))) {
            report("island.move_and_resize", result.map_err(Into::into));
        }
    }

    fn navigate(&self, direction: Direction) -> bool {
        let reason = match direction {
            Direction::Forward => XamlSourceFocusNavigationReason::First,
            Direction::Backward => XamlSourceFocusNavigationReason::Last,
        };
        self.with(|island| island.navigate_focus(reason, None).unwrap_or(false))
            .unwrap_or(false)
    }
}

pub struct ElementNode {
    element: UIElement,
    framework: FrameworkElement,
    island: Cell<u64>,
}

/// A GPUI-drawn control the keyboard stops at, between the islands painted around it.
#[derive(Clone)]
pub(crate) struct Card {
    after: u64,
    focus: FocusHandle,
    keyboard: Rc<Cell<bool>>,
}

#[derive(Clone)]
pub enum Node {
    Layer(Layer),
    Terminus,
    Island(Rc<IslandNode>),
    Element(Rc<ElementNode>),
    /// What a slot holds when its control could not be made.
    Inert,
}

impl Node {
    /// Its place in the Tab ring: the island it is in.
    fn ring_id(&self) -> Option<u64> {
        match self {
            Node::Terminus => Some(TERMINUS),
            Node::Island(island) => Some(island.id),
            Node::Element(element) => Some(element.island.get()),
            _ => None,
        }
    }
}

/// The surface's state, shared with the island callbacks that move focus.
pub(crate) struct Shared {
    hwnd: isize,
    islands: RefCell<HashMap<u64, Rc<IslandNode>>>,
    ring: RefCell<FocusRing>,
    cards: RefCell<Vec<Card>>,
    next_id: Cell<u64>,
    scale: Cell<f32>,
    appearance: Cell<Option<Appearance>>,
    gpui_focused: Cell<bool>,
    measuring: RefCell<Option<Measuring>>,
    anchor: RefCell<Option<Measuring>>,
    /// The window below its title bar, where an overlay goes.
    content: Cell<Bounds<Pixels>>,
    overlays: RefCell<Vec<Rc<Overlay>>>,
    cx: AsyncWindowContext,
    this: Weak<Shared>,
}

/// An island over the whole content, above every other, for a dialog that needs a XAML root of
/// the window's size. It closes with its dialog, or with the window.
pub(crate) struct Overlay {
    island: RefCell<Option<winui::Island>>,
    pub(crate) root: FrameworkElement,
    placed: Cell<Option<PhysicalRect>>,
    on_teardown: RefCell<Option<Box<dyn FnOnce()>>>,
    on_key: RefCell<Option<Rc<dyn Fn(VIRTUAL_KEY)>>>,
}

impl Overlay {
    /// Escape and Return pressed while the keyboard is outside the overlay, which keeps them from
    /// the window behind it.
    pub(crate) fn on_key(&self, run: impl Fn(VIRTUAL_KEY) + 'static) {
        *self.on_key.borrow_mut() = Some(Rc::new(run));
    }

    fn holds(&self, hwnd: HWND) -> bool {
        self.island.borrow().as_ref().is_some_and(|island| {
            let own = HWND(island.hwnd());
            // SAFETY: IsChild only reads the window tree; a stale handle answers false.
            own == hwnd || unsafe { IsChild(own, hwnd) }.as_bool()
        })
    }

    fn place(&self, content: Bounds<Pixels>, scale: f32) {
        let rect = to_physical(content, scale);
        if self.placed.replace(Some(rect)) == Some(rect) {
            return;
        }
        if let Some(island) = self.island.borrow().as_ref() {
            report(
                "overlay.move_and_resize",
                island.move_and_resize(win32_rect(rect)).map_err(Into::into),
            );
        }
    }

    /// Moves the keyboard into the overlay, so its dialog sees Escape, Return and Tab.
    pub(crate) fn take_focus(&self) {
        if let Some(island) = self.island.borrow().as_ref() {
            if island.has_focus().unwrap_or(false) {
                return;
            }
            // SAFETY: a focus call on the overlay's own child window, on its UI thread.
            unsafe {
                let _ = SetFocus(Some(HWND(island.hwnd())));
            }
            let moved = island.navigate_focus(XamlSourceFocusNavigationReason::Programmatic, None);
            report("overlay.focus", moved.map(|_| ()).map_err(Into::into));
        }
    }

    /// Runs as the window is destroyed with the overlay still open.
    pub(crate) fn on_teardown(&self, run: impl FnOnce() + 'static) {
        *self.on_teardown.borrow_mut() = Some(Box::new(run));
    }

    fn close(&self) {
        if let Some(island) = self.island.try_borrow_mut().ok().and_then(|mut i| i.take()) {
            report("overlay.close", island.close().map_err(Into::into));
        }
    }
}

struct Measuring {
    island: winui::Island,
    root: Canvas,
    /// XAML applies templates only once the island's content is loaded, a tick after it is shown.
    loaded: Rc<Cell<bool>>,
    _loaded: Option<EventRevoker>,
}

thread_local! {
    static SURFACES: RefCell<HashMap<isize, Weak<Shared>>> = RefCell::new(HashMap::new());
}

impl Shared {
    pub(crate) fn hwnd(&self) -> HWND {
        HWND(self.hwnd as *mut _)
    }

    fn island(&self, id: u64) -> Option<Rc<IslandNode>> {
        self.islands.borrow().get(&id).cloned()
    }

    /// Moves keyboard focus from island `from` on in `direction`; says whether a stop took it.
    pub(crate) fn move_focus(&self, from: u64, direction: Direction) -> bool {
        self.step_focus(Stop::Island(from), direction).is_some()
    }

    /// Moves keyboard focus from `from` to the next stop in `direction` that takes it, or to GPUI.
    /// Answers the stop that took it.
    pub(crate) fn step_focus(&self, from: Stop, direction: Direction) -> Option<Stop> {
        let pane = || sidebar::enter(self.hwnd, direction);
        match (from, direction) {
            (Stop::Island(TERMINUS), Direction::Forward) if pane() => {
                return Some(Stop::Island(PANE));
            }
            (Stop::Island(PANE), Direction::Backward) => {
                self.focus_gpui();
                return None;
            }
            _ => {}
        }
        let start = match from {
            Stop::Island(PANE) => Stop::Island(TERMINUS),
            other => other,
        };
        // Copies: moving focus raises XAML events that may retire an island and edit the ring.
        let ring = self.ring.borrow().clone();
        let cards = self.cards.borrow().clone();
        let accepts = |stop| match stop {
            Stop::Island(id) => self
                .island(id)
                .is_some_and(|island| !island.hidden.get() && island.navigate(direction)),
            Stop::Card(index) => cards.get(index).is_some_and(|card| self.focus_card(card)),
        };
        let after: Vec<u64> = cards.iter().map(|card| card.after).collect();
        let target = match ring.stops(&after) {
            Some(stops) => walk_stops(&stops, start, direction, accepts),
            None => {
                let from = match start {
                    Stop::Island(id) => id,
                    Stop::Card(index) => after.get(index).copied().unwrap_or(TERMINUS),
                };
                ring.walk(from, direction, |id| accepts(Stop::Island(id)))
                    .map(Stop::Island)
            }
        };
        match target {
            Some(Stop::Island(TERMINUS)) | None => {
                if direction == Direction::Backward && from != Stop::Island(PANE) && pane() {
                    return Some(Stop::Island(PANE));
                }
                self.focus_gpui();
                None
            }
            stop => stop,
        }
    }

    /// GPUI takes the keyboard and, a turn later, the card its focus.
    fn focus_card(&self, card: &Card) -> bool {
        card.keyboard.set(true);
        self.gpui_focused.set(true);
        self.focus_gpui();
        let focus = card.focus.clone();
        defer(&self.cx, move |window, cx| {
            window.focus(&focus, cx);
            window.refresh();
        });
        true
    }

    /// Adds a card painted now, after whichever island was painted last.
    pub(crate) fn add_card(
        &self,
        after: Option<u64>,
        focus: FocusHandle,
        keyboard: Rc<Cell<bool>>,
    ) -> usize {
        let mut cards = self.cards.borrow_mut();
        cards.push(Card {
            after: after.unwrap_or(TERMINUS),
            focus,
            keyboard,
        });
        cards.len() - 1
    }

    pub(crate) fn focus_gpui(&self) {
        crate::platform::windows::menus::left_text();
        let hwnd = self.hwnd();
        // SAFETY: plain focus calls on GPUI's own top-level window, on its UI thread.
        unsafe {
            if GetFocus() != hwnd {
                let _ = SetFocus(Some(hwnd));
            }
        }
    }

    /// Closes every island, the spare ones too; a slot's node stays, holding nothing.
    fn close_islands(&self) {
        let islands: Vec<_> = match self.islands.try_borrow_mut() {
            Ok(mut islands) => islands.drain().map(|(_, island)| island).collect(),
            Err(_) => return log::warn!("native-gpui: islands busy at teardown"),
        };
        for island in islands {
            if let Some(island) = island
                .island
                .try_borrow_mut()
                .ok()
                .and_then(|mut i| i.take())
            {
                report("island.close", island.close().map_err(Into::into));
            }
        }
        for spare in [&self.measuring, &self.anchor] {
            if let Some(spare) = spare.try_borrow_mut().ok().and_then(|mut s| s.take()) {
                report("spare.close", spare.island.close().map_err(Into::into));
            }
        }
        let overlays = match self.overlays.try_borrow_mut() {
            Ok(mut overlays) => std::mem::take(&mut *overlays),
            Err(_) => Vec::new(),
        };
        for overlay in overlays {
            let teardown = overlay
                .on_teardown
                .try_borrow_mut()
                .ok()
                .and_then(|mut t| t.take());
            if let Some(run) = teardown {
                contain("overlay teardown", run);
            }
            overlay.close();
        }
    }

    /// Opens an overlay over the content with `root` as its XAML content, above every island.
    pub(crate) fn open_overlay(&self) -> Result<Rc<Overlay>> {
        let island = winui::Island::new(self.hwnd as winui::HWND)?;
        let grid = Grid::new()?;
        let root: FrameworkElement = grid.cast()?;
        if let Some(appearance) = self.appearance.get() {
            root.SetRequestedTheme(element_theme(appearance))?;
        }
        island.set_content(&grid)?;
        island.bring_to_top()?;
        island.show()?;
        let overlay = Rc::new(Overlay {
            island: RefCell::new(Some(island)),
            root,
            placed: Cell::new(None),
            on_teardown: RefCell::new(None),
            on_key: RefCell::new(None),
        });
        overlay.place(self.content.get(), self.scale.get());
        self.overlays.borrow_mut().push(overlay.clone());
        defer(&self.cx, |window, _| window.refresh());
        Ok(overlay)
    }

    /// Closes `overlay` and gives the keyboard back to GPUI.
    pub(crate) fn close_overlay(&self, overlay: &Rc<Overlay>) {
        if let Ok(mut overlays) = self.overlays.try_borrow_mut() {
            overlays.retain(|open| !Rc::ptr_eq(open, overlay));
        }
        overlay.close();
        if self.overlays.borrow().is_empty() {
            self.focus_gpui();
        }
        defer(&self.cx, |window, _| window.refresh());
    }

    /// Once per frame from `native_root`: where the content is, which overlays cover.
    pub(crate) fn set_content(&self, content: Bounds<Pixels>) {
        self.content.set(content);
        let scale = self.scale.get();
        for overlay in self.overlays.borrow().iter() {
            overlay.place(content, scale);
        }
    }

    pub(crate) fn has_overlay(&self) -> bool {
        !self.overlays.borrow().is_empty()
    }

    pub(crate) fn appearance(&self) -> Option<Appearance> {
        self.appearance.get()
    }

    fn new_island(&self, frame: Bounds<Pixels>) -> Result<Rc<IslandNode>> {
        let id = self.next_id.get();
        self.next_id.set(id + 1);
        let mut island = winui::Island::new(self.hwnd as winui::HWND)?;
        let root = Canvas::new()?;
        let root_element: FrameworkElement = root.cast()?;
        if let Some(appearance) = self.appearance.get() {
            root_element.SetRequestedTheme(element_theme(appearance))?;
        }
        island.set_content(&root)?;
        let shared = self.this.clone();
        island.on_take_focus_requested(move |reason| {
            contain("surface.on_take_focus_requested", || {
                let Some(shared) = shared.upgrade() else {
                    return;
                };
                let direction = match reason {
                    XamlSourceFocusNavigationReason::Last => Direction::Backward,
                    _ => Direction::Forward,
                };
                shared.move_focus(id, direction);
            })
        })?;
        let node = Rc::new(IslandNode {
            id,
            island: RefCell::new(Some(island)),
            root,
            root_element,
            frame: Cell::new(frame),
            placed: Cell::new(None),
            hidden: Cell::new(true),
        });
        node.place(self.scale.get());
        // `Host` shows nothing it never hid, so a slot that starts visible is shown here.
        let visible = !frame.is_empty();
        if let Some(island) = node.island.borrow().as_ref() {
            if visible {
                island.show()?
            } else {
                island.hide()?
            }
        }
        node.hidden.set(!visible);
        self.islands.borrow_mut().insert(id, node.clone());
        Ok(node)
    }

    /// An island of the surface's own, made on first use: for measuring, or to anchor a context
    /// menu at a point GPUI chose. XAML lays out only what an island shows, so the measuring
    /// island is shown: one transparent pixel in the corner, under every other island. Once its
    /// content has loaded the window draws again, measuring what it could only estimate before.
    fn spare(&self, slot: &RefCell<Option<Measuring>>) -> Option<Canvas> {
        if let Some(spare) = slot.borrow().as_ref() {
            return Some(spare.root.clone());
        }
        let measuring = std::ptr::eq(slot, &self.measuring);
        let made = (|| -> Result<Measuring> {
            let island = winui::Island::new(self.hwnd as winui::HWND)?;
            let root = Canvas::new()?;
            let framework = root.cast::<FrameworkElement>()?;
            if let Some(appearance) = self.appearance.get() {
                framework.SetRequestedTheme(element_theme(appearance))?;
            }
            let loaded = Rc::new(Cell::new(false));
            let revoker = if measuring {
                let (flag, cx) = (loaded.clone(), self.cx.clone());
                Some(framework.Loaded(move |_, _| {
                    contain("surface.Loaded", || {
                        if !flag.replace(true) {
                            defer(&cx, |window, _| window.refresh());
                        }
                    })
                })?)
            } else {
                None
            };
            island.set_content(&root)?;
            if measuring {
                island.move_and_resize(winui::RECT {
                    left: 0,
                    top: 0,
                    right: 1,
                    bottom: 1,
                })?;
                island.send_to_bottom()?;
                island.show()?;
            } else {
                island.hide()?;
            }
            Ok(Measuring {
                island,
                root,
                loaded,
                _loaded: revoker,
            })
        })();
        match made {
            Ok(spare) => {
                let root = spare.root.clone();
                *slot.borrow_mut() = Some(spare);
                Some(root)
            }
            Err(error) => {
                report("spare island", Err(error));
                None
            }
        }
    }

    /// Whether measuring gives XAML's answer yet; starts the measuring island the first time.
    fn can_measure(&self) -> bool {
        self.spare(&self.measuring).is_some()
            && self
                .measuring
                .borrow()
                .as_ref()
                .is_some_and(|spare| spare.loaded.get())
    }

    fn measuring_root(&self) -> Option<Canvas> {
        self.spare(&self.measuring)
    }

    /// Opens `flyout` at `at`, in GPUI's window coordinates, from a one-pixel island placed there.
    pub(crate) fn show_at(&self, at: Point<Pixels>, flyout: &FlyoutBase) -> Result<()> {
        let root = self
            .spare(&self.anchor)
            .ok_or_else(|| winui::windows_core::Error::from_hresult(E_FAIL))?;
        let rect = to_physical(Bounds::new(at, size(px(1.), px(1.))), self.scale.get());
        if let Some(anchor) = self.anchor.borrow().as_ref() {
            anchor.island.move_and_resize(win32_rect(rect))?;
            anchor.island.bring_to_top()?;
            anchor.island.show()?;
        }
        let options = FlyoutShowOptions::new()?;
        options.SetPosition(Some(Point_ { x: 0., y: 0. }))?;
        options.SetShowMode(FlyoutShowMode::Standard)?;
        flyout.ShowAtWithOptions(&root, &options)
    }

    pub(crate) fn hide_anchor(&self) {
        if let Some(anchor) = self.anchor.borrow().as_ref() {
            report("anchor.hide", anchor.island.hide().map_err(Into::into));
        }
    }

    /// The control's desired size in effective pixels, laid out in a hidden island so its template
    /// and theme resources apply.
    fn measure(&self, element: &UIElement) -> Option<(f32, f32)> {
        let root = self.measuring_root()?;
        let children = root.cast::<Panel>().ok()?.Children().ok()?;
        children.Append(element).ok()?;
        let unbounded = XamlSize {
            width: f32::INFINITY,
            height: f32::INFINITY,
        };
        // Items controls realize their items over several passes, sized by estimate until then.
        let size = root
            .cast::<UIElement>()
            .and_then(|root| {
                let mut size = None;
                for _ in 0..4 {
                    root.UpdateLayout()?;
                    element.Measure(unbounded)?;
                    let now = element.DesiredSize()?;
                    if size.replace(now) == Some(now) {
                        break;
                    }
                }
                Ok(size.unwrap_or_default())
            })
            .ok();
        report("measure.clear", children.Clear());
        let size = size?;
        // Every hosted control has an extent; an empty one means XAML did not lay it out yet.
        (size.width.is_finite() && size.height.is_finite() && size.width >= 1. && size.height >= 1.)
            .then_some((size.width, size.height))
    }

    fn sync_theme(&self, appearance: Appearance) {
        if self.appearance.replace(Some(appearance)) == Some(appearance) {
            return;
        }
        let theme = element_theme(appearance);
        let islands: Vec<_> = self.islands.borrow().values().cloned().collect();
        for island in islands {
            report("island.theme", island.root_element.SetRequestedTheme(theme));
        }
        for spare in [&self.measuring, &self.anchor] {
            if let Some(spare) = spare.borrow().as_ref() {
                if let Ok(root) = spare.root.cast::<FrameworkElement>() {
                    report("spare.theme", root.SetRequestedTheme(theme));
                }
            }
        }
        for overlay in self.overlays.borrow().iter() {
            report("overlay.theme", overlay.root.SetRequestedTheme(theme));
        }
        window::apply_caption(self.hwnd(), appearance);
    }

    fn sync_scale(&self, scale: f32) {
        let scale = sane_scale(scale);
        if self.scale.replace(scale) == scale {
            return;
        }
        let islands: Vec<_> = self.islands.borrow().values().cloned().collect();
        for island in islands {
            island.place(scale);
        }
        for overlay in self.overlays.borrow().iter() {
            overlay.place(self.content.get(), scale);
        }
    }
}

pub struct IslandSurface {
    shared: Rc<Shared>,
    events: Events,
    layers: [Node; 2],
    terminus: Node,
}

impl IslandSurface {
    pub(crate) fn shared(&self) -> &Rc<Shared> {
        &self.shared
    }

    pub(crate) fn events(&self) -> &Events {
        &self.events
    }

    pub(crate) fn element(&self, element: UIElement) -> Node {
        match element.cast::<FrameworkElement>() {
            Ok(framework) => Node::Element(Rc::new(ElementNode {
                element,
                framework,
                island: Cell::new(TERMINUS),
            })),
            Err(error) => {
                report("element.cast", Err(error));
                Node::Inert
            }
        }
    }

    /// Once per frame from `native_root`: follow the theme, the display scale and GPUI's focus.
    pub(crate) fn sync(&self, window: &Window, cx: &App) {
        self.shared.sync_theme(Theme::global(cx).appearance);
        self.shared.sync_scale(window.scale_factor());
        self.shared.gpui_focused.set(window.focused(cx).is_some());
        self.shared.cards.borrow_mut().clear();
    }
}

pub(crate) fn win32_rect(rect: PhysicalRect) -> winui::RECT {
    winui::RECT {
        left: rect.x,
        top: rect.y,
        right: rect.x + rect.width,
        bottom: rect.y + rect.height,
    }
}

/// Whether `key` is down for the message being handled; it reads this thread's keyboard state.
pub(crate) fn key_held(key: VIRTUAL_KEY) -> bool {
    // SAFETY: GetKeyState takes any key code and only reads this thread's keyboard state.
    unsafe { GetKeyState(i32::from(key.0)) < 0 }
}

pub(crate) fn gpui_hwnd(window: &Window) -> isize {
    match HasWindowHandle::window_handle(window).map(|handle| handle.as_raw()) {
        Ok(RawWindowHandle::Win32(handle)) => handle.hwnd.get(),
        _ => 0,
    }
}

impl Surface for IslandSurface {
    type View = Node;
    type Sender = dyn Any;

    fn new(window: &mut Window, cx: &mut App, dispatch: Rc<Dispatch<dyn Any>>) -> Self {
        runtime::ensure(cx);
        let hwnd = gpui_hwnd(window);
        let shared = Rc::new_cyclic(|this| Shared {
            hwnd,
            islands: RefCell::new(HashMap::new()),
            ring: RefCell::new(FocusRing::default()),
            cards: RefCell::new(Vec::new()),
            next_id: Cell::new(TERMINUS + 1),
            scale: Cell::new(sane_scale(window.scale_factor())),
            appearance: Cell::new(Some(Theme::global(cx).appearance)),
            gpui_focused: Cell::new(false),
            measuring: RefCell::new(None),
            anchor: RefCell::new(None),
            content: Cell::new(Bounds::new(Point::default(), window.viewport_size())),
            overlays: RefCell::new(Vec::new()),
            cx: window.to_async(cx),
            this: this.clone(),
        });
        window::apply_frame(shared.hwnd(), Theme::global(cx).appearance);
        window
            .observe_window_appearance(|window, cx| theme::follow(window, cx))
            .detach();
        SURFACES.with_borrow_mut(|surfaces| {
            surfaces.retain(|_, surface| surface.strong_count() > 0);
            surfaces.insert(hwnd, Rc::downgrade(&shared));
        });
        let closing = Rc::downgrade(&shared);
        window::on_destroy(hwnd, move || {
            if let Some(shared) = closing.upgrade() {
                shared.close_islands();
            }
        });
        Self {
            shared,
            events: Events {
                dispatch: Rc::downgrade(&dispatch),
                cx: window.to_async(cx),
            },
            layers: [Node::Layer(Layer::Above), Node::Layer(Layer::Below)],
            terminus: Node::Terminus,
        }
    }

    /// Closing an island moves focus and activation, which Windows reports at once; GPUI is mid
    /// update here, so the islands close a turn later, or at `WM_DESTROY` if that comes first.
    fn release(&self) {
        SURFACES.with_borrow_mut(|surfaces| surfaces.remove(&self.shared.hwnd));
        let shared = self.shared.clone();
        self.shared
            .cx
            .foreground_executor()
            .spawn(async move { shared.close_islands() })
            .detach();
    }

    fn reader(_: ValueKind) -> Read<dyn Any> {
        thread_local! {
            static READ: Read<dyn Any> = pass::<NativeValue>();
        }
        READ.with(Rc::clone)
    }

    fn layer(&self, layer: Layer) -> &Node {
        match layer {
            Layer::Above => &self.layers[0],
            Layer::Below => &self.layers[1],
        }
    }

    fn terminus(&self) -> &Node {
        &self.terminus
    }

    fn clip(&self, frame: Bounds<Pixels>) -> Node {
        match self.shared.new_island(frame) {
            Ok(island) => Node::Island(island),
            Err(error) => {
                report("island.new", Err(error));
                Node::Inert
            }
        }
    }

    fn same(a: &Node, b: &Node) -> bool {
        match (a, b) {
            (Node::Layer(a), Node::Layer(b)) => a == b,
            (Node::Terminus, Node::Terminus) => true,
            (Node::Island(a), Node::Island(b)) => Rc::ptr_eq(a, b),
            (Node::Element(a), Node::Element(b)) => Rc::ptr_eq(a, b),
            _ => false,
        }
    }

    fn add(&self, parent: &Node, child: &Node) {
        match (parent, child) {
            (Node::Island(island), Node::Element(element)) => {
                element.island.set(island.id);
                let appended = island
                    .root
                    .cast::<Panel>()
                    .and_then(|panel| panel.Children())
                    .and_then(|children| children.Append(&element.element));
                report("island.add", appended);
            }
            (Node::Layer(layer), Node::Island(island)) => {
                let result = island.with(|island| match layer {
                    Layer::Above => island.bring_to_top(),
                    Layer::Below => island.send_to_bottom(),
                });
                if let Some(result) = result {
                    report("island.stack", result.map_err(Into::into));
                }
            }
            _ => {}
        }
    }

    fn insert(&self, parent: &Node, child: &Node, edge: Edge, sibling: Option<&Node>) {
        let Node::Island(child) = child else {
            return;
        };
        let guard = child.island.borrow();
        let Some(island) = guard.as_ref() else {
            return;
        };
        let other = match sibling {
            Some(Node::Island(other)) => Some(other.island.borrow()),
            _ => None,
        };
        let result = match (other.as_ref().and_then(|other| other.as_ref()), edge) {
            (Some(other), Edge::Above) => island.move_above(other),
            (Some(other), Edge::Below) => island.move_below(other),
            (None, edge) => {
                let top = matches!((parent, edge), (Node::Layer(Layer::Above), Edge::Above));
                if top {
                    island.bring_to_top()
                } else {
                    island.send_to_bottom()
                }
            }
        };
        report("island.insert", result.map_err(Into::into));
    }

    fn remove(&self, view: &Node) {
        let Node::Island(island) = view else {
            return;
        };
        self.shared.islands.borrow_mut().remove(&island.id);
        self.shared.ring.borrow_mut().forget(island.id);
        if let Some(island) = island.island.borrow_mut().take() {
            report("island.close", island.close().map_err(Into::into));
        }
    }

    fn set_frame(&self, view: &Node, frame: Bounds<Pixels>) {
        match view {
            Node::Island(island) => {
                island.frame.set(frame);
                island.place(self.shared.scale.get());
            }
            Node::Element(element) => {
                let result = (|| -> Result<()> {
                    Canvas::SetLeft(&element.element, f64::from(f32::from(frame.origin.x)))?;
                    Canvas::SetTop(&element.element, f64::from(f32::from(frame.origin.y)))?;
                    element
                        .framework
                        .SetWidth(f64::from(f32::from(frame.size.width).max(0.)))?;
                    element
                        .framework
                        .SetHeight(f64::from(f32::from(frame.size.height).max(0.)))
                })();
                report("element.frame", result);
            }
            _ => {}
        }
    }

    fn set_hidden(&self, view: &Node, hidden: bool) {
        let Node::Island(island) = view else {
            return;
        };
        island.hidden.set(hidden);
        let result = island.with(|island| if hidden { island.hide() } else { island.show() });
        if let Some(result) = result {
            report("island.visibility", result.map_err(Into::into));
        }
    }

    fn set_alpha(&self, view: &Node, alpha: f32) {
        if let Node::Island(island) = view {
            let opacity = f64::from(alpha.clamp(0., 1.));
            let result = island
                .root
                .cast::<UIElement>()
                .and_then(|root| root.SetOpacity(opacity));
            report("island.opacity", result);
        }
    }

    fn link_focus(&self, from: &Node, to: Option<&Node>) {
        let Some(from) = from.ring_id() else {
            return;
        };
        self.shared
            .ring
            .borrow_mut()
            .link(from, to.and_then(Node::ring_id));
    }
}

/// Makes the element being painted a Tab stop between the islands painted around it; answers
/// its place among this frame's cards.
pub(crate) fn add_card(
    window: &mut Window,
    cx: &mut App,
    focus: FocusHandle,
    keyboard: Rc<Cell<bool>>,
) -> usize {
    let host = WinHost::get(window, cx);
    let after = host.last_placed(Node::ring_id);
    host.inspect(|surface, _| surface.shared.add_card(after, focus, keyboard))
}

/// The per-window surface, starting WinUI on first use; `None` while the runtime is unavailable.
pub(crate) fn host(window: &mut Window, cx: &mut App) -> Option<WinHost> {
    let host = WinHost::get(window, cx);
    runtime::ready(cx).then_some(host)
}

/// Tab on GPUI's window while GPUI has nothing focused moves into the first island, or with Shift
/// into the last.
pub(crate) fn tab_into_islands(msg: &MSG) -> bool {
    if msg.message != WM_KEYDOWN || msg.wParam.0 != usize::from(VK_TAB.0) {
        return false;
    }
    let hwnd = msg.hwnd.0 as isize;
    let Some(shared) = SURFACES.with_borrow(|surfaces| surfaces.get(&hwnd).and_then(Weak::upgrade))
    else {
        return false;
    };
    let nowhere = shared.ring.borrow().is_empty()
        && shared.cards.borrow().is_empty()
        && !sidebar::has_pane(hwnd);
    if shared.gpui_focused.get() || nowhere {
        return false;
    }
    if key_held(VK_CONTROL) || key_held(VK_MENU) {
        return false;
    }
    let direction = if key_held(VK_SHIFT) {
        Direction::Backward
    } else {
        Direction::Forward
    };
    shared.move_focus(TERMINUS, direction)
}

/// While an overlay is open, the keyboard belongs to it: keys meant for the window behind are
/// held back and the keyboard moves into it; Escape, and Return from outside it, go to its dialog.
pub(crate) fn modal_keys(msg: &MSG) -> bool {
    if !matches!(msg.message, WM_KEYDOWN | WM_KEYUP | WM_CHAR) {
        return false;
    }
    // SAFETY: GetAncestor only reads the window tree; a stale handle yields null.
    let root = unsafe { GetAncestor(msg.hwnd, GA_ROOT) };
    let Some(shared) = surface_for(root.0 as isize) else {
        return false;
    };
    let Some(top) = shared.overlays.borrow().last().cloned() else {
        return false;
    };
    let escape = msg.wParam.0 == usize::from(VK_ESCAPE.0);
    // XAML in an island leaves Escape to the host: ContentDialog would not close on it.
    if top.holds(msg.hwnd) && !escape {
        return false;
    }
    if msg.message == WM_KEYDOWN {
        let key = VIRTUAL_KEY(msg.wParam.0 as u16);
        let on_key = top.on_key.borrow().clone();
        top.take_focus();
        if let Some(on_key) = on_key {
            if key == VK_ESCAPE || key == VK_RETURN {
                on_key(key);
            }
        }
    }
    true
}

pub(crate) fn surface_for(hwnd: isize) -> Option<Rc<Shared>> {
    SURFACES.with_borrow(|surfaces| surfaces.get(&hwnd).and_then(Weak::upgrade))
}

/// A control's fitting size, measured once per type and inputs and cached; `fallback` holds its
/// place while WinUI is unavailable.
pub(crate) fn measured(
    window: &mut Window,
    cx: &mut App,
    class: &'static str,
    inputs: impl Hash,
    fallback: (f32, f32),
    build: impl FnOnce() -> Result<UIElement>,
) -> Style {
    thread_local! {
        static CACHE: RefCell<Fits> = RefCell::new(Fits::default());
        static MISSES: RefCell<HashMap<(&'static str, u64), u8>> = RefCell::new(HashMap::new());
    }
    const RETRIES: u8 = 8;
    let theme = Theme::global(cx);
    let key = (
        class,
        hash_of((
            inputs,
            f32::from(theme.font_size).to_bits(),
            theme.high_contrast,
        )),
    );
    let fitted = CACHE.with_borrow_mut(|cache| cache.get(&key)).or_else(|| {
        let host = host(window, cx)?;
        if MISSES.with_borrow(|misses| misses.get(&key).copied()) >= Some(RETRIES)
            || !host.inspect(|surface, _| surface.shared.can_measure())
        {
            return None;
        }
        let element = build().map_err(|error| report(class, Err(error))).ok()?;
        let Some(size) = host.inspect(|surface, _| surface.shared.measure(&element)) else {
            // A template can land a frame late; measure again next frame, a few times at most.
            MISSES.with_borrow_mut(|misses| {
                if misses.len() >= Fits::CAPACITY {
                    misses.clear();
                }
                *misses.entry(key).or_default() += 1;
            });
            window.refresh();
            return None;
        };
        CACHE.with_borrow_mut(|cache| cache.insert(key, size));
        Some(size)
    });
    let (width, height) = fitted.unwrap_or(fallback);
    Style {
        size: size(px(width.ceil()).into(), px(height.ceil()).into()),
        ..Default::default()
    }
}

/// Measured sizes, the least recently used dropped past [`Fits::CAPACITY`]: a key holds a button's
/// title, so an app that retitles buttons as it runs would otherwise grow it without end.
#[derive(Default)]
struct Fits {
    sizes: HashMap<(&'static str, u64), ((f32, f32), u64)>,
    clock: u64,
}

impl Fits {
    const CAPACITY: usize = 512;

    fn get(&mut self, key: &(&'static str, u64)) -> Option<(f32, f32)> {
        self.clock += 1;
        let clock = self.clock;
        self.sizes.get_mut(key).map(|(size, used)| {
            *used = clock;
            *size
        })
    }

    fn insert(&mut self, key: (&'static str, u64), size: (f32, f32)) {
        if self.sizes.len() >= Self::CAPACITY && !self.sizes.contains_key(&key) {
            let oldest = self
                .sizes
                .iter()
                .min_by_key(|(_, (_, used))| *used)
                .map(|(key, _)| *key);
            if let Some(oldest) = oldest {
                self.sizes.remove(&oldest);
            }
        }
        self.clock += 1;
        self.sizes.insert(key, (size, self.clock));
    }
}
