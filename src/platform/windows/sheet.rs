//! `ContentDialog` around a GPUI view, drawn as WinUI 3 lays it out: centered over the window's
//! smoke, its title and content on the layer above a command area that holds the primary action
//! and Cancel at equal widths. XAML cannot host GPUI's content, so the dialog is GPUI's own, and
//! the page's controls under it are hidden while the rest dim with the smoke.

use std::cell::Cell;

thread_local! {
    /// Whether the sheets' content is being laid out, so a form in one drops the page margins
    /// it would keep on a page.
    static LAYING_OUT: Cell<bool> = const { Cell::new(false) };
}

/// Whether what is laid out now is a sheet's content.
pub(crate) fn in_sheet() -> bool {
    LAYING_OUT.get()
}
use std::rc::Rc;
use std::time::Duration;

use gpui::{
    AnyElement, App, Bounds, BoxShadow, Element, ElementId, FontWeight, GlobalElementId,
    InspectorElementId, InteractiveElement, IntoElement, KeyDownEvent, LayoutId, ParentElement,
    Pixels, Role, StatefulInteractiveElement, Styled, Window, canvas, div, point,
    prelude::FluentBuilder, px, relative,
};

use super::palette::{argb, token};
use super::surface::WinHost;
use crate::controls::native_button;
use crate::core::motion::{Curve, Easing, Motion};
use crate::core::sheet_stack::{self, SheetMotion, Shown};
pub(crate) use crate::core::sheet_stack::{dismiss_top, present};
use crate::core::theme::{Appearance, Theme};

/// `ContentDialog_themeresources.xaml`: `ContentDialogMinWidth`, `MaxWidth` and `MaxHeight`.
const MIN_WIDTH: f32 = 320.;
const MAX_WIDTH: f32 = 548.;
const MAX_HEIGHT: f32 = 756.;
/// `ContentDialogPadding` and `ContentDialogButtonSpacing`.
const PADDING: f32 = 24.;
const BUTTON_SPACING: f32 = 8.;
/// `OverlayCornerRadius`.
const RADIUS: f32 = 8.;
/// The dialog grows in from 105%; GPUI cannot scale app content, so it settles from a short
/// drop instead, with the same fade.
const SETTLE: f32 = 8.;

/// What the window's own content does while sheets are up: controls under `panel` hide, and
/// the rest fade with the smoke.
pub(crate) struct Occlusion {
    panel: Rc<Cell<Bounds<Pixels>>>,
    value: f32,
}

impl Occlusion {
    /// Called before the window's content paints.
    pub(crate) fn apply(&self, window: &mut Window, cx: &mut App) {
        let host = WinHost::get(window, cx);
        let panel = self.panel.get();
        host.set_occluder((panel != Bounds::default()).then_some(panel));
        host.set_alpha(host.alpha() * (1. - 0.3 * self.value.clamp(0., 1.)));
    }

    pub(crate) fn lift(window: &mut Window, cx: &mut App) {
        let host = WinHost::get(window, cx);
        host.set_occluder(None);
        host.set_alpha(1.);
    }
}

fn motion(reduced: bool) -> SheetMotion {
    if reduced {
        let fade = Easing::Curve(Curve::LINEAR, Duration::from_millis(150));
        return SheetMotion {
            open: fade,
            close: fade,
        };
    }
    SheetMotion {
        open: Motion::FLUENT.standard,
        close: Motion::FLUENT.exit,
    }
}

/// Every sheet open in this window, the newest on top, and what they do to the content under
/// them.
pub(crate) fn sheet_layer(window: &mut Window, cx: &mut App) -> Option<(AnyElement, Occlusion)> {
    let theme = Theme::global(cx);
    let (appearance, reduced) = (theme.appearance, theme.reduced_motion);
    let shown = sheet_stack::frame(motion(reduced), window, cx);
    let last = shown.last()?;
    let occlusion = Occlusion {
        panel: last.panel.clone(),
        value: shown.iter().map(|shown| shown.value).fold(0., f32::max),
    };
    let viewport = window.viewport_size();
    let layers: Vec<AnyElement> = shown
        .into_iter()
        .enumerate()
        .map(|(index, shown)| layer(index, shown, appearance, reduced, viewport))
        .collect();
    Some((
        Unoccluded(
            div()
                .absolute()
                .inset_0()
                .children(layers)
                .into_any_element(),
        )
        .into_any_element(),
        occlusion,
    ))
}

fn layer(
    index: usize,
    shown: Shown,
    appearance: Appearance,
    reduced: bool,
    viewport: gpui::Size<Pixels>,
) -> AnyElement {
    let opacity = shown.value.clamp(0., 1.);
    let settle = if reduced { 0. } else { (1. - opacity) * SETTLE };
    div()
        .id(("ng-sheet-smoke", index))
        .absolute()
        .inset_0()
        .occlude()
        .flex()
        .items_center()
        .justify_center()
        .child(
            div()
                .absolute()
                .inset_0()
                .bg(argb(0x4D00_0000))
                .opacity(opacity),
        )
        .child(
            div()
                .relative()
                .top(px(settle))
                .opacity(opacity)
                .child(surface(&shown, appearance, viewport)),
        )
        .into_any_element()
}

fn surface(shown: &Shown, appearance: Appearance, viewport: gpui::Size<Pixels>) -> AnyElement {
    let pick = |light, dark| token(light, dark, appearance);
    let chrome = shown.handle.chrome();
    let handle = shown.handle.clone();
    let interactive = shown.top && !shown.closing;
    let width = f32::from(shown.sheet.width)
        .clamp(MIN_WIDTH, MAX_WIDTH)
        .min(f32::from(viewport.width) - 2. * PADDING)
        .max(0.);
    let max_height = MAX_HEIGHT.min(f32::from(viewport.height) - 2. * PADDING);

    let primary = chrome.primary.clone().map(|label| {
        let handle = handle.clone();
        native_button("ng-sheet-primary", label.to_string())
            .default_button(interactive)
            .enabled(chrome.primary_enabled)
            .width(relative(1.))
            .on_click(move |_, window, cx| handle.activate_primary(window, cx))
    });
    let cancel = chrome
        .cancel
        .clone()
        .or_else(|| chrome.dismissible.then(|| "Close".into()))
        .map(|label| {
            let handle = handle.clone();
            native_button("ng-sheet-cancel", label.to_string())
                .width(relative(1.))
                .on_click(move |_, window, cx| handle.request_dismiss(true, window, cx))
        });
    let commands = (primary.is_some() || cancel.is_some()).then(|| {
        div()
            .flex()
            .flex_none()
            .gap(px(BUTTON_SPACING))
            .p(px(PADDING))
            .bg(pick(0xFFF3_F3F3, 0xFF20_2020))
            .border_t_1()
            .border_color(pick(0x0F00_0000, 0x1900_0000))
            .children(primary.map(|button| div().flex_1().child(button)))
            .children(cancel.map(|button| div().flex_1().child(button)))
    });

    let content = shown.view.clone().into_any_element();
    let body = match shown.sheet.height {
        Some(height) => div()
            .flex_none()
            .h(height)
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
    let title = chrome.title.clone().map(|title| {
        div()
            .flex_none()
            .pb(px(12.))
            .text_size(px(20.))
            .line_height(px(28.))
            .font_weight(FontWeight::SEMIBOLD)
            .child(title)
    });

    let record = shown.panel.clone();
    let keys = handle.clone();
    let shadow = |a: u32, y: f32, blur: f32| BoxShadow {
        color: argb(a << 24),
        offset: point(px(0.), px(y)),
        blur_radius: px(blur),
        spread_radius: px(0.),
        inset: false,
    };
    div()
        .id("ng-sheet")
        .role(Role::Dialog)
        .when_some(chrome.title.clone(), |this, title| this.aria_label(title))
        .track_focus(&shown.focus)
        .when(interactive, |this| {
            this.on_key_down(move |event: &KeyDownEvent, window, cx| {
                let keystroke = &event.keystroke;
                if keystroke.modifiers.modified() {
                    return;
                }
                if keystroke.key == "escape" {
                    cx.stop_propagation();
                    keys.request_dismiss(true, window, cx);
                } else if keystroke.key == "enter" && keys.primary_enabled() {
                    cx.stop_propagation();
                    keys.activate_primary(window, cx);
                }
            })
        })
        .relative()
        .flex()
        .flex_col()
        .w(px(width))
        .max_h(px(max_height))
        .rounded(px(RADIUS))
        .overflow_hidden()
        .bg(pick(0xFFFF_FFFF, 0xFF2B_2B2B))
        // TextFillColorPrimary, for the title and whatever text the content leaves to inherit.
        .text_color(pick(0xE400_0000, 0xFFFF_FFFF))
        .border_1()
        .border_color(argb(0x6675_7575))
        .shadow(vec![shadow(0x37, 32., 64.), shadow(0x22, 2., 21.)])
        .child(
            div()
                .flex()
                .flex_col()
                .flex_shrink(1.)
                .min_h_0()
                .p(px(PADDING))
                .children(title)
                .child(body),
        )
        .children(commands)
        .child(
            canvas(move |bounds, _, _| record.set(bounds), |_, _, _, _| {})
                .absolute()
                .size_full(),
        )
        .into_any_element()
}

/// The sheets' own controls show over the content they occlude.
struct Unoccluded(AnyElement);

impl IntoElement for Unoccluded {
    type Element = Self;

    fn into_element(self) -> Self {
        self
    }
}

impl Element for Unoccluded {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let outer = LAYING_OUT.replace(true);
        let layout = self.0.request_layout(window, cx);
        LAYING_OUT.set(outer);
        (layout, ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.0.prepaint(window, cx);
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        Occlusion::lift(window, cx);
        self.0.paint(window, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_dialog_opens_and_closes_on_fluent_timing() {
        let normal = motion(false);
        assert_eq!(normal.open.duration(), Duration::from_millis(250));
        assert_eq!(normal.close.duration(), Duration::from_millis(167));
        assert_eq!(motion(true).open.duration(), Duration::from_millis(150));
    }

    #[test]
    fn smoke_is_thirty_percent_black() {
        let smoke: gpui::Hsla = argb(0x4D00_0000);
        assert!((smoke.a - 0x4D as f32 / 255.).abs() < 1e-3);
    }
}
