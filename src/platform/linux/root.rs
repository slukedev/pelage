//! The window's root: decorations, the header bar, the sidebar beside (or over) the content,
//! the system font, and Return for the default button.

use std::cell::RefCell;
use std::rc::Rc;

use gpui::{
    AnyElement, AnyView, App, Bounds, ElementId, Global, InteractiveElement, IntoElement,
    KeyDownEvent, ParentElement, Pixels, SharedString, StatefulInteractiveElement, StyleRefinement,
    Styled, Window, WindowId, div, prelude::FluentBuilder, px,
};

use super::chrome::frame::{self, corners};
use super::chrome::header_bar::{self, Bar};
use super::chrome::sidebar::{self, NativeSidebar};
use super::chrome::undershoot;
use super::controls::button::flat_symbol_button;
use super::controls::keyed;
use super::controls::menu::{Hooks, OpenMenu, Pick, Row, panel};
use super::controls::shape;
use super::feedback;
use super::glyph::Glyph;
use super::menus;
use super::popover::{self, Placement};
use super::style::palette;
use crate::controls::toast::toast_layer;
use crate::core::element::{ComposedElement, composed_element};
use crate::core::value::{NativeHandler, NativeValue};

pub fn native_root(child: impl IntoElement) -> NativeRoot {
    NativeRoot {
        id: "ng-root".into(),
        child: Some(child.into_any_element()),
        title: None,
        subtitle: None,
        start: Vec::new(),
        end: Vec::new(),
        header: true,
    }
}

/// The window and its header bar. The header bar is GNOME's titlebar; on KDE, where KWin draws
/// the title, it shows only what the app puts in it.
pub struct NativeRoot {
    id: ElementId,
    child: Option<AnyElement>,
    title: Option<SharedString>,
    subtitle: Option<SharedString>,
    start: Vec<AnyElement>,
    end: Vec<AnyElement>,
    header: bool,
}

impl NativeRoot {
    /// The window's title, centred in the header bar; with a sidebar beside the content it heads
    /// the sidebar instead, as `AdwNavigationSplitView` does. Linux only; elsewhere set the
    /// window's.
    pub fn title(mut self, title: impl Into<SharedString>) -> Self {
        self.title = Some(title.into());
        self
    }

    /// Under the title; with a sidebar it is the content's own title (the page shown), alone in
    /// the content's header bar. Linux only; ignored elsewhere.
    pub fn subtitle(mut self, subtitle: impl Into<SharedString>) -> Self {
        self.subtitle = Some(subtitle.into());
        self
    }

    /// A control at the header bar's start. Linux only; macOS uses the toolbar.
    pub fn header_start(mut self, element: impl IntoElement) -> Self {
        self.start.push(element.into_any_element());
        self
    }

    /// A control at the content's header bar end, before the primary menu, which moves to the
    /// sidebar's header bar while that shows. Linux only.
    pub fn header_end(mut self, element: impl IntoElement) -> Self {
        self.end.push(element.into_any_element());
        self
    }

    /// Without a header bar the app draws its own; window controls then are its job too.
    pub fn header_bar(mut self, shown: bool) -> Self {
        self.header = shown;
        self
    }
}

struct RootState {
    focus: gpui::FocusHandle,
    title: Option<SharedString>,
    menu: Option<OpenMenu>,
    menu_bounds: Bounds<Pixels>,
    actions: Vec<Box<dyn gpui::Action>>,
}

fn menu_open(state: &mut RootState) -> &mut Option<OpenMenu> {
    &mut state.menu
}

/// Each window's default button, as drawn this frame: the root clears its window's slot before
/// its children render, and an enabled default button fills it as it renders.
struct Defaults<K, H>(Vec<(K, H)>);

impl<K: PartialEq, H: Clone> Defaults<K, H> {
    fn begin_frame(&mut self, window: &K) {
        self.0.retain(|(k, _)| k != window);
    }

    fn register(&mut self, window: K, handler: H) {
        self.begin_frame(&window);
        self.0.push((window, handler));
    }

    fn get(&self, window: &K) -> Option<H> {
        self.0
            .iter()
            .find(|(k, _)| k == window)
            .map(|(_, h)| h.clone())
    }
}

thread_local! {
    static DEFAULTS: RefCell<Defaults<WindowId, NativeHandler>> =
        const { RefCell::new(Defaults(Vec::new())) };
}

pub(crate) fn set_default_action(window: &Window, handler: NativeHandler) {
    let id = window.window_handle().window_id();
    DEFAULTS.with(|d| d.borrow_mut().register(id, handler));
}

fn default_action(window: WindowId) -> Option<NativeHandler> {
    DEFAULTS.with(|d| d.borrow().get(&window))
}

/// Forgets a closed window's default button.
#[derive(Default)]
struct DefaultsHooked;

impl Global for DefaultsHooked {}

impl ComposedElement for NativeRoot {
    fn render(&mut self, window: &mut Window, cx: &mut App) -> AnyElement {
        let p = palette();
        let window_id = window.window_handle().window_id();
        DEFAULTS.with(|d| d.borrow_mut().begin_frame(&window_id));
        undershoot::begin_frame(window_id);
        if !cx.has_global::<DefaultsHooked>() {
            cx.set_global(DefaultsHooked);
            cx.on_window_closed(|_, closed| {
                DEFAULTS.with(|d| d.borrow_mut().begin_frame(&closed));
            })
            .detach();
        }
        menus::bind_pending(cx);
        let state = keyed(window, cx, |cx| RootState {
            focus: cx.focus_handle(),
            title: None,
            menu: None,
            menu_bounds: Bounds::default(),
            actions: Vec::new(),
        });
        if state.read(cx).title != self.title {
            if let Some(title) = &self.title {
                window.set_window_title(title);
            }
            let title = self.title.clone();
            state.update(cx, |state, _| state.title = title);
        }

        let root_focus = state.read(cx).focus.clone();
        if window.focused(cx).is_none() {
            window.focus(&root_focus, cx);
        }

        let child = self
            .child
            .take()
            .unwrap_or_else(|| div().into_any_element());
        let sidebar = NativeSidebar::get(window, cx);
        let layout = sidebar.as_ref().map(|s| sidebar::layout(s, window, &p));
        let active = window.is_window_active();
        let corner = corners(window, &p);

        let side_by_side = layout
            .as_ref()
            .filter(|l| !l.overlay && l.visible > 0.)
            .map(|l| l.width * l.visible);
        let sidebar_header = side_by_side.filter(|_| layout.as_ref().is_some_and(|l| l.toolbar));
        // Adwaita's bars are flat over their pane (`AdwToolbarView`); Breeze's take the header
        // colour and a rule under them.
        let raised = p.breeze.is_some();
        let header_bg = match (raised, active) {
            (false, _) => gpui::transparent_black(),
            (true, true) => p.headerbar_bg,
            (true, false) => p.headerbar_backdrop,
        };
        let primary = menus::has_primary_menu(window, cx)
            .then(|| primary_menu_button(&state, &p, window, cx));
        let menu_panel = state.read(cx).menu.as_ref().map(|menu| {
            let entity = state.clone();
            let pick: Pick = Rc::new(move |row: &Row, window, cx| {
                let action = entity
                    .read(cx)
                    .actions
                    .get(row.id)
                    .map(|action| action.boxed_clone());
                if let Some(action) = action {
                    window.dispatch_action(action, cx);
                }
            });
            panel(
                &state,
                menu,
                &p,
                px(0.),
                menu_open,
                Hooks {
                    pick,
                    restore: None,
                    on_close: None,
                },
            )
        });

        let overlay_toggle = sidebar
            .clone()
            .filter(|_| layout.as_ref().is_some_and(|l| l.overlay))
            .map(|sidebar| {
                flat_symbol_button(
                    "ng-sidebar-toggle",
                    shape(Glyph::Menu, px(16.), p.headerbar_fg),
                    &p,
                    move |window, _| {
                        sidebar::toggle_overlay(&sidebar);
                        window.refresh();
                    },
                )
                .into_any_element()
            });

        let mut end = std::mem::take(&mut self.end);
        let mut start = overlay_toggle.into_iter().collect::<Vec<_>>();
        start.append(&mut self.start);
        let (sidebar_end, content_title, content_subtitle) = match (&sidebar, sidebar_header) {
            (None, _) => {
                end.extend(primary);
                (None, self.title.clone(), self.subtitle.clone())
            }
            (Some(_), Some(_)) => (primary, self.subtitle.clone(), None),
            (Some(_), None) => {
                end.extend(primary);
                (None, self.subtitle.clone().or(self.title.clone()), None)
            }
        };

        let header = self.header.then(|| {
            let content = header_bar::bar(
                "ng-header",
                Bar {
                    title: content_title,
                    subtitle: content_subtitle,
                    start,
                    end,
                    start_controls: side_by_side.is_none(),
                    end_controls: true,
                    bg: header_bg,
                    active,
                },
                &p,
                window,
                cx,
            );
            match sidebar_header {
                Some(width) => div()
                    .flex()
                    .flex_none()
                    .child(
                        div()
                            .relative()
                            .flex_none()
                            .w(width)
                            .overflow_hidden()
                            .rounded_tl(corner.top_left)
                            .bg(if active {
                                p.sidebar_bg
                            } else {
                                p.sidebar_backdrop
                            })
                            .child(div().w(layout.as_ref().map_or(width, |l| l.width)).child(
                                header_bar::bar(
                                    "ng-sidebar-header",
                                    Bar {
                                        title: self.title.clone(),
                                        subtitle: None,
                                        start: Vec::new(),
                                        end: sidebar_end.into_iter().collect(),
                                        start_controls: true,
                                        end_controls: false,
                                        bg: gpui::transparent_black(),
                                        active,
                                    },
                                    &p,
                                    window,
                                    cx,
                                ),
                            ))
                            .child(
                                div()
                                    .absolute()
                                    .top_0()
                                    .bottom_0()
                                    .right_0()
                                    .w(px(1.))
                                    .bg(p.sidebar_border),
                            ),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .rounded_tr(corner.top_right)
                            .overflow_hidden()
                            .bg(header_bg)
                            .child(content),
                    )
                    .into_any_element(),
                None => div()
                    .rounded_tl(corner.top_left)
                    .rounded_tr(corner.top_right)
                    .overflow_hidden()
                    .bg(header_bg)
                    .child(content)
                    .into_any_element(),
            }
        });
        let header_line =
            (self.header && raised).then(|| div().h(px(1.)).flex_none().bg(p.headerbar_shade));
        let undershoot = (self.header && !raised).then(|| undershoot::undershoot(&p));

        let body = match (&sidebar, &layout) {
            (Some(sidebar), Some(layout)) if !layout.overlay => div()
                .relative()
                .flex()
                .flex_1()
                .min_h_0()
                .when(layout.visible > 0., |this| {
                    this.child(
                        div()
                            .relative()
                            .flex_none()
                            .w(layout.width * layout.visible)
                            .overflow_hidden()
                            .rounded_bl(corner.bottom_left)
                            .child(div().w(layout.width).h_full().child(sidebar::pane(
                                sidebar,
                                corner.bottom_left,
                                window,
                                cx,
                            )))
                            .child(sidebar::edge(sidebar, &p)),
                    )
                })
                .child(div().relative().flex_1().min_w_0().h_full().child(child))
                .children(undershoot),
            (Some(sidebar), Some(layout)) => {
                let width = layout.width;
                let offset = width * (layout.visible - 1.);
                let close = sidebar.clone();
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(div().size_full().child(child))
                    .children(undershoot)
                    .when(layout.visible > 0., |this| {
                        this.child(div().id("ng-sidebar-scrim").absolute().inset_0().on_click(
                            move |_, window, _| {
                                close.set_collapsed(true);
                                window.refresh();
                            },
                        ))
                        .child(
                            div()
                                .absolute()
                                .top_0()
                                .bottom_0()
                                .left(offset)
                                .w(width)
                                .shadow(p.popover_shadow())
                                .child(sidebar::pane(sidebar, px(0.), window, cx)),
                        )
                    })
            }
            _ => div()
                .relative()
                .flex()
                .flex_1()
                .min_h_0()
                .child(child)
                .children(undershoot),
        };

        let default_window = window_id;
        let toggle = NativeSidebar::get(window, cx);
        let content = div()
            .id(self.id.clone())
            .key_context("NativeRoot")
            .track_focus(&root_focus)
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .font_family(p.font_family.clone())
            .text_size(p.font_size)
            .line_height(p.font_size * 1.2)
            .text_color(p.fg)
            .bg(p.window_bg)
            .rounded_tl(corner.top_left)
            .rounded_tr(corner.top_right)
            .rounded_bl(corner.bottom_left)
            .rounded_br(corner.bottom_right)
            .on_key_down(move |event: &KeyDownEvent, window, cx| {
                let keystroke = &event.keystroke;
                let mods = keystroke.modifiers;
                if keystroke.key == "tab" && !mods.control && !mods.alt && !mods.platform {
                    cx.stop_propagation();
                    if mods.shift {
                        window.focus_prev(cx);
                    } else {
                        window.focus_next(cx);
                    }
                    return;
                }
                if keystroke.key != "enter" || mods.modified() {
                    return;
                }
                if let Some(handler) = default_action(default_window) {
                    cx.stop_propagation();
                    handler(NativeValue::None, window, cx);
                }
            })
            .when_some(toggle, |this, sidebar| {
                this.on_action(move |_: &menus::ToggleSidebar, window, _| {
                    sidebar.toggle();
                    window.refresh();
                })
            })
            .children(header)
            .children(header_line)
            .child(body)
            .children(menu_panel)
            .child(toast_layer())
            .children(feedback::sheet::sheet_layer(window, cx))
            .children(feedback::alert_layer(window, cx))
            .into_any_element();
        frame::frame(content, &p, window)
    }
}

composed_element!(NativeRoot);

fn primary_menu_button(
    state: &gpui::Entity<RootState>,
    p: &Rc<super::style::Palette>,
    _: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let open = state.clone();
    let store = state.clone();
    let is_open = state.read(cx).menu.is_some();
    let active = p.fg(p.alpha.active);
    flat_symbol_button(
        "ng-primary-menu",
        shape(Glyph::Menu, px(16.), p.headerbar_fg),
        p,
        move |window: &mut Window, cx: &mut App| {
            if open.read(cx).menu.is_some() {
                open.update(cx, |state, cx| {
                    state.menu = None;
                    cx.notify();
                });
                return;
            }
            let (rows, actions) = menus::primary_rows(window, cx);
            let bounds = open.read(cx).menu_bounds;
            let mut menu = OpenMenu::new(rows, Placement::Below(bounds), window, cx);
            menu.highlight = None;
            open.update(cx, |state, cx| {
                state.actions = actions;
                state.menu = Some(menu);
                cx.notify();
            });
        },
    )
    .relative()
    .when(is_open, |this| this.bg(active))
    .child(popover::track_bounds(move |bounds, _, cx| {
        store.update(cx, |state, _| state.menu_bounds = bounds);
    }))
    .into_any_element()
}

/// Replays `view` from GPUI's cache. Composed controls need no host bookkeeping, so `fresh` only
/// decides whether the cache is bypassed.
pub fn native_cached(view: impl Into<AnyView>, style: StyleRefinement, fresh: bool) -> AnyElement {
    let view = view.into();
    if fresh {
        view.into_any_element()
    } else {
        view.cached(style).into_any_element()
    }
}

/// `child` drawn at `opacity`; composed controls fade with it.
pub fn native_opacity(opacity: f32, child: impl Styled + IntoElement) -> AnyElement {
    child.opacity(opacity).into_any_element()
}

pub type NativeCached = AnyElement;
pub type NativeOpacity = AnyElement;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_button_is_the_one_drawn_this_frame() {
        let mut d: Defaults<u8, &str> = Defaults(Vec::new());
        d.begin_frame(&1);
        d.register(1, "save");
        assert_eq!(d.get(&1), Some("save"), "usable in the frame that drew it");
        d.register(2, "other");
        d.begin_frame(&1);
        assert_eq!(d.get(&1), None, "gone once a frame draws no default button");
        assert_eq!(d.get(&2), Some("other"), "other windows keep theirs");
        d.register(2, "newer");
        assert_eq!(d.get(&2), Some("newer"));
        assert_eq!(d.0.len(), 1);
    }
}
