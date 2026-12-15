use std::rc::Rc;

use gpui::{App, ElementId, SharedString, Window};

use crate::core::value::NativeHandler;

/// How serious a banner's news is. Only platforms whose banners have a tone show it.
#[derive(Copy, Clone, PartialEq, Eq, Hash, Debug, Default)]
pub enum BannerSeverity {
    #[default]
    Informational,
    Success,
    Warning,
    Error,
}

/// A strip across the top of a view about the state of the whole view, such as being offline or
/// read-only, with at most one button. Put it above the content it is about, full width. It
/// stays until the app stops revealing it; for news about a moment, use a toast.
///
/// - Linux: an `AdwBanner`, its button beside the title or under it when they do not fit,
///   sliding down as it is revealed and up as it is hidden. libadwaita banners have no tone, so
///   the severity is ignored.
/// - Windows: an inline WinUI `InfoBar` in the severity's colours and icon, its button as the
///   action button.
/// - Android: a Material 3 tonal surface with the severity's icon, the error container colours
///   for an error, and a text button (tonal when suggested), expanding as it is revealed.
/// - macOS and iOS: the title in a tinted strip with a native button, until those platforms
///   realize it.
pub fn native_banner(id: impl Into<ElementId>, title: impl Into<SharedString>) -> NativeBanner {
    NativeBanner {
        id: id.into(),
        title: title.into(),
        button: None,
        suggested: false,
        severity: BannerSeverity::default(),
        revealed: true,
        on_button: None,
    }
}

pub struct NativeBanner {
    pub(crate) id: ElementId,
    pub(crate) title: SharedString,
    pub(crate) button: Option<SharedString>,
    pub(crate) suggested: bool,
    pub(crate) severity: BannerSeverity,
    pub(crate) revealed: bool,
    pub(crate) on_button: Option<NativeHandler>,
}

impl NativeBanner {
    /// The one button, named by its action. An empty label shows none.
    pub fn button(mut self, label: impl Into<SharedString>) -> Self {
        let label = label.into();
        self.button = (!label.trim().is_empty()).then_some(label);
        self
    }

    /// The button in the accent style, for the action the banner is there to prompt.
    pub fn suggested(mut self, suggested: bool) -> Self {
        self.suggested = suggested;
        self
    }

    pub fn severity(mut self, severity: BannerSeverity) -> Self {
        self.severity = severity;
        self
    }

    /// Shown by default. Hiding it with `false` plays the platform's exit before it takes no
    /// space, so keep rendering it to let that finish.
    pub fn revealed(mut self, revealed: bool) -> Self {
        self.revealed = revealed;
        self
    }

    pub fn on_button(mut self, handler: impl Fn(&(), &mut Window, &mut App) + 'static) -> Self {
        self.on_button = Some(Rc::new(move |_, window, cx| handler(&(), window, cx)));
        self
    }
}

/// How far a banner is revealed, 0 to 1, sampled from the time its `revealed` last changed, for
/// realizers that size the strip themselves while it slides.
#[cfg_attr(not(any(target_os = "linux", target_os = "android")), allow(dead_code))]
pub(crate) struct Reveal {
    revealed: bool,
    from: f32,
    since: Option<std::time::Instant>,
}

#[cfg_attr(not(any(target_os = "linux", target_os = "android")), allow(dead_code))]
impl Reveal {
    pub(crate) fn new(revealed: bool) -> Self {
        Self {
            revealed,
            from: if revealed { 1. } else { 0. },
            since: None,
        }
    }

    /// Starts the slide toward `revealed` from wherever the last one is now.
    pub(crate) fn set(&mut self, revealed: bool, now: f32) {
        if self.revealed != revealed {
            self.revealed = revealed;
            self.from = now;
            self.since = Some(std::time::Instant::now());
        }
    }

    /// The progress now, asking for the next frame while it moves; springs that overshoot are
    /// held to the strip's full height.
    pub(crate) fn progress(
        &self,
        easing: crate::core::motion::Easing,
        reduced: bool,
        window: &Window,
    ) -> f32 {
        let to = if self.revealed { 1. } else { 0. };
        let Some(started) = self.since else {
            return to;
        };
        let animation = crate::core::motion::Animation {
            easing,
            started,
            reduced,
            when_reduced: crate::core::motion::WhenReduced::Jump,
        };
        let t = crate::core::motion::animate(window, &animation);
        (self.from + (to - self.from) * t).clamp(0., 1.)
    }

    /// Whether it is hidden and done moving, so it takes no space and needs no view.
    pub(crate) fn gone(&self, progress: f32) -> bool {
        !self.revealed && progress <= 0.
    }
}

/// Where no platform draws a banner yet: the title and a native button in a tinted strip.
#[cfg_attr(
    not(any(target_os = "macos", target_os = "ios")),
    allow(dead_code, unused_imports)
)]
mod composed {
    use gpui::{
        AnyElement, App, IntoElement, ParentElement, Styled, Window, div, prelude::FluentBuilder,
        px,
    };

    use super::*;
    use crate::controls::button::native_button;
    use crate::controls::label::native_label;
    use crate::core::theme::SystemColor;
    use crate::core::value::NativeValue;

    pub(super) fn render(banner: &mut NativeBanner) -> AnyElement {
        if !banner.revealed {
            return div().into_any_element();
        }
        let tint = crate::tokens::system_color(match banner.severity {
            BannerSeverity::Informational => SystemColor::ControlAccent,
            BannerSeverity::Success => SystemColor::SystemGreen,
            BannerSeverity::Warning => SystemColor::SystemOrange,
            BannerSeverity::Error => SystemColor::SystemRed,
        });
        let button = banner.button.clone().map(|label| {
            let handler = banner.on_button.clone();
            native_button((banner.id.clone(), "button"), label.to_string()).on_click(
                move |_, window, cx| {
                    if let Some(handler) = &handler {
                        handler(NativeValue::None, window, cx);
                    }
                },
            )
        });
        div()
            .w_full()
            .flex()
            .items_center()
            .gap(px(12.))
            .px(px(16.))
            .py(px(8.))
            .bg(tint.opacity(0.18))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(native_label((banner.id.clone(), "title"), &banner.title).wraps(true)),
            )
            .when_some(button, |this, button| this.child(button))
            .into_any_element()
    }

    #[cfg(any(target_os = "macos", target_os = "ios"))]
    impl crate::core::element::ComposedElement for NativeBanner {
        fn render(&mut self, _: &mut Window, _: &mut App) -> AnyElement {
            render(self)
        }
    }

    #[cfg(any(target_os = "macos", target_os = "ios"))]
    crate::core::element::composed_element!(NativeBanner);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_blank_button_label_shows_no_button() {
        assert_eq!(native_banner("b", "Offline").button("  ").button, None);
        assert_eq!(
            native_banner("b", "Offline").button("Retry").button,
            Some("Retry".into())
        );
    }
}
