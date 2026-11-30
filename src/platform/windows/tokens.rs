//! The system's colours on Windows: the calls every platform's `tokens` shares.

use gpui::{App, Hsla};

pub use crate::core::theme::{Appearance, SystemColor};
use crate::platform::windows::{palette, theme};

/// Publishes the system's look into [`Theme`](crate::Theme) now and on every change. Hosting a
/// control starts it too; call it at startup so GPUI-drawn content is right from the first frame.
pub fn init(cx: &mut App) {
    theme::watch(cx);
}

/// The Fluent colour for `color` in the current appearance.
pub fn system_color(color: SystemColor) -> Hsla {
    let (appearance, accent) = theme::current();
    palette::fluent_color(color, appearance, accent)
}

pub fn accent() -> Hsla {
    theme::current().1
}

pub fn window_background() -> Hsla {
    system_color(SystemColor::WindowBackground)
}
