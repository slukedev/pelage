//! The title bar a window draws itself once its content extends into the caption, as WinUI's
//! `ExtendsContentIntoTitleBar` has it: the pane button, the title and the caption buttons in one
//! row, the menu bar under it as in Notepad.

use ::windows::Win32::Foundation::HWND;
use ::windows::Win32::UI::WindowsAndMessaging::{
    GetWindowInfo, GetWindowTextLengthW, GetWindowTextW, WINDOWINFO,
};
use gpui::{
    AnyElement, App, FontWeight, Hsla, IntoElement, ParentElement, Pixels, Styled, Window,
    WindowControlArea, div, prelude::*, px,
};

use crate::core::theme::Theme;
use crate::platform::windows::palette::{Chrome, chrome};
use crate::platform::windows::sidebar::NativeSidebar;
use crate::platform::windows::surface::{gpui_hwnd, surface_for};
use crate::platform::windows::window::windows_build;

/// WinUI's title bar: 32 epx, or the tall 48 once it holds the pane button.
pub(crate) fn height(pane: bool) -> Pixels {
    if pane { px(48.) } else { px(32.) }
}

/// Whether GPUI drew no caption for `hwnd` (`TitlebarOptions::appears_transparent`), so the
/// client area starts at the window's top edge rather than below the system's caption.
pub(crate) fn extended(hwnd: isize, scale: f32) -> bool {
    if hwnd == 0 {
        return false;
    }
    let mut info = WINDOWINFO {
        cbSize: size_of::<WINDOWINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: `info` is a sized WINDOWINFO for the call to fill in; a stale handle fails.
    if unsafe { GetWindowInfo(HWND(hwnd as *mut _), &mut info) }.is_err() {
        return false;
    }
    // A system caption is 31 epx; GPUI's own frame leaves at most the resize border, 8 epx.
    let top = info.rcClient.top - info.rcWindow.top;
    (top as f32) < 20. * scale
}

/// The window's title as GPUI set it; GPUI keeps no copy to read back on Windows.
fn window_text(hwnd: isize) -> String {
    let hwnd = HWND(hwnd as *mut _);
    // SAFETY: plain reads of a window's text into a buffer of the length passed.
    unsafe {
        let length = GetWindowTextLengthW(hwnd).clamp(0, 1024) as usize;
        let mut buffer = vec![0u16; length + 1];
        let copied = GetWindowTextW(hwnd, &mut buffer).clamp(0, length as i32) as usize;
        String::from_utf16_lossy(&buffer[..copied])
    }
}

pub(crate) fn glyph_font() -> &'static str {
    if windows_build() >= 22000 {
        "Segoe Fluent Icons"
    } else {
        "Segoe MDL2 Assets"
    }
}

pub(crate) fn title_bar(window: &mut Window, cx: &App, pane: Option<NativeSidebar>) -> AnyElement {
    let colors = chrome(Theme::global(cx).appearance);
    let active = window.is_window_active();
    let text = if active {
        colors.text
    } else {
        colors.text_inactive
    };
    let tall = pane.is_some();
    let mut bar = div()
        .id("native-gpui-title-bar")
        .flex()
        .flex_row()
        .flex_none()
        .items_center()
        .w_full()
        .h(height(tall))
        .window_control_area(WindowControlArea::Drag)
        .text_color(text);
    if let Some(pane) = pane {
        bar = bar.child(
            div()
                .id("native-gpui-pane-toggle")
                .occlude()
                .flex()
                .items_center()
                .justify_center()
                .ml(px(4.))
                .w(px(40.))
                .h(px(36.))
                .rounded(px(4.))
                .font_family(glyph_font())
                .text_size(px(16.))
                .hover(|style| style.bg(colors.hover))
                .active(|style| style.bg(colors.pressed))
                .on_click(move |_, _, _| pane.toggle())
                .child("\u{E700}"),
        );
    }
    let hwnd = gpui_hwnd(window);
    let title = window_text(hwnd);
    // A dialog's smoke reaches the title bar, as it does in WinUI; the caption buttons stay live.
    let smoke = surface_for(hwnd).is_some_and(|surface| surface.has_overlay());
    bar.relative()
        .child(
            div()
                .flex_1()
                .min_w_0()
                .pl(px(if tall { 12. } else { 16. }))
                .text_size(px(12.))
                .font_weight(FontWeight::NORMAL)
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .child(title),
        )
        .child(caption_buttons(window, colors, text))
        .when(smoke, |this| {
            this.child(
                div()
                    .id("native-gpui-title-smoke")
                    .occlude()
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .left_0()
                    .right(px(CAPTION_WIDTH * 3.))
                    .bg(SMOKE),
            )
        })
        .into_any_element()
}

/// Fluent's `SmokeFillColorDefault`, in light and dark alike.
const SMOKE: Hsla = Hsla {
    h: 0.,
    s: 0.,
    l: 0.,
    a: 0x4D as f32 / 255.,
};

const CAPTION_WIDTH: f32 = 46.;

#[derive(Copy, Clone)]
enum Caption {
    Minimize,
    Maximize,
    Restore,
    Close,
}

fn caption_buttons(window: &Window, colors: Chrome, text: Hsla) -> impl IntoElement {
    let middle = if window.is_maximized() {
        Caption::Restore
    } else {
        Caption::Maximize
    };
    div()
        .flex()
        .flex_row()
        .h_full()
        .font_family(glyph_font())
        .text_size(px(10.))
        .children(
            [Caption::Minimize, middle, Caption::Close]
                .map(|caption| caption_button(caption, colors, text)),
        )
}

fn caption_button(caption: Caption, colors: Chrome, text: Hsla) -> impl IntoElement {
    let (id, glyph, area) = match caption {
        Caption::Minimize => ("minimize", "\u{E921}", WindowControlArea::Min),
        Caption::Maximize => ("maximize", "\u{E922}", WindowControlArea::Max),
        Caption::Restore => ("restore", "\u{E923}", WindowControlArea::Max),
        Caption::Close => ("close", "\u{E8BB}", WindowControlArea::Close),
    };
    let (hover, pressed, hover_text) = match caption {
        Caption::Close => (colors.close, colors.close_pressed, gpui::white()),
        _ => (colors.hover, colors.pressed, text),
    };
    div()
        .id(id)
        .occlude()
        .flex()
        .items_center()
        .justify_center()
        .w(px(CAPTION_WIDTH))
        .h_full()
        .text_color(text)
        .hover(move |style| style.bg(hover).text_color(hover_text))
        .active(move |style| style.bg(pressed).text_color(hover_text))
        .window_control_area(area)
        .child(glyph)
}
