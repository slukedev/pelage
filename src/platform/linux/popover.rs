//! `GtkPopover`: a floating panel over the window, anchored to its trigger or the pointer.
//! GTK 4 popovers open and close without animation, so these do too.

use gpui::{
    Anchor as Corner, AnyElement, App, Bounds, Div, Entity, FocusHandle, InteractiveElement,
    IntoElement, KeyDownEvent, ParentElement, Pixels, Point, Styled, Window, anchored, canvas,
    deferred, div, point, prelude::FluentBuilder, px,
};

use super::style::Palette;
use super::tokens::adwaita::metrics as m;

/// Where a popover hangs: under its trigger with a tail pointing at it, or at a point.
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) enum Placement {
    Below(Bounds<Pixels>),
    At(Point<Pixels>),
}

/// The popover's surface: rounded, bordered, shadowed, in the popover colours.
pub(crate) fn surface(palette: &Palette) -> Div {
    div()
        .occlude()
        .flex()
        .flex_col()
        .bg(palette.popover_bg)
        .text_color(palette.popover_fg)
        .rounded(palette.radius.popover)
        .border_1()
        .border_color(palette.popover_border)
        .shadow(palette.popover_shadow())
        .font_family(palette.font_family.clone())
        .text_size(palette.font_size)
        .line_height(palette.font_size * 1.2)
}

/// Floats `content` above everything else. The panel stays inside the window, 6 px from its edges.
pub(crate) fn float(
    placement: Placement,
    palette: &Palette,
    content: impl IntoElement,
) -> AnyElement {
    let margin = px(m::MENU_MARGIN);
    let (anchor, position, tail) = match placement {
        Placement::Below(trigger) => (
            Corner::TopCenter,
            point(trigger.center().x, trigger.bottom()),
            true,
        ),
        Placement::At(at) => (Corner::TopLeft, at, false),
    };
    let panel = div()
        .flex()
        .flex_col()
        .items_center()
        .when(tail, |this| this.child(tail_shape(palette)))
        .child(div().when(tail, |this| this.mt(-px(1.))).child(content));
    deferred(
        anchored()
            .anchor(anchor)
            .position(position)
            .snap_to_window_with_margin(margin)
            .child(panel),
    )
    .with_priority(1)
    .into_any_element()
}

/// The 24 x 12 tail, filled like the surface and edged like its border.
fn tail_shape(palette: &Palette) -> impl IntoElement {
    let fill = palette.popover_bg;
    let edge = palette.popover_border;
    canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            let (w, h) = (bounds.size.width, bounds.size.height);
            let o = bounds.origin;
            let mut outline = gpui::PathBuilder::fill();
            outline.move_to(point(o.x, o.y + h + px(1.)));
            outline.line_to(point(o.x + w / 2., o.y));
            outline.line_to(point(o.x + w, o.y + h + px(1.)));
            outline.close();
            if let Ok(path) = outline.build() {
                window.paint_path(path, edge);
            }
            let mut inner = gpui::PathBuilder::fill();
            inner.move_to(point(o.x + px(1.5), o.y + h + px(1.)));
            inner.line_to(point(o.x + w / 2., o.y + px(1.5)));
            inner.line_to(point(o.x + w - px(1.5), o.y + h + px(1.)));
            inner.close();
            if let Ok(path) = inner.build() {
                window.paint_path(path, fill);
            }
        },
    )
    .w(px(m::POPOVER_ARROW_BASE))
    .h(px(m::POPOVER_ARROW_HEIGHT))
}

/// The bounds `element` was laid out at last frame, written by a zero-cost canvas behind it.
pub(crate) fn track_bounds(
    store: impl Fn(Bounds<Pixels>, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    canvas(
        move |bounds, window, cx| store(bounds, window, cx),
        |_, _, _, _| {},
    )
    .absolute()
    .size_full()
}

/// A popover a button opens: whether it is open, where its trigger is, and its own focus.
pub(crate) struct Anchor {
    pub open: bool,
    pub trigger: Bounds<Pixels>,
    pub focus: FocusHandle,
}

impl Anchor {
    pub fn new(cx: &mut App) -> Self {
        Self {
            open: false,
            trigger: Bounds::default(),
            focus: cx.focus_handle(),
        }
    }

    pub fn show(&mut self, window: &mut Window, cx: &mut App) {
        self.open = true;
        window.focus(&self.focus, cx);
    }
}

/// `content` in a popover under the trigger; a click outside or Escape closes it and gives
/// focus back to `restore`.
pub(crate) fn attached<S: 'static>(
    state: &Entity<S>,
    anchor: fn(&mut S) -> &mut Anchor,
    trigger: Bounds<Pixels>,
    focus: &FocusHandle,
    restore: FocusHandle,
    palette: &Palette,
    content: impl IntoElement,
) -> AnyElement {
    let close = {
        let state = state.clone();
        move |window: &mut Window, cx: &mut App| {
            state.update(cx, |state, cx| {
                anchor(state).open = false;
                cx.notify();
            });
            window.focus(&restore, cx);
        }
    };
    let escape = close.clone();
    let panel = surface(palette)
        .id("ng-popover")
        .track_focus(focus)
        .p(px(m::POPOVER_PADDING))
        .on_mouse_down_out(move |_, window, cx| close(window, cx))
        .on_key_down(move |event: &KeyDownEvent, window, cx| {
            if event.keystroke.key == "escape" {
                cx.stop_propagation();
                escape(window, cx);
            }
        })
        .child(content);
    float(Placement::Below(trigger), palette, panel)
}
