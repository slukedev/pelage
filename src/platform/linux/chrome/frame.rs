//! The window itself: client-side decorations on GNOME (rounded 15 px corners, Adwaita's shadow,
//! resize edges in the shadow), server-side on KDE where KWin draws Breeze's.

use gpui::{
    AnyElement, Bounds, CursorStyle, Decorations, HitboxBehavior, InteractiveElement, IntoElement,
    MouseButton, MouseDownEvent, ParentElement, Pixels, Point, ResizeEdge, Size, Styled, Tiling,
    Window, WindowBackgroundAppearance, WindowDecorations, WindowOptions, canvas, div, point,
    prelude::FluentBuilder, px, size,
};

use crate::platform::linux::desktop::Desktop;
use crate::platform::linux::style::{Palette, shadow};
use crate::platform::linux::tokens::adwaita::metrics as m;

/// Room around the window for its shadow, and where resizing grabs.
pub(crate) const SHADOW: Pixels = px(18.);

pub fn window_options() -> WindowOptions {
    let client = !Desktop::current().is_kde();
    let (min_w, min_h) = m::MIN_MOBILE_WINDOW;
    WindowOptions {
        titlebar: None,
        window_decorations: Some(if client {
            WindowDecorations::Client
        } else {
            WindowDecorations::Server
        }),
        window_background: if client {
            WindowBackgroundAppearance::Transparent
        } else {
            WindowBackgroundAppearance::Opaque
        },
        window_min_size: Some(size(px(min_w), px(min_h))),
        app_id: app_id(),
        ..Default::default()
    }
}

/// A reverse-DNS-ish id from the executable's name, for the compositor to match a desktop file.
fn app_id() -> Option<String> {
    let exe = std::env::current_exe().ok()?;
    let stem = exe.file_stem()?.to_str()?;
    stem.chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
        .then(|| stem.to_owned())
}

/// The width and height the frame's shadow band takes from the viewport.
pub(crate) fn insets(window: &Window) -> (Pixels, Pixels) {
    let Decorations::Client { tiling } = window.window_decorations() else {
        return (px(0.), px(0.));
    };
    let band = |tiled: bool| if tiled { px(0.) } else { SHADOW };
    (
        band(tiling.left) + band(tiling.right),
        band(tiling.top) + band(tiling.bottom),
    )
}

/// The corners the window rounds: none on any tiled or maximized edge.
pub(crate) struct Corners {
    pub top_left: Pixels,
    pub top_right: Pixels,
    pub bottom_left: Pixels,
    pub bottom_right: Pixels,
}

pub(crate) fn corners(window: &Window, palette: &Palette) -> Corners {
    let radius = palette.radius.window;
    match window.window_decorations() {
        Decorations::Client { tiling } if !window.is_maximized() && !window.is_fullscreen() => {
            let round = |a: bool, b: bool| if a || b { px(0.) } else { radius };
            Corners {
                top_left: round(tiling.top, tiling.left),
                top_right: round(tiling.top, tiling.right),
                bottom_left: round(tiling.bottom, tiling.left),
                bottom_right: round(tiling.bottom, tiling.right),
            }
        }
        _ => Corners {
            top_left: px(0.),
            top_right: px(0.),
            bottom_left: px(0.),
            bottom_right: px(0.),
        },
    }
}

/// Wraps the window's content in its decorations: shadow, outline and resize edges.
pub(crate) fn frame(content: AnyElement, palette: &Palette, window: &mut Window) -> AnyElement {
    let decorations = window.window_decorations();
    let Decorations::Client { tiling } = decorations else {
        window.set_client_inset(px(0.));
        return content;
    };
    window.set_client_inset(SHADOW);
    let corner = corners(window, palette);
    let tiled = tiling.is_tiled() || window.is_maximized();
    let active = window.is_window_active();
    let hc = palette.high_contrast;
    let edge = gpui::black().opacity(if hc { 0.8 } else { 0.05 });
    let shadows = if tiled {
        vec![shadow(0., 0., 0., 1., palette.border())]
    } else if active {
        vec![
            shadow(0., 0., 14., 5., gpui::black().opacity(0.15)),
            shadow(0., 0., 5., 2., gpui::black().opacity(0.1)),
            shadow(0., 0., 0., 1., edge),
        ]
    } else {
        vec![
            shadow(0., 0., 10., 5., gpui::black().opacity(0.08)),
            shadow(0., 0., 0., 1., edge),
        ]
    };
    let outline = gpui::white().opacity(if hc { 0.3 } else { 0.07 });

    div()
        .id("ng-window-frame")
        .size_full()
        .bg(gpui::transparent_black())
        .when(!tiling.top, |d| d.pt(SHADOW))
        .when(!tiling.bottom, |d| d.pb(SHADOW))
        .when(!tiling.left, |d| d.pl(SHADOW))
        .when(!tiling.right, |d| d.pr(SHADOW))
        .on_mouse_down(
            MouseButton::Left,
            move |event: &MouseDownEvent, window, _| {
                let size = window.window_bounds().get_bounds().size;
                if let Some(edge) = resize_edge(event.position, size, tiling) {
                    window.start_window_resize(edge);
                }
            },
        )
        .child(
            div()
                .relative()
                .size_full()
                .cursor(CursorStyle::Arrow)
                .rounded_tl(corner.top_left)
                .rounded_tr(corner.top_right)
                .rounded_bl(corner.bottom_left)
                .rounded_br(corner.bottom_right)
                .bg(palette.window_bg)
                .shadow(shadows)
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(content)
                .when(palette.dark, |this| {
                    this.child(
                        div()
                            .absolute()
                            .inset_0()
                            .rounded_tl(corner.top_left)
                            .rounded_tr(corner.top_right)
                            .rounded_bl(corner.bottom_left)
                            .rounded_br(corner.bottom_right)
                            .border_1()
                            .border_color(outline),
                    )
                }),
        )
        .child(resize_cursors(tiling))
        .into_any_element()
}

/// Sets the resize cursor over the shadow band; the band's mouse down starts the resize.
fn resize_cursors(tiling: Tiling) -> impl IntoElement {
    canvas(
        |_, window, _| {
            let size = window.window_bounds().get_bounds().size;
            window.insert_hitbox(Bounds::new(Point::default(), size), HitboxBehavior::Normal)
        },
        move |_, hitbox, window, _| {
            let size = window.window_bounds().get_bounds().size;
            let Some(edge) = resize_edge(window.mouse_position(), size, tiling) else {
                return;
            };
            let cursor = match edge {
                ResizeEdge::Top | ResizeEdge::Bottom => CursorStyle::ResizeUpDown,
                ResizeEdge::Left | ResizeEdge::Right => CursorStyle::ResizeLeftRight,
                ResizeEdge::TopLeft | ResizeEdge::BottomRight => CursorStyle::ResizeUpLeftDownRight,
                ResizeEdge::TopRight | ResizeEdge::BottomLeft => CursorStyle::ResizeUpRightDownLeft,
            };
            window.set_cursor_style(cursor, &hitbox);
        },
    )
    .size_full()
    .absolute()
}

/// The edge or corner under `pos`, if it is in the band around the visible window.
pub(crate) fn resize_edge(
    pos: Point<Pixels>,
    window: Size<Pixels>,
    tiling: Tiling,
) -> Option<ResizeEdge> {
    let band = SHADOW + px(4.);
    let inner = Bounds::new(point(band, band), window - size(band * 2., band * 2.));
    if inner.contains(&pos) {
        return None;
    }
    let corner = band * 2.;
    let left = pos.x < corner && !tiling.left;
    let right = pos.x > window.width - corner && !tiling.right;
    let top = pos.y < corner && !tiling.top;
    let bottom = pos.y > window.height - corner && !tiling.bottom;
    Some(match (top, bottom, left, right) {
        (true, _, true, _) => ResizeEdge::TopLeft,
        (true, _, _, true) => ResizeEdge::TopRight,
        (_, true, true, _) => ResizeEdge::BottomLeft,
        (_, true, _, true) => ResizeEdge::BottomRight,
        _ if pos.y < band && !tiling.top => ResizeEdge::Top,
        _ if pos.y > window.height - band && !tiling.bottom => ResizeEdge::Bottom,
        _ if pos.x < band && !tiling.left => ResizeEdge::Left,
        _ if pos.x > window.width - band && !tiling.right => ResizeEdge::Right,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edges_and_corners_resize_and_tiled_edges_do_not() {
        let window = size(px(800.), px(600.));
        let free = Tiling::default();
        assert_eq!(resize_edge(point(px(400.), px(300.)), window, free), None);
        assert_eq!(
            resize_edge(point(px(2.), px(2.)), window, free),
            Some(ResizeEdge::TopLeft)
        );
        assert_eq!(
            resize_edge(point(px(400.), px(3.)), window, free),
            Some(ResizeEdge::Top)
        );
        assert_eq!(
            resize_edge(point(px(798.), px(300.)), window, free),
            Some(ResizeEdge::Right)
        );
        assert_eq!(
            resize_edge(point(px(798.), px(598.)), window, free),
            Some(ResizeEdge::BottomRight)
        );
        let left_tiled = Tiling {
            left: true,
            ..Tiling::default()
        };
        assert_eq!(
            resize_edge(point(px(2.), px(300.)), window, left_tiled),
            None
        );
    }
}
