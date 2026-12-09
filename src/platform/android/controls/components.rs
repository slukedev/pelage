//! `native_banner`, `native_status_page` and `native_split_button` as Material 3 components: a
//! tonal banner strip, the empty state Compose apps draw, and Expressive's split button.
//!
//! The banner's height depends on its width (its button moves under the text when both do not
//! fit), so it is measured at the width it was last painted at, and Rust grows its frame as it
//! slides open; Kotlin draws it against the frame's bottom edge.

use std::rc::Rc;

use crate::controls::banner::{BannerSeverity, NativeBanner};
use crate::controls::split_button::{FACE_CLICK, NativeSplitButton};
use crate::controls::status_page::NativeStatusPage;
use crate::platform::android::batch::Prop;
use crate::platform::android::controls::rules::control_size;
use crate::platform::android::controls::symbols::material_name;
use crate::platform::android::controls::{fields, write_label};
use crate::platform::android::host::{EventPayload, NativeEvent, NativeRead, Props};

/// Kotlin's `Severity` mirrors these.
pub(crate) fn severity(severity: BannerSeverity) -> i32 {
    match severity {
        BannerSeverity::Informational => 0,
        BannerSeverity::Success => 1,
        BannerSeverity::Warning => 2,
        BannerSeverity::Error => 3,
    }
}

pub(crate) fn write_banner(banner: &NativeBanner, props: &mut Props<'_>) {
    props
        .str(Prop::Title, &banner.title)
        .opt(Prop::ActionTitle, banner.button.as_deref(), Props::str)
        .bool(Prop::IsDefault, banner.suggested)
        .i32(Prop::Severity, severity(banner.severity));
}

/// What the banner's height depends on: the width it is laid out in, in whole dp, and its text.
pub(crate) fn banner_key(banner: &NativeBanner, width: f32) -> Vec<u8> {
    let width = width.max(0.).round().to_string();
    fields(&[
        &width,
        &banner.title,
        banner.button.as_deref().unwrap_or(""),
    ])
}

pub(crate) fn write_status_page(page: &NativeStatusPage, props: &mut Props<'_>) {
    props
        .str(Prop::Title, &page.title)
        .opt(
            Prop::Symbol,
            page.symbol.as_deref().map(material_name),
            Props::str,
        )
        .opt(Prop::Description, page.description.as_deref(), Props::str)
        .opt(Prop::ActionTitle, page.action.as_deref(), Props::str)
        .bool(Prop::Compact, page.compact);
}

pub(crate) fn write_split_button(
    split: &NativeSplitButton,
    name: Option<&str>,
    props: &mut Props<'_>,
) {
    props
        .str(Prop::Title, &split.title)
        .opt(
            Prop::Symbol,
            split.symbol.as_deref().map(material_name),
            Props::str,
        )
        .menu(Prop::Menu, &split.entries, &material_name)
        .bool(Prop::IsDefault, split.suggested)
        .i32(Prop::ControlSize, control_size(split.control_size))
        .bool(Prop::Enabled, split.enabled);
    write_label(props, name);
}

/// What the split button's width depends on.
pub(crate) fn split_key(split: &NativeSplitButton) -> Vec<u8> {
    let size = control_size(split.control_size).to_string();
    let symbol = split.symbol.as_deref().map(material_name).unwrap_or("");
    fields(&[&split.title, symbol, &size])
}

/// A tap on the leading half as [`FACE_CLICK`], a pick as its depth-first index.
pub(crate) fn split_read() -> NativeRead {
    Rc::new(|event: &NativeEvent| match event.payload {
        EventPayload::Tap => Box::new(FACE_CLICK),
        EventPayload::MenuPick(index) => Box::new(isize::try_from(index).unwrap_or(isize::MIN)),
        _ => Box::new(isize::MIN),
    })
}

#[cfg(target_os = "android")]
mod element {
    use gpui::{App, Pixels, Style, Window, px, relative, size};

    use super::*;
    use crate::controls::banner::Reveal;
    use crate::core::a11y::titled_name;
    use crate::core::element::{NativeElement, snap_origin};
    use crate::core::motion::Motion;
    use crate::core::theme::Theme;
    use crate::platform::android::batch::Kind;
    use crate::platform::android::host::{
        NativeHost, Slot, ValueKind, hosted_element, measure, measured,
    };

    /// A one-line banner before an activity can answer: 16 dp around a 40 dp button.
    const BANNER_FALLBACK: f32 = 72.;

    struct BannerState {
        width: Pixels,
        reveal: Reveal,
    }

    fn banner_state(
        banner: &NativeBanner,
        window: &mut Window,
        cx: &mut App,
    ) -> gpui::Entity<BannerState> {
        let revealed = banner.revealed;
        window.use_keyed_state((banner.id.clone(), "banner"), cx, |_, _| BannerState {
            width: px(0.),
            reveal: Reveal::new(revealed),
        })
    }

    /// How open the banner is now, after following `revealed`.
    fn opened(banner: &NativeBanner, window: &mut Window, cx: &mut App) -> (f32, bool) {
        let state = banner_state(banner, window, cx);
        let reduced = Theme::global(cx).reduced_motion;
        let easing = Motion::MATERIAL.standard;
        let now = state.read(cx).reveal.progress(easing, reduced, window);
        state.update(cx, |state, _| state.reveal.set(banner.revealed, now));
        let progress = state.read(cx).reveal.progress(easing, reduced, window);
        (progress, state.read(cx).reveal.gone(progress))
    }

    impl NativeElement for NativeBanner {
        type Host = NativeHost;

        fn layout(&self, window: &mut Window, cx: &mut App) -> Style {
            let (progress, gone) = opened(self, window, cx);
            let height = if gone {
                0.
            } else {
                let width = f32::from(banner_state(self, window, cx).read(cx).width);
                let full = measure(window, Kind::Banner, &banner_key(self, width))
                    .map_or(BANNER_FALLBACK, |(_, height)| height);
                full * progress
            };
            Style {
                size: size(relative(1.).into(), px(height).into()),
                ..Default::default()
            }
        }

        fn paint(&mut self, mut slot: Slot, window: &mut Window, cx: &mut App) {
            let (_, gone) = opened(self, window, cx);
            if gone {
                return;
            }
            let state = banner_state(self, window, cx);
            if state.read(cx).width != slot.bounds.size.width {
                state.update(cx, |state, _| state.width = slot.bounds.size.width);
                window.refresh();
            }
            snap_origin(&mut slot, window.scale_factor());
            let node = slot.place::<Self>(Kind::Banner);
            slot.host.props(node, |props| write_banner(self, props));
            slot.on_change(ValueKind::None, self.on_button.clone());
        }
    }

    hosted_element!(NativeBanner);

    impl NativeElement for NativeStatusPage {
        type Host = NativeHost;

        fn layout(&self, _: &mut Window, _: &mut App) -> Style {
            Style {
                size: size(relative(1.).into(), relative(1.).into()),
                ..Default::default()
            }
        }

        fn paint(&mut self, mut slot: Slot, window: &mut Window, _: &mut App) {
            snap_origin(&mut slot, window.scale_factor());
            let node = slot.place::<Self>(Kind::StatusPage);
            slot.host
                .props(node, |props| write_status_page(self, props));
            slot.on_change(ValueKind::None, self.on_action.clone());
        }
    }

    hosted_element!(NativeStatusPage);

    /// A regular split button before an activity can answer.
    const SPLIT_FALLBACK: (f32, f32) = (140., 48.);

    impl NativeElement for NativeSplitButton {
        type Host = NativeHost;

        fn layout(&self, window: &mut Window, _: &mut App) -> Style {
            measured(window, Kind::SplitButton, &split_key(self), SPLIT_FALLBACK)
        }

        fn paint(&mut self, mut slot: Slot, window: &mut Window, _: &mut App) {
            snap_origin(&mut slot, window.scale_factor());
            let node = slot.place::<Self>(Kind::SplitButton);
            let name = titled_name(self.accessible_label.as_ref(), &self.title);
            slot.host.props(node, |props| {
                write_split_button(self, name.as_deref(), props)
            });
            slot.on_event(split_read(), self.route());
        }
    }

    hosted_element!(NativeSplitButton);
}
