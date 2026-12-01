use gpui::{
    AnyElement, App, FontWeight, InteractiveElement, IntoElement, ParentElement, Rgba,
    StatefulInteractiveElement, Styled, Window, div, px,
};

use crate::controls::toast::ToastView;
use crate::core::theme::{Appearance, Theme};

/// Material 3's snackbar: inverse surface, 4 dp corners, 48 dp tall for one line, 16 dp from
/// the bottom edge of the content and the sides.
const SIDE: f32 = 16.;
const HEIGHT: f32 = 48.;
const MAX_WIDTH: f32 = 560.;

fn rgb(hex: u32) -> Rgba {
    gpui::rgb(hex)
}

pub(crate) fn toast(view: ToastView, window: &mut Window, cx: &mut App) -> AnyElement {
    let dark = Theme::global(cx).appearance == Appearance::Dark;
    // M3 baseline inverse roles.
    let (surface, on_surface, primary) = if dark {
        (rgb(0xe6e0e9), rgb(0x322f35), rgb(0x6750a4))
    } else {
        (rgb(0x322f35), rgb(0xf5eff7), rgb(0xd0bcff))
    };
    let bottom = window.viewport_size().height - window.fully_visible_bounds().bottom();
    let ToastView {
        id,
        title,
        action,
        on_action,
        ..
    } = view;
    div()
        .absolute()
        .left_0()
        .right_0()
        .bottom(bottom + px(SIDE))
        .flex()
        .justify_center()
        .px(px(SIDE))
        .child(
            div()
                .id(id)
                .w_full()
                .max_w(px(MAX_WIDTH))
                .min_h(px(HEIGHT))
                .flex()
                .items_center()
                .justify_between()
                .pl(px(16.))
                .pr(px(8.))
                .rounded(px(4.))
                .bg(surface)
                .text_color(on_surface)
                .text_size(px(14.))
                .child(div().flex_1().py(px(14.)).child(title))
                .children(action.map(|label| {
                    div()
                        .id("ng-snackbar-action")
                        .px(px(12.))
                        .h(px(40.))
                        .flex()
                        .items_center()
                        .rounded_full()
                        .text_color(primary)
                        .font_weight(FontWeight::MEDIUM)
                        .child(label)
                        .on_click(move |_, window, cx| on_action(window, cx))
                })),
        )
        .into_any_element()
}
