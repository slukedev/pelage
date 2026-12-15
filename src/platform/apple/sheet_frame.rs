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
    /// iOS: a page pushed in the sheet, which leaves the `Fit` detent to the root.
    #[cfg_attr(target_os = "macos", allow(dead_code))]
    page: bool,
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
            page: false,
        }
    }

    /// The root of a page pushed in an iOS sheet: its content between the bar and the keyboard.
    #[cfg(target_os = "ios")]
    pub(crate) fn page(handle: SheetHandle, content: Entity<V>, cx: &mut Context<Self>) -> Self {
        Self {
            page: true,
            ..Self::new(crate::controls::sheet::sheet(), handle, content, cx)
        }
    }
}

/// Escape is Cancel, as in every sheet, and Command-[ goes back from a pushed page. Return is
/// left to the default button (macOS) or the focused field (iOS).
fn keys(handle: SheetHandle) -> impl Fn(&KeyDownEvent, &mut Window, &mut App) + 'static {
    move |event: &KeyDownEvent, window, cx| {
        let keystroke = &event.keystroke;
        let mods = keystroke.modifiers;
        let cancel =
            keystroke.key == "escape" && !mods.modified() || keystroke.key == "." && mods.platform;
        if cancel {
            cx.stop_propagation();
            handle.request_dismiss(true, window, cx);
        } else if keystroke.key == "[" && mods.platform && !mods.shift && handle.back(cx) {
            cx.stop_propagation();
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
    use crate::controls::sheet::SheetMetrics;
    use crate::controls::{ButtonBezel, native_button};
    use crate::core::motion::{Easing, Spring};
    use crate::core::sheet_pages::{PageStyle, page_stack};

    /// A push across the sheet, about as long as UIKit's.
    const PUSH: Easing = Easing::Spring(Spring::new(0.35, 1.));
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
            let page = self.handle.top_page();
            let surface = system_color(SystemColor::WindowBackground);
            let content = page_stack(
                &self.handle,
                self.content.clone().into(),
                PageStyle::Cover {
                    under: 0.3,
                    dim: 0.04,
                },
                PUSH,
                surface,
                0.,
                window,
            );
            let (title_text, subtitle) = match &page {
                Some(entry) => (Some(entry.page.title.clone()), entry.page.subtitle.clone()),
                None => (chrome.title.clone(), chrome.subtitle.clone()),
            };
            // A pushed page leads with a back button on the title's margin.
            let back = page
                .as_ref()
                .is_some_and(|entry| entry.page.can_pop)
                .then(|| {
                    let handle = self.handle.clone();
                    native_button("ng-sheet-back", "")
                        .symbol("chevron.left")
                        .accessible_label("Back")
                        .bezel_style(ButtonBezel::Toolbar)
                        .on_click(move |_, _, cx| handle.pop_page(cx))
                });
            // With no primary action there is nothing to balance, so the title centers.
            let centered = chrome.primary.is_none() && page.is_none();
            let title = (title_text.is_some() || back.is_some()).then(|| {
                div()
                    .flex_none()
                    .w_full()
                    .px(px(MARGIN))
                    .pt(px(MARGIN))
                    .pb(px(TITLE_BELOW))
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .when(centered, |this| this.justify_center())
                    .children(back)
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .min_w_0()
                            .when(centered, |this| this.items_center())
                            .children(title_text.map(|title| {
                                div()
                                    .font(system_font(FontWeight::BOLD))
                                    .text_size(system_font_size())
                                    .text_color(system_color(SystemColor::Label))
                                    .truncate()
                                    .child(title)
                            }))
                            .children(subtitle.map(|subtitle| {
                                div()
                                    .text_size(system_font_size() * 0.85)
                                    .text_color(system_color(SystemColor::SecondaryLabel))
                                    .truncate()
                                    .child(subtitle)
                            })),
                    )
            });
            let cancel_label = page
                .as_ref()
                .and_then(|entry| entry.page.cancel.clone())
                .or_else(|| chrome.cancel.clone());
            let cancel = cancel_label.map(|label| {
                let handle = self.handle.clone();
                native_button("ng-sheet-cancel", label.to_string())
                    .on_click(move |_, window, cx| handle.request_dismiss(true, window, cx))
            });
            // A pushed page shows its own action, never the root's.
            let (primary_label, primary_enabled) = match &page {
                Some(entry) => (entry.page.primary.clone(), entry.page.primary_enabled),
                None => (chrome.primary.clone(), chrome.primary_enabled),
            };
            let primary = primary_label.map(|label| {
                let handle = self.handle.clone();
                native_button("ng-sheet-primary", label.to_string())
                    .default_button(true)
                    .enabled(primary_enabled)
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
            // Last frame's chrome, before this frame measures it again.
            let around = self.title_height.get() + self.bar_height.get();
            self.title_height.set(0.);
            self.bar_height.set(0.);
            let heights = (
                self.title_height.clone(),
                self.content_height.clone(),
                self.bar_height.clone(),
            );
            let width = self.sheet.width;
            let room = window.display(cx).map_or(800., |display| {
                f32::from(display.bounds().size.height) * 0.85
            });
            if self.handle.set_metrics(SheetMetrics {
                content_width: width,
                max_height: px((room - around).max(0.)),
            }) {
                window.refresh();
            }
            let column = div()
                .id("ng-sheet")
                .track_focus(&self.focus)
                .on_key_down(keys(self.handle.clone()))
                .size_full()
                .flex()
                .flex_col()
                .bg(surface)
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
            let page = self.page;
            if self
                .handle
                .set_metrics(crate::controls::sheet::SheetMetrics {
                    content_width: viewport.width,
                    max_height: (viewport.height - top - bottom).max(px(0.)),
                })
            {
                window.refresh();
            }
            crate::native_root(
                div()
                    .track_focus(&self.focus)
                    .on_key_down(keys(self.handle.clone()))
                    .size_full()
                    .flex()
                    .flex_col()
                    .bg(crate::platform::ios::sheet::surface(window))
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
                            move |_, _, _| {
                                if !page {
                                    handle.set_fit(height.get() + chrome);
                                }
                            },
                            |_, _, _, _| {},
                        )
                        .absolute()
                        .size_0(),
                    ),
            )
        }
    }
}
