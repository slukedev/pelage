//! `AdwDialog` around a GPUI view, as libadwaita 1.9 presents it: a floating sheet over the
//! dimmed window, or, when the window is 450 px wide or less, a bottom sheet across its width
//! that a drag down on its header closes. Its header bar has Cancel at the start, the title in
//! the middle and the suggested action at the end, as the GNOME HIG lays out a dialog that
//! saves.

use std::rc::Rc;
use std::time::Duration;

use gpui::{
    AnyElement, App, Bounds, FontWeight, InteractiveElement, IntoElement, KeyDownEvent,
    MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement, Pixels, Role,
    StatefulInteractiveElement, Styled, Window, canvas, deferred, div, prelude::FluentBuilder, px,
    relative,
};

use super::super::style::{Palette, hsla, palette, shadow};
use super::super::tokens::adwaita::{metrics as m, motion as adw_motion};
use super::super::tokens::rgba_pct;
use crate::controls::sheet::SheetMetrics;
use crate::controls::{ButtonBezel, native_button};
use crate::core::motion::{Curve, Easing, Spring};
use crate::core::sheet_pages::{PageStyle, page_stack};
use crate::core::sheet_stack::{self, SheetMotion, Shown};
pub(crate) use crate::core::sheet_stack::{dismiss_top, present};

/// adw-dialog.c: `PORTRAIT_CONDITION`, under which the dialog is a bottom sheet.
const BOTTOM_SHEET_WIDTH: f32 = 450.;
/// `_dialogs.scss`: `$dialog_radius`.
const RADIUS: f32 = 15.;
/// How far the floating sheet rises as it opens. GPUI cannot scale app content, so the
/// floating sheet's grow from 80% is drawn as a short rise with its fade.
const RISE: f32 = 24.;
/// adw-bottom-sheet.c: the space a bottom sheet leaves above it.
const TOP_GAP: f32 = 30.;
/// A drag down past this share of the sheet's height closes it.
const DRAG_CLOSE: f32 = 0.3;
/// `AdwNavigationView` dims the page under a sliding one this much, as a collapsed split view
/// does.
const PAGE_DIM: f32 = 0.12;

/// `AdwNavigationView`'s critically damped spring (stiffness 1000), the page slide.
fn page_easing() -> Easing {
    let s = adw_motion::NAVIGATION_VIEW;
    let omega = (s.stiffness / s.mass).sqrt();
    Easing::Spring(Spring::new(std::f32::consts::TAU / omega, s.damping_ratio))
}

fn spring(spec: adw_motion::Spring, reduced: bool) -> Easing {
    let omega = (spec.stiffness / spec.mass).sqrt();
    let damping = if reduced { 1. } else { spec.damping_ratio };
    Easing::Spring(Spring::new(std::f32::consts::TAU / omega, damping))
}

fn motion(bottom: bool, reduced: bool) -> SheetMotion {
    if reduced {
        // Reduced motion crossfades the dialog, and damps the bottom sheet critically.
        let fade = Easing::Curve(Curve::LINEAR, Duration::from_millis(150));
        return SheetMotion {
            open: fade,
            close: fade,
        };
    }
    let spec = if bottom {
        adw_motion::BOTTOM_SHEET
    } else {
        adw_motion::DIALOG
    };
    let easing = spring(spec, reduced);
    SheetMotion {
        open: easing,
        close: easing,
    }
}

/// adw-floating-sheet.c: margins around the sheet grow with the window.
fn sheet_padding(extent: f32, min_extent: f32, min: f32) -> f32 {
    let t = ((extent - min_extent) / (1440. - min_extent)).max(0.);
    min + (120. - min) * t
}

/// Every sheet open in this window, the newest on top; `native_root` draws them under alerts.
pub(crate) fn sheet_layer(window: &mut Window, cx: &mut App) -> Option<AnyElement> {
    let p = palette();
    let viewport = window.viewport_size();
    let inset = f32::from(window.client_inset().unwrap_or(px(0.)));
    let room = (
        f32::from(viewport.width) - 2. * inset,
        f32::from(viewport.height) - 2. * inset,
    );
    let bottom = room.0 <= BOTTOM_SHEET_WIDTH;
    let shown = sheet_stack::frame(motion(bottom, p.reduced_motion), window, cx);
    if shown.is_empty() {
        return None;
    }
    let layers: Vec<AnyElement> = shown
        .into_iter()
        .enumerate()
        .map(|(index, shown)| layer(index, shown, bottom, room, &p, window, cx))
        .collect();
    Some(
        deferred(div().absolute().inset_0().children(layers))
            .with_priority(1)
            .into_any_element(),
    )
}

fn layer(
    index: usize,
    shown: Shown,
    bottom: bool,
    (win_w, win_h): (f32, f32),
    p: &Rc<Palette>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let value = shown.value;
    let reduced = p.reduced_motion;
    let opacity = value.clamp(0., 1.);
    let drag = shown.drag.get();
    let surface = surface(&shown, bottom, (win_w, win_h), p, window, cx);
    let shade = gpui::Hsla {
        a: (p.shade.a * 2.).min(1.),
        ..p.shade
    };
    let handle = shown.handle.clone();
    let scrim =
        div()
            .absolute()
            .inset_0()
            .bg(shade)
            .opacity(opacity)
            .when(bottom && shown.top, |this| {
                this.on_mouse_down(MouseButton::Left, move |_, window, cx| {
                    cx.stop_propagation();
                    handle.request_dismiss(false, window, cx);
                })
            });
    let placed = if bottom {
        // Slides up from below; reduced motion fades in place.
        let travel = if reduced { 0. } else { 1. - value };
        div()
            .absolute()
            .left_0()
            .right_0()
            .bottom_0()
            .flex()
            .flex_col()
            .justify_end()
            .when(reduced, |this| this.opacity(opacity))
            .child({
                let height = f32::from(shown.panel.get().size.height).max(win_h);
                div()
                    .relative()
                    .top(px(drag.max(0.) + travel * height))
                    .child(surface)
            })
    } else {
        let rise = if reduced { 0. } else { (1. - opacity) * RISE };
        div()
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .opacity(opacity)
            .child(div().relative().top(px(rise)).child(surface))
    };
    div()
        .id(("ng-sheet-scrim", index))
        .absolute()
        .inset_0()
        .occlude()
        .child(scrim)
        .child(placed)
        .into_any_element()
}

fn surface(
    shown: &Shown,
    bottom: bool,
    (win_w, win_h): (f32, f32),
    p: &Rc<Palette>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let _ = cx;
    let chrome = shown.handle.chrome();
    let handle = shown.handle.clone();
    let interactive = shown.top && !shown.closing;
    let (width, max_height) = if bottom {
        (win_w, win_h - TOP_GAP)
    } else {
        let room_w = win_w - 2. * sheet_padding(win_w, 720., 30.);
        let room_h = win_h - 2. * sheet_padding(win_h, 720., 20.);
        (
            f32::from(shown.sheet.width).min(room_w).max(0.),
            room_h.max(0.),
        )
    };

    let page = handle.top_page();
    let close = (chrome.cancel.is_none() && chrome.dismissible).then(|| {
        let handle = handle.clone();
        native_button("ng-sheet-close", "")
            .symbol("xmark")
            .accessible_label("Close")
            .bezel_style(ButtonBezel::Toolbar)
            .on_click(move |_, window, cx| handle.request_dismiss(true, window, cx))
            .into_any_element()
    });
    let header = match &page {
        // A pushed page, as `AdwNavigationView` heads it: back alone at the start, its own
        // title, and at the end its action, then Done, or the close button a dialog's header bar
        // ends with.
        Some(entry) => {
            let back = entry.page.can_pop.then(|| {
                let handle = handle.clone();
                native_button("ng-sheet-back", "")
                    .symbol("chevron.left")
                    .accessible_label("Back")
                    .bezel_style(ButtonBezel::Toolbar)
                    .on_click(move |_, _, cx| {
                        handle.pop_page(cx);
                    })
                    .into_any_element()
            });
            let cancel = entry.page.cancel.clone().map(|label| {
                let handle = handle.clone();
                let button = if entry.page.cancel_done {
                    native_button("ng-sheet-cancel", label.to_string())
                } else {
                    native_button("ng-sheet-cancel", "")
                        .symbol("xmark")
                        .accessible_label(label)
                };
                button
                    .bezel_style(ButtonBezel::Toolbar)
                    .on_click(move |_, window, cx| handle.request_dismiss(true, window, cx))
                    .into_any_element()
            });
            let primary = entry.page.primary.clone().map(|label| {
                let handle = handle.clone();
                native_button("ng-sheet-primary", label.to_string())
                    .default_button(interactive)
                    .enabled(entry.page.primary_enabled)
                    .on_click(move |_, window, cx| handle.activate_primary(window, cx))
                    .into_any_element()
            });
            let close = cancel.or(close);
            header(
                Some(entry.page.title.clone()),
                entry.page.subtitle.clone(),
                back.into_iter().collect(),
                primary.into_iter().chain(close).collect(),
                bottom.then(|| drag_of(shown)),
                p,
            )
        }
        None => {
            let cancel = chrome.cancel.clone().map(|label| {
                let handle = handle.clone();
                native_button("ng-sheet-cancel", label.to_string())
                    .bezel_style(ButtonBezel::Toolbar)
                    .on_click(move |_, window, cx| handle.request_dismiss(true, window, cx))
                    .into_any_element()
            });
            let primary = chrome.primary.clone().map(|label| {
                let handle = handle.clone();
                native_button("ng-sheet-primary", label.to_string())
                    .default_button(interactive)
                    .enabled(chrome.primary_enabled)
                    .on_click(move |_, window, cx| handle.activate_primary(window, cx))
                    .into_any_element()
            });
            // A lone Done goes where `Sheet::done_trailing` asks, at the end.
            let trailing = chrome.cancel_done && chrome.done_trailing && primary.is_none();
            let (start, end) = if trailing {
                (None, cancel.or(close))
            } else {
                (cancel, close)
            };
            header(
                chrome.title.clone(),
                chrome.subtitle.clone(),
                start.into_iter().collect(),
                primary.into_iter().chain(end).collect(),
                bottom.then(|| drag_of(shown)),
                p,
            )
        }
    };

    let header_height = m::HEADERBAR_MIN_HEIGHT;
    if handle.set_metrics(SheetMetrics {
        content_width: px(width),
        max_height: px((max_height - header_height).max(0.)),
    }) {
        window.refresh();
    }
    let content = page_stack(
        &handle,
        shown.view.clone(),
        PageStyle::Cover {
            under: 0.,
            dim: PAGE_DIM,
        },
        if p.reduced_motion {
            Easing::Curve(Curve::LINEAR, Duration::from_millis(150))
        } else {
            page_easing()
        },
        p.dialog_bg,
        0.,
        window,
    );
    let body = match shown.sheet.height {
        // A fixed height gives up what a short window lacks, and clips rather than spills.
        Some(height) => div()
            .flex_none()
            .h(px(f32::from(height)
                .min(max_height - header_height)
                .max(0.)))
            .min_h_0()
            .overflow_hidden()
            .child(content)
            .into_any_element(),
        None => div()
            .id("ng-sheet-content")
            .flex_shrink(1.)
            .min_h_0()
            .overflow_y_scroll()
            .child(div().w_full().child(content))
            .into_any_element(),
    };

    let record = shown.panel.clone();
    let keys = handle.clone();
    let outline = (!p.high_contrast).then_some(p.window_outline);
    let ring = if p.high_contrast {
        gpui::black().opacity(0.8)
    } else {
        gpui::black().opacity(0.05)
    };
    let bottom_inset = if bottom {
        let viewport = window.viewport_size();
        f32::from(viewport.height - window.fully_visible_bounds().bottom()).max(0.)
    } else {
        0.
    };
    div()
        .id("ng-sheet")
        .role(Role::Dialog)
        .when_some(chrome.title.clone(), |this, title| this.aria_label(title))
        .track_focus(&shown.focus)
        .when(interactive, |this| {
            this.on_key_down(move |event: &KeyDownEvent, window, cx| {
                let keystroke = &event.keystroke;
                let mods = keystroke.modifiers;
                if keystroke.key == "escape" && !mods.modified() {
                    cx.stop_propagation();
                    keys.request_dismiss(true, window, cx);
                } else if keystroke.key == "left"
                    && mods.alt
                    && !mods.control
                    && !mods.shift
                    && !mods.platform
                    && keys.back(cx)
                {
                    cx.stop_propagation();
                }
            })
            .on_mouse_down(MouseButton::Navigate(gpui::NavigationDirection::Back), {
                let back = handle.clone();
                move |_, _, cx| {
                    back.back(cx);
                }
            })
        })
        .relative()
        .flex()
        .flex_col()
        .w(px(width))
        .max_h(px(max_height))
        .map(|this| {
            if bottom {
                this.rounded_tl(px(RADIUS))
                    .rounded_tr(px(RADIUS))
                    .pb(px(bottom_inset))
            } else {
                this.rounded(px(RADIUS))
            }
        })
        .bg(p.dialog_bg)
        .text_color(p.dialog_fg)
        .font_family(p.font_family.clone())
        .text_size(p.font_size)
        .shadow(vec![
            shadow(0., 0., 14., 2., hsla(rgba_pct(0, 0, 6, 3.))),
            shadow(0., 0., 5., 2., hsla(rgba_pct(0, 0, 6, 10.))),
            shadow(0., 0., 0., 1., ring),
        ])
        .child(header)
        .child(body)
        .when_some(outline, |this, outline| {
            this.child(
                div()
                    .absolute()
                    .inset_0()
                    .map(|this| {
                        if bottom {
                            this.rounded_tl(px(RADIUS)).rounded_tr(px(RADIUS))
                        } else {
                            this.rounded(px(RADIUS))
                        }
                    })
                    .border_1()
                    .border_color(outline),
            )
        })
        .child(
            canvas(move |bounds, _, _| record.set(bounds), |_, _, _, _| {})
                .absolute()
                .size_full(),
        )
        .into_any_element()
}

fn drag_of(shown: &Shown) -> Drag {
    Drag {
        offset: shown.drag.clone(),
        panel: shown.panel.clone(),
        handle: shown.handle.clone(),
        origin: Rc::new(std::cell::Cell::new(None)),
    }
}

/// A drag down on a bottom sheet's header: it follows the pointer, and a release far enough down
/// closes it, or asks the content while it has edits.
#[derive(Clone)]
struct Drag {
    offset: Rc<std::cell::Cell<f32>>,
    panel: Rc<std::cell::Cell<Bounds<Pixels>>>,
    handle: crate::controls::sheet::SheetHandle,
    origin: Rc<std::cell::Cell<Option<f32>>>,
}

fn header(
    title: Option<gpui::SharedString>,
    subtitle: Option<gpui::SharedString>,
    start: Vec<AnyElement>,
    end: Vec<AnyElement>,
    drag: Option<Drag>,
    p: &Palette,
) -> AnyElement {
    // `AdwWindowTitle`: the title bold, the subtitle under it smaller and dimmed.
    let title = title.map(|title| {
        div()
            .absolute()
            .inset_0()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .px(px(m::HEADERBAR_TITLE_PAD_X + 80.))
            .child(
                div()
                    .max_w_full()
                    .truncate()
                    .font_weight(FontWeight::BOLD)
                    .child(title),
            )
            .children(subtitle.map(|subtitle| {
                div()
                    .max_w_full()
                    .truncate()
                    .text_size(p.font_size * 0.82)
                    .opacity(0.55)
                    .child(subtitle)
            }))
    });
    div()
        .id("ng-sheet-header")
        .relative()
        .flex()
        .flex_none()
        .items_center()
        .gap(px(m::HEADERBAR_SPACING))
        .h(px(m::HEADERBAR_MIN_HEIGHT))
        .px(px(m::HEADERBAR_PAD_X))
        .text_color(p.dialog_fg)
        .line_height(relative(1.2))
        .when_some(drag, |this, drag| {
            let (down, moved, up) = (drag.clone(), drag.clone(), drag);
            this.on_mouse_down(MouseButton::Left, move |event: &MouseDownEvent, _, _| {
                down.origin.set(Some(f32::from(event.position.y)));
            })
            .on_mouse_move(move |event: &MouseMoveEvent, window, _| {
                if let Some(origin) = moved.origin.get().filter(|_| event.dragging()) {
                    let pulled = (f32::from(event.position.y) - origin).max(0.);
                    // A sheet that may not close resists, as AdwBottomSheet does.
                    let pulled = if moved.handle.closes_freely() || moved.handle.hears_dismissal() {
                        pulled
                    } else {
                        pulled.sqrt() * 4.
                    };
                    moved.offset.set(pulled);
                    window.refresh();
                }
            })
            .on_mouse_up(MouseButton::Left, move |_: &MouseUpEvent, window, cx| {
                if up.origin.take().is_none() {
                    return;
                }
                let height = f32::from(up.panel.get().size.height).max(1.);
                let far = up.offset.get() / height > DRAG_CLOSE;
                up.offset.set(0.);
                window.refresh();
                if far {
                    up.handle.request_dismiss(false, window, cx);
                }
            })
        })
        .children(title)
        .child(
            div()
                .relative()
                .flex()
                .flex_1()
                .items_center()
                .gap(px(m::HEADERBAR_SPACING))
                .children(start)
                .child(div().flex_1())
                .children(end),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_sheet_margins_grow_from_the_small_window_minimum() {
        assert_eq!(sheet_padding(600., 720., 30.), 30.);
        assert_eq!(sheet_padding(1440., 720., 30.), 120.);
    }

    #[test]
    fn reduced_motion_fades_both_ways() {
        let reduced = motion(false, true);
        assert_eq!(reduced.open.duration(), Duration::from_millis(150));
        let dialog = motion(false, false);
        let peak = (0..600)
            .map(|ms| dialog.open.sample(Duration::from_millis(ms)))
            .fold(0., f32::max);
        assert!(peak > 1.01, "libadwaita's dialog spring is underdamped");
    }
}
