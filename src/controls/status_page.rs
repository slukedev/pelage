use std::rc::Rc;

use gpui::{App, ElementId, SharedString, Window};

use crate::core::value::NativeHandler;

/// What a view shows when it has nothing to show yet, or cannot show it: a symbol, a short title,
/// an optional line on what to do, and at most one action. It fills the space it is given and
/// centers itself there, so give it the whole view.
///
/// - Linux: an `AdwStatusPage`: a dimmed 128 px symbolic icon, the title in Title 1, the
///   description in the body style, and the action as a suggested pill button, all in a clamp
///   that scrolls when the view is too short. Compact (`.compact`) shrinks the icon to 96 px and
///   the title to Title 2.
/// - Windows: WinUI has no status page; Fluent's empty state is drawn instead: a Segoe Fluent
///   Icons glyph, the title in the Subtitle style, the description in secondary text and the
///   action as an accent `Button`.
/// - Android: Material 3's empty state in Compose: the symbol in the on-surface-variant colour,
///   the title in Headline Small, the description in Body Medium and the action as a filled
///   button, scrolling when the view is too short.
/// - macOS and iOS: the symbol, title, description and action as native views, centered, until
///   those platforms realize it as their content-unavailable view.
pub fn native_status_page(
    id: impl Into<ElementId>,
    title: impl Into<SharedString>,
) -> NativeStatusPage {
    NativeStatusPage {
        id: id.into(),
        title: title.into(),
        symbol: None,
        description: None,
        action: None,
        compact: false,
        on_action: None,
    }
}

pub struct NativeStatusPage {
    pub(crate) id: ElementId,
    pub(crate) title: SharedString,
    pub(crate) symbol: Option<String>,
    pub(crate) description: Option<SharedString>,
    pub(crate) action: Option<SharedString>,
    pub(crate) compact: bool,
    pub(crate) on_action: Option<NativeHandler>,
}

impl NativeStatusPage {
    /// An SF Symbol name, mapped to each platform's own icon.
    pub fn symbol(mut self, name: impl Into<String>) -> Self {
        let name = name.into();
        self.symbol = (!name.trim().is_empty()).then_some(name);
        self
    }

    /// One sentence on what would fill the view. Empty shows none.
    pub fn description(mut self, text: impl Into<SharedString>) -> Self {
        let text = text.into();
        self.description = (!text.trim().is_empty()).then_some(text);
        self
    }

    /// The one button, named by what it does. Empty shows none.
    pub fn action(mut self, label: impl Into<SharedString>) -> Self {
        let label = label.into();
        self.action = (!label.trim().is_empty()).then_some(label);
        self
    }

    /// Smaller, for a sidebar, a popover or a pane narrower than the window.
    pub fn compact(mut self, compact: bool) -> Self {
        self.compact = compact;
        self
    }

    pub fn on_action(mut self, handler: impl Fn(&(), &mut Window, &mut App) + 'static) -> Self {
        self.on_action = Some(Rc::new(move |_, window, cx| handler(&(), window, cx)));
        self
    }
}

/// A status page drawn from the native symbol, labels and button, for platforms without one.
#[cfg_attr(
    not(any(target_os = "macos", target_os = "ios", target_os = "windows")),
    allow(dead_code, unused_imports)
)]
pub(crate) mod composed {
    use gpui::{
        AnyElement, App, FontWeight, IntoElement, ParentElement, Styled, Window, div,
        prelude::FluentBuilder, px,
    };

    use super::*;
    use crate::controls::button::native_button;
    use crate::controls::image::native_symbol;
    use crate::controls::label::{LabelAlign, native_label};
    use crate::core::theme::SystemColor;
    use crate::core::value::NativeValue;

    /// A platform's empty-state type ramp and spacing, in px.
    pub(crate) struct Metrics {
        pub symbol: f32,
        pub title: f32,
        pub title_weight: FontWeight,
        pub description: f32,
        pub gap: f32,
        pub action_gap: f32,
        /// The action in the accent style, as the platform's empty states show it.
        pub accent_action: bool,
        /// Whether its labels size to wrapped text; hosted labels fill their box instead.
        pub wraps: bool,
    }

    /// Fluent's empty state: a 48 px glyph, Subtitle (20 px semibold) over Body (14 px).
    pub(crate) const FLUENT: Metrics = Metrics {
        symbol: 48.,
        title: 20.,
        title_weight: FontWeight::SEMIBOLD,
        description: 14.,
        gap: 12.,
        action_gap: 24.,
        accent_action: true,
        wraps: true,
    };

    /// `ContentUnavailableView`'s proportions: a large secondary symbol, Title 2 bold, Callout.
    pub(crate) const APPLE: Metrics = Metrics {
        symbol: 48.,
        title: 22.,
        title_weight: FontWeight::BOLD,
        description: 15.,
        gap: 8.,
        action_gap: 20.,
        accent_action: false,
        wraps: false,
    };

    pub(crate) fn render(page: &mut NativeStatusPage, metrics: &Metrics) -> AnyElement {
        let scale = if page.compact { 0.75 } else { 1. };
        let id = page.id.clone();
        let symbol = page.symbol.as_deref().map(|name| {
            native_symbol(
                (id.clone(), "symbol"),
                name,
                metrics.symbol * scale,
                FontWeight::NORMAL,
            )
            .tint(SystemColor::SecondaryLabel)
        });
        let title = native_label((id.clone(), "title"), &page.title)
            .font_size(px(metrics.title * scale.max(0.9)))
            .weight(metrics.title_weight)
            .align(LabelAlign::Center)
            .wraps(metrics.wraps);
        let description = page.description.as_ref().map(|text| {
            native_label((id.clone(), "description"), text)
                .font_size(px(metrics.description))
                .color(SystemColor::SecondaryLabel)
                .align(LabelAlign::Center)
                .wraps(metrics.wraps)
        });
        let action = page.action.as_ref().map(|label| {
            let handler = page.on_action.clone();
            native_button((id.clone(), "action"), label.to_string())
                .default_button(metrics.accent_action)
                .on_click(move |_, window, cx| {
                    if let Some(handler) = &handler {
                        handler(NativeValue::None, window, cx);
                    }
                })
        });
        div()
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .px(px(24.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(metrics.gap * scale))
                    .max_w(px(480.))
                    .w_full()
                    .when_some(symbol, |this, symbol| this.child(symbol))
                    .child(title)
                    .when_some(description, |this, description| this.child(description)),
            )
            .when_some(action, |this, action| {
                this.child(div().mt(px(metrics.action_gap * scale)).child(action))
            })
            .into_any_element()
    }

    #[cfg(any(target_os = "macos", target_os = "ios", target_os = "windows"))]
    impl crate::core::element::ComposedElement for NativeStatusPage {
        fn render(&mut self, _: &mut Window, _: &mut App) -> AnyElement {
            let metrics = if cfg!(target_os = "windows") {
                &FLUENT
            } else {
                &APPLE
            };
            render(self, metrics)
        }
    }

    #[cfg(any(target_os = "macos", target_os = "ios", target_os = "windows"))]
    crate::core::element::composed_element!(NativeStatusPage);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blank_optional_text_is_left_out() {
        let page = native_status_page("p", "No Downloads")
            .symbol(" ")
            .description("")
            .action("\t");
        assert_eq!(page.symbol, None);
        assert_eq!(page.description, None);
        assert_eq!(page.action, None);
    }
}
