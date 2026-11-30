//! Small conveniences over the WinUI bindings.

use std::cell::RefCell;
use std::collections::HashSet;

use gpui::{FontWeight, Hsla, Rgba};
use winui::bindings::{
    Color, ElementTheme, FontIcon, FontWeight as XamlWeight, IPropertyValue, SolidColorBrush,
};
use winui::windows_core::{IInspectable, Interface, Result};

use crate::core::theme::Appearance;
use crate::platform::windows::glyphs::fluent_glyph;

/// Logs a failed XAML call once per site, so a broken control cannot flood the log every frame.
pub(crate) fn report(site: &'static str, result: Result<()>) {
    if let Err(error) = result {
        thread_local! {
            static SEEN: RefCell<HashSet<&'static str>> = RefCell::new(HashSet::new());
        }
        if SEEN.with_borrow_mut(|seen| seen.insert(site)) {
            log::warn!("native-gpui: {site}: {error}");
        }
    }
}

/// Runs a callback XAML or Win32 called, where a panic would abort the process: it is logged and
/// the event dropped instead.
pub(crate) fn contain<R: Default>(site: &'static str, run: impl FnOnce() -> R) -> R {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(run)).unwrap_or_else(|_| {
        log::error!("native-gpui: {site} panicked; the event was dropped");
        R::default()
    })
}

/// `slot` takes `want`, saying whether it changed: props are diffed against what was last
/// written, so an unchanged frame makes no XAML call at all.
pub(crate) fn changed<T: PartialEq>(slot: &mut Option<T>, want: T) -> bool {
    if slot.as_ref() == Some(&want) {
        return false;
    }
    *slot = Some(want);
    true
}

pub(crate) fn text(value: &str) -> Result<IInspectable> {
    winui::boxed_str(value)
}

pub(crate) fn read_text(value: &IInspectable) -> Option<String> {
    value.cast::<IPropertyValue>().ok()?.GetString().ok()
}

pub(crate) fn element_theme(appearance: Appearance) -> ElementTheme {
    match appearance {
        Appearance::Light => ElementTheme::Light,
        Appearance::Dark => ElementTheme::Dark,
    }
}

pub(crate) fn color(hsla: Hsla) -> Color {
    let rgba = Rgba::from(hsla);
    let byte = |channel: f32| (channel.clamp(0., 1.) * 255.).round() as u8;
    Color {
        a: byte(rgba.a),
        r: byte(rgba.r),
        g: byte(rgba.g),
        b: byte(rgba.b),
    }
}

pub(crate) fn hsla(color: Color) -> Hsla {
    Rgba {
        r: f32::from(color.r) / 255.,
        g: f32::from(color.g) / 255.,
        b: f32::from(color.b) / 255.,
        a: f32::from(color.a) / 255.,
    }
    .into()
}

pub(crate) fn brush(hsla: Hsla) -> Result<SolidColorBrush> {
    SolidColorBrush::CreateInstanceWithColor(color(hsla))
}

pub(crate) fn weight(weight: FontWeight) -> XamlWeight {
    XamlWeight {
        weight: weight.0.clamp(1., 999.).round() as u16,
    }
}

/// A Segoe Fluent Icons glyph for an SF Symbol name, or nothing when the table has none.
pub(crate) fn symbol_icon(symbol: &str, size: f64) -> Option<FontIcon> {
    let glyph = fluent_glyph(symbol)?;
    let icon = FontIcon::new().ok()?;
    let mut buffer = [0; 4];
    icon.SetGlyph(glyph.encode_utf8(&mut buffer)).ok()?;
    icon.SetFontSize(size).ok()?;
    Some(icon)
}
