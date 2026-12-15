//! Feeds [`Theme`](crate::Theme) from `UISettings` and `AccessibilitySettings`.
//!
//! Their change events arrive on a worker thread. They only ring a channel; the UI thread reads
//! the settings afresh and feeds the theme, so a burst of changes costs one read. An unpackaged
//! app does not always get `ColorValuesChanged`, and then `UISettings` keeps reporting the old
//! colours; light or dark is taken from GPUI's window appearance instead, which it reads from the
//! registry on `WM_SETTINGCHANGE`. The region's clock and first weekday are read from the user's
//! locale, again when `WM_SETTINGCHANGE` names `intl`.

use std::cell::Cell;

use ::windows::Foundation::TypedEventHandler;
use ::windows::UI::ViewManagement::{
    AccessibilitySettings, UIColorType, UISettings, UISettingsAnimationsEnabledChangedEventArgs,
};
use ::windows::core::{IInspectable, RuntimeType};
use futures::StreamExt;
use futures::channel::mpsc::{UnboundedSender, unbounded};
use gpui::{App, Global, Hsla, Window, WindowAppearance};

use ::windows::Win32::Globalization::{
    GetLocaleInfoEx, LOCALE_IFIRSTDAYOFWEEK, LOCALE_STIMEFORMAT,
};
use ::windows::core::PCWSTR;

use crate::core::locale::{ClockFormat, Weekday};
use crate::core::theme::{Appearance, Theme, feed};
use crate::platform::windows::palette::{self, Rgb8, SystemValues};

/// Keeps the settings objects, and so their subscriptions, alive for the app's life.
struct Watch {
    settings: UISettings,
    accessibility: Option<AccessibilitySettings>,
    window: Cell<Option<WindowAppearance>>,
}

impl Global for Watch {}

pub(crate) fn watch(cx: &mut App) {
    if cx.try_global::<Watch>().is_some() {
        return;
    }
    let settings = match UISettings::new() {
        Ok(settings) => settings,
        Err(error) => {
            log::warn!("pelage: UISettings is unavailable, the theme stays default: {error}");
            return;
        }
    };
    let accessibility = AccessibilitySettings::new().ok();
    publish(cx, &settings, accessibility.as_ref());

    let (ring, mut rung) = unbounded::<()>();
    subscribe(&settings, accessibility.as_ref(), &ring);
    let region = ring.clone();
    let previous = gpui_windows::set_setting_change_hook(Box::new(move |area| {
        if area == "intl" {
            let _ = region.unbounded_send(());
        }
    }));
    debug_assert!(previous.is_none(), "one hook per thread");
    let (read, read_accessibility) = (settings.clone(), accessibility.clone());
    cx.spawn(async move |cx| {
        while rung.next().await.is_some() {
            while rung.try_recv().is_ok() {}
            cx.update(|cx| publish(cx, &read, read_accessibility.as_ref()));
        }
    })
    .detach();
    cx.set_global(Watch {
        settings,
        accessibility,
        window: Cell::new(None),
    });
}

/// Reads the settings again when GPUI saw the system turn light or dark.
pub(crate) fn follow(window: &Window, cx: &mut App) {
    let Some(watch) = cx.try_global::<Watch>() else {
        return;
    };
    watch.window.set(Some(window.appearance()));
    let (settings, accessibility) = (watch.settings.clone(), watch.accessibility.clone());
    cx.defer(move |cx| publish(cx, &settings, accessibility.as_ref()));
}

fn is_dark(appearance: WindowAppearance) -> bool {
    matches!(
        appearance,
        WindowAppearance::Dark | WindowAppearance::VibrantDark
    )
}

fn subscribe(
    settings: &UISettings,
    accessibility: Option<&AccessibilitySettings>,
    ring: &UnboundedSender<()>,
) {
    fn handler<A: RuntimeType + 'static>(
        ring: &UnboundedSender<()>,
    ) -> TypedEventHandler<UISettings, A> {
        let ring = ring.clone();
        TypedEventHandler::new(move |_, _| {
            let _ = ring.unbounded_send(());
            Ok(())
        })
    }
    let results = [
        settings
            .ColorValuesChanged(&handler::<IInspectable>(ring))
            .map(drop),
        settings
            .AnimationsEnabledChanged(&handler::<UISettingsAnimationsEnabledChangedEventArgs>(
                ring,
            ))
            .map(drop),
        settings
            .AdvancedEffectsEnabledChanged(&handler::<IInspectable>(ring))
            .map(drop),
        settings
            .TextScaleFactorChanged(&handler::<IInspectable>(ring))
            .map(drop),
    ];
    for error in results.into_iter().filter_map(Result::err) {
        log::debug!("pelage: a UISettings change event is unavailable: {error}");
    }
    if let Some(accessibility) = accessibility {
        let ring = ring.clone();
        let contrast =
            TypedEventHandler::<AccessibilitySettings, IInspectable>::new(move |_, _| {
                let _ = ring.unbounded_send(());
                Ok(())
            });
        if let Err(error) = accessibility.HighContrastChanged(&contrast) {
            log::debug!("pelage: HighContrastChanged is unavailable: {error}");
        }
    }
}

thread_local! {
    static CURRENT: Cell<Option<(Appearance, Hsla)>> = const { Cell::new(None) };
}

/// The appearance and accent last read, or the defaults before the first read.
pub(crate) fn current() -> (Appearance, Hsla) {
    CURRENT.get().unwrap_or_else(|| {
        let theme = Theme::default();
        (theme.appearance, theme.accent)
    })
}

fn publish(cx: &mut App, settings: &UISettings, accessibility: Option<&AccessibilitySettings>) {
    let mut values = read(settings, accessibility);
    let window = cx
        .try_global::<Watch>()
        .and_then(|watch| watch.window.get());
    if let Some(appearance) = window {
        if is_dark(appearance) != palette::is_dark(values.foreground) {
            values.foreground = if is_dark(appearance) {
                [255, 255, 255, 255]
            } else {
                [0, 0, 0, 255]
            };
        }
    }
    let mut fed = None;
    feed(cx, |theme| {
        palette::apply(&values, theme);
        fed = Some((theme.appearance, theme.accent));
    });
    CURRENT.set(fed);
}

fn read(settings: &UISettings, accessibility: Option<&AccessibilitySettings>) -> SystemValues {
    let color = |kind: UIColorType, fallback: Rgb8| -> Rgb8 {
        settings
            .GetColorValue(kind)
            .map(|c| [c.R, c.G, c.B, c.A])
            .unwrap_or(fallback)
    };
    SystemValues {
        foreground: color(UIColorType::Foreground, [0, 0, 0, 255]),
        accent_light2: color(UIColorType::AccentLight2, [0x99, 0xEB, 0xFF, 0xFF]),
        accent_dark1: color(UIColorType::AccentDark1, [0x00, 0x5A, 0x9E, 0xFF]),
        high_contrast: accessibility
            .and_then(|settings| settings.HighContrast().ok())
            .unwrap_or(false),
        animations: settings.AnimationsEnabled().unwrap_or(true),
        transparency: settings.AdvancedEffectsEnabled().unwrap_or(true),
        text_scale: settings.TextScaleFactor().unwrap_or(1.),
        clock: locale_info(LOCALE_STIMEFORMAT)
            .and_then(|format| ClockFormat::from_pattern(&format))
            .unwrap_or_default(),
        first_weekday: locale_info(LOCALE_IFIRSTDAYOFWEEK)
            .and_then(|day| day.trim().parse().ok())
            .and_then(Weekday::from_monday_zero)
            .unwrap_or_default(),
    }
}

/// One of the user locale's values, with the user's own overrides from Settings, Time and
/// Language, Region.
fn locale_info(kind: u32) -> Option<String> {
    let mut buffer = [0u16; 128];
    // A null name is LOCALE_NAME_USER_DEFAULT.
    // SAFETY: the buffer outlives the call, which writes at most its length in UTF-16 units and
    // returns how many it wrote, counting the terminating NUL; 0 is a failure.
    let written = unsafe { GetLocaleInfoEx(PCWSTR::null(), kind, Some(&mut buffer)) };
    let written = usize::try_from(written).ok().filter(|n| *n > 0)?;
    String::from_utf16(&buffer[..written - 1]).ok()
}
