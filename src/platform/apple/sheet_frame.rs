//! The root view of a sheet's own window on macOS and iOS, around the app's content.
//!
//! macOS draws the chrome itself, as a SwiftUI sheet does on macOS 27: the title in the
//! headline font on the content's margin (a sheet's toolbar title would sit where the window's
//! buttons are), the content, then Cancel and the primary action as push buttons at the bottom
//! trailing edge. The window's height follows the content's.
//!
//! iOS's chrome is UIKit's navigation bar (`ios::sheet`); this view keeps the content between
//! the bar and the keyboard, and measures it for [`Detent::Fit`](crate::Detent::Fit).

use std::cell::Cell;
use std::rc::Rc;

use gpui::{
    App, Context, Entity, FocusHandle, InteractiveElement, IntoElement, KeyDownEvent,
    ParentElement, Render, Styled, Window, canvas, div, px,
};

use crate::controls::sheet::{Sheet, SheetHandle};

pub(crate) struct SheetRoot<V: 'static> {
    #[cfg_attr(target_os = "ios", allow(dead_code))]
    sheet: Sheet,
    handle: SheetHandle,
    content: Entity<V>,
    focus: FocusHandle,
    focused: bool,
    /// The content's own height, and the title's and buttons' on macOS, as last laid out.
    content_height: Rc<Cell<f32>>,
    #[cfg_attr(target_os = "ios", allow(dead_code))]
    title_height: Rc<Cell<f32>>,
    #[cfg_attr(target_os = "ios", allow(dead_code))]
    bar_height: Rc<Cell<f32>>,
}

impl<V: Render + 'static> SheetRoot<V> {
    pub(crate) fn new(
        sheet: Sheet,
        handle: SheetHandle,
        content: Entity<V>,
        cx: &mut Context<Self>,
    ) -> Self {
        Self {
            sheet,
            handle,
            content,
            focus: cx.focus_handle(),
            focused: false,
            content_height: Rc::new(Cell::new(0.)),
            title_height: Rc::new(Cell::new(0.)),
            bar_height: Rc::new(Cell::new(0.)),
        }
    }
}

/// Escape is Cancel, as in every sheet. Return is left to the default button (macOS) or the
/// focused field (iOS).
fn keys(handle: SheetHandle) -> impl Fn(&KeyDownEvent, &mut Window, &mut App) + 'static {
    move |event: &KeyDownEvent, window, cx| {
        let keystroke = &event.keystroke;
        let cancel = keystroke.key == "escape" && !keystroke.modifiers.modified()
            || keystroke.key == "." && keystroke.modifiers.platform;
        if cancel {
            cx.stop_propagation();
            handle.request_dismiss(true, window, cx);
        }
    }
}

/// The content wrapped so its natural height is measured into `into`.
fn measured(content: impl IntoElement, into: &Rc<Cell<f32>>) -> impl IntoElement {
    let into = into.clone();
    div().relative().flex_none().w_full().child(content).child(
        canvas(
            move |bounds, _, _| into.set(f32::from(bounds.size.height)),
            |_, _, _, _| {},
        )
        .absolute()
        .size_full(),
    )
}

#[cfg(target_os = "macos")]
mod mac {
    use gpui::{FontWeight, StatefulInteractiveElement, div, prelude::FluentBuilder};

    use super::*;
    use crate::controls::native_button;
    use crate::core::theme::SystemColor;
    use crate::platform::macos::system::tokens::{system_color, system_font, system_font_size};

    /// Bureau's `Theme.Spacing.page` and `.tight`, which a macOS sheet's title sits on.
    const MARGIN: f32 = 20.;
    const TITLE_BELOW: f32 = 4.;
    /// AppKit's spacing between push buttons, and above them.
    const BUTTON_GAP: f32 = 12.;
    const SMALLEST: f32 = 80.;

    impl<V: Render + 'static> Render for SheetRoot<V> {
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            if !std::mem::replace(&mut self.focused, true) {
                window.focus(&self.focus, cx);
            }
            let chrome = self.handle.chrome();
            let fixed = self.sheet.height;
            let content = self.content.clone().into_any_element();
            let title = chrome.title.clone().map(|title| {
                div()
                    .flex_none()
                    .w_full()
                    .px(px(MARGIN))
                    .pt(px(MARGIN))
                    .pb(px(TITLE_BELOW))
                    .font(system_font(FontWeight::BOLD))
                    .text_size(system_font_size())
                    .text_color(system_color(SystemColor::Label))
                    .child(title)
            });
            let cancel = chrome.cancel.clone().map(|label| {
                let handle = self.handle.clone();
                native_button("ng-sheet-cancel", label.to_string())
                    .on_click(move |_, window, cx| handle.request_dismiss(true, window, cx))
            });
            let primary = chrome.primary.clone().map(|label| {
                let handle = self.handle.clone();
                native_button("ng-sheet-primary", label.to_string())
                    .default_button(true)
                    .enabled(chrome.primary_enabled)
                    .on_click(move |_, window, cx| handle.activate_primary(window, cx))
            });
            let has_buttons = cancel.is_some() || primary.is_some();
            let bar = has_buttons.then(|| {
                div()
                    .flex_none()
                    .flex()
                    .justify_end()
                    .gap(px(BUTTON_GAP))
                    .px(px(MARGIN))
                    .pt(px(BUTTON_GAP))
                    .pb(px(MARGIN))
                    .children(cancel)
                    .children(primary)
            });
            self.title_height.set(0.);
            self.bar_height.set(0.);
            let heights = (
                self.title_height.clone(),
                self.content_height.clone(),
                self.bar_height.clone(),
            );
            let width = self.sheet.width;
            let column = div()
                .id("ng-sheet")
                .track_focus(&self.focus)
                .on_key_down(keys(self.handle.clone()))
                .size_full()
                .flex()
                .flex_col()
                .bg(system_color(SystemColor::WindowBackground))
                .font(system_font(FontWeight::NORMAL))
                .text_size(system_font_size())
                .text_color(system_color(SystemColor::Label))
                .children(title.map(|title| measured(title, &self.title_height)))
                .child(div().id("ng-sheet-content").flex_1().min_h_0().map(|this| {
                    if fixed.is_some() {
                        this.child(div().size_full().child(content))
                    } else {
                        this.overflow_y_scroll()
                            .child(measured(content, &self.content_height))
                    }
                }))
                .children(bar.map(|bar| measured(bar, &self.bar_height)))
                .child(
                    canvas(
                        move |_, window, cx| {
                            let (title, content, bar) = &heights;
                            let body = fixed.map_or(content.get(), f32::from);
                            let wanted = title.get() + body + bar.get();
                            let room = window.display(cx).map_or(800., |display| {
                                f32::from(display.bounds().size.height) * 0.85
                            });
                            let height = wanted.clamp(SMALLEST, room.max(SMALLEST)).ceil();
                            let size = window.viewport_size();
                            if (f32::from(size.height) - height).abs() >= 1. || size.width != width
                            {
                                window.defer(cx, move |window, _| {
                                    window.resize(gpui::size(width, px(height)));
                                });
                            }
                        },
                        |_, _, _, _| {},
                    )
                    .absolute()
                    .size_0(),
                );
            crate::native_root(column)
        }
    }
}

#[cfg(target_os = "ios")]
mod ios {
    use super::*;
    use crate::platform::ios::system::tokens;

    impl<V: Render + 'static> Render for SheetRoot<V> {
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            if !std::mem::replace(&mut self.focused, true) {
                window.focus(&self.focus, cx);
            }
            // The navigation bar above and the keyboard or home indicator below.
            let viewport = window.viewport_size();
            let visible = window.fully_visible_bounds();
            let top = visible.top();
            let bottom = (viewport.height - visible.bottom()).max(px(0.));
            let content = self.content.clone().into_any_element();
            let handle = self.handle.clone();
            let height = self.content_height.clone();
            let chrome = f32::from(top + bottom);
            crate::native_root(
                div()
                    .track_focus(&self.focus)
                    .on_key_down(keys(self.handle.clone()))
                    .size_full()
                    .flex()
                    .flex_col()
                    .bg(tokens::window_background())
                    .pt(top)
                    .pb(bottom)
                    .child(
                        div()
                            .flex_1()
                            .min_h_0()
                            .child(measured(content, &self.content_height)),
                    )
                    .child(
                        canvas(
                            move |_, _, _| handle.set_fit(height.get() + chrome),
                            |_, _, _, _| {},
                        )
                        .absolute()
                        .size_0(),
                    ),
            )
        }
    }
}
