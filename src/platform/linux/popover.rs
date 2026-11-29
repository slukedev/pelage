//! `GtkPopover`: a floating panel over the window, anchored to its trigger or the pointer.
//! GTK 4 popovers open and close without animation, so these do too.

use gpui::{
    AnyElement, App, Bounds, Display, Div, Element, Entity, FocusHandle, GlobalElementId,
    InspectorElementId, InteractiveElement, IntoElement, KeyDownEvent, LayoutId, ParentElement,
    Pixels, Point, Position, Size, Style, Styled, Window, canvas, deferred, div, point, px,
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

/// Where the panel goes: under the trigger with the tail on top, or above it when there is no
/// room below; at a point, flipping left or up rather than leaving the window.
pub(crate) fn place(
    placement: Placement,
    size: Size<Pixels>,
    limits: Bounds<Pixels>,
) -> (Point<Pixels>, Option<bool>) {
    let margin = px(m::MENU_MARGIN);
    let tail = px(m::POPOVER_ARROW_HEIGHT);
    let (mut origin, above) = match placement {
        Placement::Below(trigger) => {
            let below = trigger.bottom() + tail;
            let fits_below = below + size.height <= limits.bottom() - margin;
            let fits_above = trigger.top() - tail - size.height >= limits.top() + margin;
            let above = !fits_below && fits_above;
            let y = if above {
                trigger.top() - tail - size.height
            } else {
                below
            };
            (point(trigger.center().x - size.width / 2., y), Some(above))
        }
        Placement::At(at) => {
            let x = if at.x + size.width > limits.right() - margin {
                at.x - size.width
            } else {
                at.x
            };
            let y = if at.y + size.height > limits.bottom() - margin {
                at.y - size.height
            } else {
                at.y
            };
            (point(x, y), None)
        }
    };
    let max_x = limits.right() - margin - size.width;
    origin.x = origin.x.min(max_x).max(limits.left() + margin);
    let max_y = limits.bottom() - margin - size.height;
    origin.y = origin.y.min(max_y).max(limits.top() + margin);
    (point(origin.x.round(), origin.y.round()), above)
}

/// Floats `content` above everything else, placed by [`place`], with GTK's tail when it hangs
/// from a trigger.
pub(crate) fn float(
    placement: Placement,
    palette: &Palette,
    content: impl IntoElement,
) -> AnyElement {
    deferred(Floating {
        placement,
        child: content.into_any_element(),
        fill: palette.popover_bg,
        edge: palette.popover_border,
        tail: None,
    })
    .with_priority(1)
    .into_any_element()
}

struct Floating {
    placement: Placement,
    child: AnyElement,
    fill: gpui::Hsla,
    edge: gpui::Hsla,
    tail: Option<(Point<Pixels>, bool)>,
}

impl IntoElement for Floating {
    type Element = Self;

    fn into_element(self) -> Self {
        self
    }
}

impl Element for Floating {
    type RequestLayoutState = LayoutId;
    type PrepaintState = ();

    fn id(&self) -> Option<gpui::ElementId> {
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
    ) -> (LayoutId, LayoutId) {
        let child = self.child.request_layout(window, cx);
        let style = Style {
            position: Position::Absolute,
            display: Display::Flex,
            ..Style::default()
        };
        (window.request_layout(style, [child], cx), child)
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        child: &mut LayoutId,
        window: &mut Window,
        cx: &mut App,
    ) {
        let size = window.layout_bounds(*child).size;
        let inset = window.client_inset().unwrap_or(px(0.));
        let viewport = window.viewport_size();
        let limits = Bounds::new(
            point(inset, inset),
            gpui::size(viewport.width - inset * 2., viewport.height - inset * 2.),
        );
        let (origin, above) = place(self.placement, size, limits);
        self.tail = match (self.placement, above) {
            (Placement::Below(trigger), Some(above)) => {
                let radius = px(m::POPOVER_RADIUS + m::POPOVER_ARROW_BASE / 2.);
                let x = trigger.center().x.clamp(
                    origin.x + radius,
                    (origin.x + size.width - radius).max(origin.x + radius),
                );
                let y = if above {
                    origin.y + size.height
                } else {
                    origin.y
                };
                Some((point(x, y), above))
            }
            _ => None,
        };
        let offset = origin - bounds.origin;
        window.with_element_offset(offset, |window| self.child.prepaint(window, cx));
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut LayoutId,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.child.paint(window, cx);
        if let Some((at, above)) = self.tail {
            paint_tail(at, above, self.fill, self.edge, window);
        }
    }
}

/// GTK's 24 x 12 tail at `at` on the panel's edge, pointing away from it.
fn paint_tail(
    at: Point<Pixels>,
    above: bool,
    fill: gpui::Hsla,
    edge: gpui::Hsla,
    window: &mut Window,
) {
    let half = px(m::POPOVER_ARROW_BASE / 2.);
    let height = px(m::POPOVER_ARROW_HEIGHT);
    let sign = if above { 1. } else { -1. };
    let triangle = |inset: Pixels, base_overlap: Pixels| {
        let mut path = gpui::PathBuilder::fill();
        path.move_to(point(at.x - half + inset, at.y - base_overlap * sign));
        path.line_to(point(at.x, at.y + (height - inset) * sign));
        path.line_to(point(at.x + half - inset, at.y - base_overlap * sign));
        path.close();
        path.build().ok()
    };
    if let Some(path) = triangle(px(0.), px(0.)) {
        window.paint_path(path, edge);
    }
    if let Some(path) = triangle(px(1.5), px(1.)) {
        window.paint_path(path, fill);
    }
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

#[cfg(test)]
mod tests {
    use super::*;

    fn window() -> Bounds<Pixels> {
        Bounds::new(point(px(0.), px(0.)), gpui::size(px(800.), px(600.)))
    }

    #[test]
    fn a_popover_hangs_below_its_trigger_and_flips_above_without_room() {
        let size = gpui::size(px(200.), px(300.));
        let high = Bounds::new(point(px(300.), px(50.)), gpui::size(px(100.), px(34.)));
        let (at, above) = place(Placement::Below(high), size, window());
        assert_eq!(above, Some(false));
        assert_eq!(at, point(px(250.), px(96.)));
        let low = Bounds::new(point(px(300.), px(500.)), gpui::size(px(100.), px(34.)));
        let (at, above) = place(Placement::Below(low), size, window());
        assert_eq!(above, Some(true));
        assert_eq!(at.y, px(500. - 12. - 300.));
    }

    #[test]
    fn a_menu_at_the_pointer_flips_rather_than_leave_the_window() {
        let size = gpui::size(px(200.), px(100.));
        let (at, _) = place(Placement::At(point(px(700.), px(550.))), size, window());
        assert_eq!(at, point(px(500.), px(450.)));
        let huge = gpui::size(px(2000.), px(100.));
        let (at, _) = place(Placement::At(point(px(10.), px(10.))), huge, window());
        assert_eq!(at.x, px(6.));
    }
}
