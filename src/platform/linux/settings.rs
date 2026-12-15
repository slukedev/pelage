//! The xdg Settings portal as the theme's source: read once, then follow `SettingChanged`.
//!
//! D-Bus runs on GPUI's background executor; values cross to the UI thread over a channel and are
//! validated there before they reach [`Theme`]. Without a portal the theme stays at the desktop's
//! defaults.

use std::cell::RefCell;

use ashpd::desktop::settings::Settings;
use ashpd::zvariant;
use futures_channel::mpsc;
use futures_util::StreamExt;
use gpui::{App, Global, Hsla, Pixels, SharedString, Task, px};

use super::desktop::Desktop;
use super::locale::LocaleTime;
use super::style;
use super::tokens::{adwaita, breeze};
use crate::core::locale::ClockFormat;
use crate::core::theme::{self, Appearance, Theme};

const APPEARANCE: &str = "org.freedesktop.appearance";
const INTERFACE: &str = "org.gnome.desktop.interface";
const A11Y: &str = "org.gnome.desktop.a11y.interface";
const WM: &str = "org.gnome.desktop.wm.preferences";
const KDE_GENERAL: &str = "org.kde.kdeglobals.General";
const NAMESPACES: [&str; 5] = [APPEARANCE, INTERFACE, A11Y, WM, KDE_GENERAL];

/// A portal value reduced to the shapes the settings we read can take.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Value {
    U32(u32),
    I32(i32),
    F64(f64),
    Bool(bool),
    Str(String),
    Rgb(f64, f64, f64),
}

impl Value {
    fn from_zvariant(value: &zvariant::Value<'_>) -> Option<Value> {
        Some(match value {
            zvariant::Value::Value(inner) => return Self::from_zvariant(inner),
            zvariant::Value::U32(v) => Value::U32(*v),
            zvariant::Value::I32(v) => Value::I32(*v),
            zvariant::Value::F64(v) => Value::F64(*v),
            zvariant::Value::Bool(v) => Value::Bool(*v),
            zvariant::Value::Str(v) => Value::Str(v.as_str().chars().take(256).collect()),
            zvariant::Value::Structure(s) => match s.fields() {
                [
                    zvariant::Value::F64(r),
                    zvariant::Value::F64(g),
                    zvariant::Value::F64(b),
                ] => Value::Rgb(*r, *g, *b),
                _ => return None,
            },
            _ => return None,
        })
    }

    fn as_u32(&self) -> Option<u32> {
        match *self {
            Value::U32(v) => Some(v),
            Value::I32(v) => u32::try_from(v).ok(),
            _ => None,
        }
    }
}

/// Everything read from the portal, each field validated; `None` is unset or invalid.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Portal {
    pub dark: Option<bool>,
    pub accent: Option<[f32; 3]>,
    pub high_contrast: Option<bool>,
    pub gnome_high_contrast: Option<bool>,
    pub reduced_motion: Option<bool>,
    pub enable_animations: Option<bool>,
    pub font: Option<(String, f32)>,
    pub text_scaling: Option<f32>,
    pub button_layout: Option<String>,
    pub clock_12h: Option<bool>,
    pub icon_theme: Option<String>,
}

impl Portal {
    /// Takes one setting; anything unknown, malformed or out of range leaves the field unset.
    pub fn set(&mut self, namespace: &str, key: &str, value: &Value) {
        match (namespace, key) {
            (APPEARANCE, "color-scheme") => {
                self.dark = match value.as_u32() {
                    Some(1) => Some(true),
                    Some(2) => Some(false),
                    _ => None,
                }
            }
            (APPEARANCE, "accent-color") => self.accent = accent(value),
            (APPEARANCE, "contrast") => self.high_contrast = flag(value),
            (APPEARANCE, "reduced-motion") => self.reduced_motion = flag(value),
            (A11Y, "high-contrast") => self.gnome_high_contrast = boolean(value),
            (INTERFACE, "enable-animations") => self.enable_animations = boolean(value),
            (INTERFACE, "font-name") => self.font = text(value).and_then(|s| pango_font(&s)),
            (INTERFACE, "text-scaling-factor") => {
                self.text_scaling = match *value {
                    Value::F64(v) if v.is_finite() && v > 0. => Some(v.clamp(0.5, 3.) as f32),
                    _ => None,
                }
            }
            (KDE_GENERAL, "font") if Desktop::current().is_kde() => {
                self.font = text(value).and_then(|s| qt_font(&s))
            }
            (INTERFACE, "clock-format") => {
                self.clock_12h = match text(value).as_deref() {
                    Some("12h") => Some(true),
                    Some("24h") => Some(false),
                    _ => None,
                }
            }
            (INTERFACE, "icon-theme") => {
                self.icon_theme = text(value)
                    .filter(|t| t.len() <= 128 && !t.contains('/') && !t.starts_with('.'))
            }
            (WM, "button-layout") => {
                self.button_layout = text(value).filter(|s| s.len() <= 128 && s.is_ascii())
            }
            _ => {}
        }
    }

    /// The theme these settings describe on `desktop`, over the desktop's defaults.
    pub fn theme(&self, desktop: Desktop) -> Theme {
        self.theme_in(desktop, super::locale::current())
    }

    /// The same, with the clock and first weekday GNOME leaves unset taken from `locale`.
    fn theme_in(&self, desktop: Desktop, locale: LocaleTime) -> Theme {
        let base = style::linux_default_theme();
        let kde = desktop.is_kde();
        let (default_family, default_points) = if kde {
            breeze::typography::UI_FONT
        } else {
            (
                adwaita::typography::UI_FONT_FAMILY,
                adwaita::typography::UI_FONT_SIZE_PT,
            )
        };
        let (family, points) = self
            .font
            .as_ref()
            .map(|(family, points)| (family.as_str(), *points))
            .unwrap_or((default_family, default_points));
        let scaling = self.text_scaling.unwrap_or(1.);
        Theme {
            appearance: if self.dark == Some(true) {
                Appearance::Dark
            } else {
                Appearance::Light
            },
            accent: self
                .accent
                .map(|[r, g, b]| Hsla::from(gpui::Rgba { r, g, b, a: 1. }))
                .unwrap_or(base.accent),
            high_contrast: self.high_contrast.or(self.gnome_high_contrast) == Some(true),
            reduced_motion: self.reduced_motion == Some(true)
                || self.enable_animations == Some(false),
            reduced_transparency: false,
            font_family: SharedString::from(family.to_owned()),
            font_size: font_px(points, scaling),
            clock: match self.clock_12h {
                Some(true) => ClockFormat::TwelveHour,
                Some(false) => ClockFormat::TwentyFourHour,
                None => locale.clock,
            },
            first_weekday: locale.first_weekday,
        }
    }
}

/// The portal's `0` (no preference) or `1`; any other value is unknown.
fn flag(value: &Value) -> Option<bool> {
    match value.as_u32() {
        Some(0) => Some(false),
        Some(1) => Some(true),
        _ => None,
    }
}

fn boolean(value: &Value) -> Option<bool> {
    match *value {
        Value::Bool(v) => Some(v),
        _ => None,
    }
}

fn text(value: &Value) -> Option<String> {
    match value {
        Value::Str(s) if !s.chars().any(char::is_control) => Some(s.clone()),
        _ => None,
    }
}

/// The portal spec treats a component outside 0..1 as "no accent"; a hair outside is rounding.
fn accent(value: &Value) -> Option<[f32; 3]> {
    let Value::Rgb(r, g, b) = *value else {
        return None;
    };
    let channel = |v: f64| {
        (v.is_finite() && (-1e-3..=1. + 1e-3).contains(&v)).then(|| v.clamp(0., 1.) as f32)
    };
    Some([channel(r)?, channel(g)?, channel(b)?])
}

fn font_px(points: f32, scaling: f32) -> Pixels {
    px(adwaita::typography::pt_to_px(points, 96.) * scaling)
}

const STYLE_WORDS: [&str; 16] = [
    "thin",
    "ultra-light",
    "extra-light",
    "light",
    "semi-light",
    "book",
    "regular",
    "normal",
    "medium",
    "semi-bold",
    "demi-bold",
    "bold",
    "ultra-bold",
    "heavy",
    "italic",
    "oblique",
];

/// A Pango description, `"Family [Style...] Size"`, as `(family, points)`; sizes in `px` convert
/// at 96 dpi.
pub(crate) fn pango_font(description: &str) -> Option<(String, f32)> {
    let (rest, size) = description.trim().rsplit_once(' ')?;
    let size = match size.strip_suffix("px") {
        Some(px) => px.parse::<f32>().ok()? * 72. / 96.,
        None => size.parse::<f32>().ok()?,
    };
    if !size.is_finite() || !(4. ..=96.).contains(&size) {
        return None;
    }
    let mut words: Vec<&str> = rest.trim_end_matches(',').split_whitespace().collect();
    while words
        .last()
        .is_some_and(|w| STYLE_WORDS.contains(&w.to_ascii_lowercase().as_str()))
    {
        words.pop();
    }
    let family = words.join(" ");
    (!family.is_empty() && family.len() <= 128).then_some((family, size))
}

/// A `QFont::toString()` value, `"Family,points,..."`.
pub(crate) fn qt_font(value: &str) -> Option<(String, f32)> {
    let mut parts = value.split(',');
    let family = parts.next()?.trim();
    let size = parts.next()?.trim().parse::<f32>().ok()?;
    (!family.is_empty() && family.len() <= 128 && size.is_finite() && (4. ..=96.).contains(&size))
        .then(|| (family.to_owned(), size))
}

/// Desktop settings that are not part of [`Theme`]: where the window controls go.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct DesktopSettings {
    pub button_layout: Option<String>,
}

impl Global for DesktopSettings {}

struct Feed {
    portal: RefCell<Portal>,
    _task: Task<()>,
}

impl Global for Feed {}

/// Publishes the desktop's look into [`Theme`] now and on every change. Call once at startup.
pub fn init(cx: &mut App) {
    if cx.has_global::<Feed>() {
        return;
    }
    super::window_manager::init(cx);
    let initial = style::linux_default_theme();
    publish(initial, cx);
    let (tx, mut rx) = mpsc::unbounded::<(String, String, Value)>();
    let listener = cx.background_executor().spawn(async move {
        if let Err(error) = listen(tx).await {
            log::info!("no settings portal, using the desktop's defaults: {error}");
        }
    });
    let task = cx.spawn(async move |cx| {
        let _listener = listener;
        while let Some(first) = rx.next().await {
            let mut batch = vec![first];
            while let Ok(more) = rx.try_recv() {
                batch.push(more);
            }
            cx.update(|cx| apply(batch, cx));
        }
    });
    cx.set_global(Feed {
        portal: RefCell::default(),
        _task: task,
    });
}

async fn listen(tx: mpsc::UnboundedSender<(String, String, Value)>) -> ashpd::Result<()> {
    let settings = Settings::new().await?;
    let changes = settings.receive_setting_changed().await?;
    for (namespace, values) in settings.read_all(&NAMESPACES).await? {
        for (key, value) in values {
            if let Some(value) = Value::from_zvariant(&value) {
                if tx.unbounded_send((namespace.clone(), key, value)).is_err() {
                    return Ok(());
                }
            }
        }
    }
    let mut changes = std::pin::pin!(changes);
    while let Some(setting) = changes.next().await {
        if !NAMESPACES.contains(&setting.namespace()) {
            continue;
        }
        let Some(value) = Value::from_zvariant(setting.value()) else {
            continue;
        };
        let change = (
            setting.namespace().to_owned(),
            setting.key().to_owned(),
            value,
        );
        if tx.unbounded_send(change).is_err() {
            break;
        }
    }
    Ok(())
}

fn apply(batch: Vec<(String, String, Value)>, cx: &mut App) {
    let Some(feed) = cx.try_global::<Feed>() else {
        return;
    };
    let portal = {
        let mut portal = feed.portal.borrow_mut();
        for (namespace, key, value) in &batch {
            portal.set(namespace, key, value);
        }
        portal.clone()
    };
    let theme = portal.theme(Desktop::current());
    let settings = DesktopSettings {
        button_layout: portal.button_layout.clone(),
    };
    if cx.try_global::<DesktopSettings>() != Some(&settings) {
        cx.set_global(settings);
        cx.refresh_windows();
    }
    super::icons::set_theme(portal.icon_theme.clone(), cx);
    publish(theme, cx);
}

fn publish(mut theme: Theme, cx: &mut App) {
    theme.font_family = installed_family(&theme.font_family, cx);
    style::refresh(&theme);
    theme::feed(cx, move |current| *current = theme);
}

/// `wanted` if a font of that family is installed, else the closest stand-in GNOME or KDE ships.
fn installed_family(wanted: &SharedString, cx: &App) -> SharedString {
    let installed = cx.text_system().all_font_names();
    let candidates = [
        wanted.as_ref(),
        adwaita::typography::UI_FONT_FAMILY,
        "Cantarell",
        "Inter",
        breeze::typography::UI_FONT.0,
    ];
    candidates
        .into_iter()
        .find(|family| installed.iter().any(|name| name == family))
        .map(|family| SharedString::from(family.to_owned()))
        .unwrap_or_else(|| wanted.clone())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::locale::Weekday;

    fn read(settings: &[(&str, &str, Value)]) -> Portal {
        let mut portal = Portal::default();
        for (namespace, key, value) in settings {
            portal.set(namespace, key, value);
        }
        portal
    }

    #[test]
    fn colour_scheme_maps_dark_and_light_and_ignores_unknown_values() {
        let dark = read(&[(APPEARANCE, "color-scheme", Value::U32(1))]);
        assert_eq!(dark.theme(Desktop::Gnome).appearance, Appearance::Dark);
        let light = read(&[(APPEARANCE, "color-scheme", Value::U32(2))]);
        assert_eq!(light.theme(Desktop::Gnome).appearance, Appearance::Light);
        let unknown = read(&[(APPEARANCE, "color-scheme", Value::U32(7))]);
        assert_eq!(unknown.dark, None);
        let wrong_type = read(&[(APPEARANCE, "color-scheme", Value::Str("dark".into()))]);
        assert_eq!(wrong_type.dark, None);
    }

    #[test]
    fn an_accent_outside_the_unit_cube_is_no_accent() {
        let set = |r, g, b| read(&[(APPEARANCE, "accent-color", Value::Rgb(r, g, b))]).accent;
        assert_eq!(set(0.2, 0.4, 0.6), Some([0.2, 0.4, 0.6]));
        assert_eq!(set(1.0004, 0., -0.0002), Some([1., 0., 0.]));
        assert_eq!(set(1.5, 0., 0.), None);
        assert_eq!(set(f64::NAN, 0., 0.), None);
        assert_eq!(set(f64::INFINITY, 0., 0.), None);
        let fallback = read(&[]).theme(Desktop::Gnome).accent;
        assert_eq!(fallback, style::hsla(adwaita::accent::DEFAULT.bg));
    }

    #[test]
    fn gnomes_clock_format_wins_over_the_locales() {
        let locale = LocaleTime {
            clock: ClockFormat::TwelveHour,
            first_weekday: Weekday::Sunday,
        };
        let theme = |pairs: &[(&str, &str, Value)]| read(pairs).theme_in(Desktop::Gnome, locale);
        let set = |format: &str| theme(&[(INTERFACE, "clock-format", Value::Str(format.into()))]);
        assert_eq!(set("24h").clock, ClockFormat::TwentyFourHour);
        assert_eq!(set("12h").clock, ClockFormat::TwelveHour);
        assert_eq!(set("36h").clock, ClockFormat::TwelveHour);
        assert_eq!(theme(&[]).clock, ClockFormat::TwelveHour);
        assert_eq!(set("24h").first_weekday, Weekday::Sunday);
    }

    #[test]
    fn contrast_and_motion_come_from_either_source() {
        let portal = read(&[(APPEARANCE, "contrast", Value::U32(1))]);
        assert!(portal.theme(Desktop::Gnome).high_contrast);
        let gnome = read(&[(A11Y, "high-contrast", Value::Bool(true))]);
        assert!(gnome.theme(Desktop::Gnome).high_contrast);
        let reduced = read(&[(APPEARANCE, "reduced-motion", Value::U32(1))]);
        assert!(reduced.theme(Desktop::Gnome).reduced_motion);
        let no_animations = read(&[(INTERFACE, "enable-animations", Value::Bool(false))]);
        assert!(no_animations.theme(Desktop::Gnome).reduced_motion);
        assert!(!read(&[]).theme(Desktop::Gnome).reduced_motion);
    }

    #[test]
    fn the_font_follows_its_pango_description_and_the_text_scale() {
        let portal = read(&[
            (
                INTERFACE,
                "font-name",
                Value::Str("Cantarell Bold 12".into()),
            ),
            (INTERFACE, "text-scaling-factor", Value::F64(1.25)),
        ]);
        let theme = portal.theme(Desktop::Gnome);
        assert_eq!(theme.font_family.as_ref(), "Cantarell");
        assert!((f32::from(theme.font_size) - 12. * 96. / 72. * 1.25).abs() < 1e-3);
        let default = read(&[]).theme(Desktop::Gnome);
        assert!((f32::from(default.font_size) - 14.667).abs() < 1e-3);
    }

    #[test]
    fn malformed_fonts_and_scales_are_ignored() {
        assert_eq!(
            pango_font("Adwaita Sans 11"),
            Some(("Adwaita Sans".into(), 11.))
        );
        assert_eq!(pango_font("Inter 15px"), Some(("Inter".into(), 11.25)));
        assert_eq!(pango_font("Adwaita Sans"), None);
        assert_eq!(pango_font("Bold 11"), None);
        assert_eq!(pango_font("Huge 4000"), None);
        assert_eq!(pango_font("NaN nan"), None);
        assert_eq!(
            qt_font("Noto Sans,10,-1,5,400,0"),
            Some(("Noto Sans".into(), 10.))
        );
        assert_eq!(qt_font(",10"), None);
        let scale = |v| read(&[(INTERFACE, "text-scaling-factor", Value::F64(v))]).text_scaling;
        assert_eq!(scale(f64::NAN), None);
        assert_eq!(scale(-1.), None);
        assert_eq!(scale(40.), Some(3.));
        let control = read(&[(WM, "button-layout", Value::Str("close\u{7}".into()))]);
        assert_eq!(control.button_layout, None);
    }

    #[test]
    fn breeze_defaults_apply_on_kde() {
        let theme = read(&[]).theme(Desktop::Kde);
        assert_eq!(theme.font_family.as_ref(), "Noto Sans");
        assert!((f32::from(theme.font_size) - 13.333).abs() < 1e-3);
    }
}
