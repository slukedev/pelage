//! Feeds [`Theme`](crate::Theme) from `UISettings` and `AccessibilitySettings`.
//!
//! Their change events arrive on a worker thread. They only ring a channel; the UI thread reads
//! the settings afresh and feeds the theme, so a burst of changes costs one read. An unpackaged
//! app does not always get `ColorValuesChanged`, and then `UISettings` keeps reporting the old
//! colours; light or dark is taken from GPUI's window appearance instead, which it reads from the
//! registry on `WM_SETTINGCHANGE`.

use std::cell::Cell;

use ::windows::Foundation::TypedEventHandler;
use ::windows::UI::ViewManagement::{
    AccessibilitySettings, UIColorType, UISettings, UISettingsAnimationsEnabledChangedEventArgs,
};
use ::windows::core::{IInspectable, RuntimeType};
use futures::StreamExt;
use futures::channel::mpsc::{UnboundedSender, unbounded};
use gpui::{App, Global, Window, WindowAppearance};

use crate::core::theme::feed;
use crate::platform::windows::palette::{self, Rgb8, SystemValues};

/// Keeps the settings objects, and so their subscriptions, alive for the app's life.
struct Watch {
    settings: UISettings,
    accessibility: Option<AccessibilitySettings>,
    seen: Cell<Option<WindowAppearance>>,
}

impl Global for Watch {}

pub(crate) fn watch(cx: &mut App) {
    if cx.try_global::<Watch>().is_some() {
        return;
    }
    let settings = match UISettings::new() {
        Ok(settings) => settings,
        Err(error) => {
            log::warn!("native-gpui: UISettings is unavailable, the theme stays default: {error}");
            return;
        }
    };
    let accessibility = AccessibilitySettings::new().ok();
    publish(cx, &settings, accessibility.as_ref());

    let (ring, mut rung) = unbounded::<()>();
    subscribe(&settings, accessibility.as_ref(), &ring);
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
        seen: Cell::new(None),
    });
}

/// Once per frame: reads the settings again when the system turned light or dark.
pub(crate) fn follow(window: &Window, cx: &mut App) {
    let Some(watch) = cx.try_global::<Watch>() else {
        return;
    };
    let appearance = window.appearance();
    if watch
        .seen
        .replace(Some(appearance))
        .is_none_or(|seen| seen == appearance)
    {
        return;
    }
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
        log::debug!("native-gpui: a UISettings change event is unavailable: {error}");
    }
    if let Some(accessibility) = accessibility {
        let ring = ring.clone();
        let contrast =
            TypedEventHandler::<AccessibilitySettings, IInspectable>::new(move |_, _| {
                let _ = ring.unbounded_send(());
                Ok(())
            });
        if let Err(error) = accessibility.HighContrastChanged(&contrast) {
            log::debug!("native-gpui: HighContrastChanged is unavailable: {error}");
        }
    }
}

fn publish(cx: &mut App, settings: &UISettings, accessibility: Option<&AccessibilitySettings>) {
    let mut values = read(settings, accessibility);
    let window = cx.try_global::<Watch>().and_then(|watch| watch.seen.get());
    if let Some(appearance) = window {
        if is_dark(appearance) != palette::is_dark(values.foreground) {
            values.foreground = if is_dark(appearance) {
                [255, 255, 255, 255]
            } else {
                [0, 0, 0, 255]
            };
        }
    }
    feed(cx, |theme| palette::apply(&values, theme));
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
    }
}
