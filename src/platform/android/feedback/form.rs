//! Until the hosted `FormList` lands, a form is drawn by GPUI in Android Settings' shape: a
//! section title in the primary colour, then a rounded group of rows, each a title, an optional
//! supporting line and its trailing content. Switches and pop-ups show their value and change
//! it on a tap; GPUI elements given to a row draw as they are.

use gpui::{
    AnyElement, App, Div, FontWeight, InteractiveElement, IntoElement, ParentElement, Rgba,
    SharedString, StatefulInteractiveElement, Styled, Window, div, px,
};

use crate::controls::form::{FormRow, NativeForm, RowKind};
use crate::core::element::ComposedElement;
use crate::core::theme::{Appearance, Theme};

struct Ink {
    surface: Rgba,
    on_surface: Rgba,
    on_surface_variant: Rgba,
    primary: Rgba,
    error: Rgba,
    group: Rgba,
}

fn ink(cx: &App) -> Ink {
    let rgb = gpui::rgb;
    // M3 baseline roles; dynamic colour arrives with the theme feed.
    if Theme::global(cx).appearance == Appearance::Dark {
        Ink {
            surface: rgb(0x141218),
            on_surface: rgb(0xe6e0e9),
            on_surface_variant: rgb(0xcac4d0),
            primary: rgb(0xd0bcff),
            error: rgb(0xf2b8b5),
            group: rgb(0x211f26),
        }
    } else {
        Ink {
            surface: rgb(0xfef7ff),
            on_surface: rgb(0x1d1b20),
            on_surface_variant: rgb(0x49454f),
            primary: rgb(0x6750a4),
            error: rgb(0xb3261e),
            group: rgb(0xf3edf7),
        }
    }
}

impl ComposedElement for NativeForm {
    fn render(&mut self, _: &mut Window, cx: &mut App) -> AnyElement {
        let ink = ink(cx);
        let sections = std::mem::take(&mut self.sections);
        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(24.))
            .px(px(16.))
            .py(px(8.))
            .bg(ink.surface)
            .children(sections.into_iter().map(|section| {
                let header = section.title.map(|title| {
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .px(px(16.))
                        .pb(px(8.))
                        .child(
                            div()
                                .text_size(px(14.))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(ink.primary)
                                .child(title),
                        )
                        .children(section.header_suffix)
                });
                let description = section.description.map(|text| {
                    div()
                        .px(px(16.))
                        .pb(px(8.))
                        .text_size(px(14.))
                        .text_color(ink.on_surface_variant)
                        .child(text)
                });
                div()
                    .flex()
                    .flex_col()
                    .children(header)
                    .children(description)
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .rounded(px(16.))
                            .overflow_hidden()
                            .bg(ink.group)
                            .children(section.rows.into_iter().map(|row| render_row(row, &ink))),
                    )
            }))
            .into_any_element()
    }
}

fn texts(title: SharedString, subtitle: Option<SharedString>, color: Rgba, ink: &Ink) -> Div {
    div()
        .flex_1()
        .flex()
        .flex_col()
        .child(div().text_size(px(16.)).text_color(color).child(title))
        .children(subtitle.map(|subtitle| {
            div()
                .text_size(px(14.))
                .text_color(ink.on_surface_variant)
                .child(subtitle)
        }))
}

fn render_row(row: FormRow, ink: &Ink) -> AnyElement {
    let FormRow {
        id,
        title,
        subtitle,
        enabled,
        destructive,
        kind,
        ..
    } = row;
    let color = if destructive {
        ink.error
    } else {
        ink.on_surface
    };
    let base = div()
        .id(id)
        .min_h(px(56.))
        .flex()
        .items_center()
        .gap(px(16.))
        .px(px(16.))
        .py(px(8.))
        .when_disabled(!enabled);
    let value = |text: SharedString| {
        div()
            .text_size(px(14.))
            .text_color(ink.on_surface_variant)
            .child(text)
    };
    match kind {
        RowKind::Plain {
            control,
            on_activate,
        } => {
            let row = base
                .child(texts(title, subtitle, color, ink))
                .children(control);
            match on_activate.filter(|_| enabled) {
                Some(on_activate) => row
                    .on_click(move |_, window, cx| on_activate(&(), window, cx))
                    .into_any_element(),
                None => row.into_any_element(),
            }
        }
        RowKind::Switch { on, on_change } => {
            let row = base
                .child(texts(title, subtitle, color, ink))
                .child(value(if on { "On".into() } else { "Off".into() }));
            if enabled {
                row.on_click(move |_, window, cx| on_change(&!on, window, cx))
                    .into_any_element()
            } else {
                row.into_any_element()
            }
        }
        RowKind::Popup {
            items,
            selected,
            on_change,
        } => {
            let count = items.len();
            let row = base
                .child(texts(title, subtitle, color, ink))
                .children(items.get(selected).cloned().map(value));
            if enabled && count > 1 {
                row.on_click(move |_, window, cx| on_change(&((selected + 1) % count), window, cx))
                    .into_any_element()
            } else {
                row.into_any_element()
            }
        }
        RowKind::Entry { text, secure, .. } => base
            .child(texts(title, subtitle, color, ink))
            .child(value(if secure {
                "\u{2022}".repeat(text.chars().count()).into()
            } else {
                text
            }))
            .into_any_element(),
        RowKind::Expander {
            rows,
            expanded,
            on_expand,
        } => {
            let header = base.child(texts(title, subtitle, color, ink));
            let header = match on_expand.filter(|_| enabled) {
                Some(on_expand) => header
                    .on_click(move |_, window, cx| on_expand(&!expanded, window, cx))
                    .into_any_element(),
                None => header.into_any_element(),
            };
            div()
                .flex()
                .flex_col()
                .child(header)
                .children(
                    expanded
                        .then_some(rows)
                        .into_iter()
                        .flatten()
                        .map(|row| render_row(row, ink)),
                )
                .into_any_element()
        }
        RowKind::Button { on_click } => {
            let row = base.justify_center().child(
                div()
                    .text_size(px(16.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(if destructive { ink.error } else { ink.primary })
                    .child(title),
            );
            if enabled {
                row.on_click(move |_, window, cx| on_click(&(), window, cx))
                    .into_any_element()
            } else {
                row.into_any_element()
            }
        }
    }
}

trait Disabled {
    fn when_disabled(self, disabled: bool) -> Self;
}

impl<E: Styled> Disabled for E {
    fn when_disabled(self, disabled: bool) -> Self {
        if disabled { self.opacity(0.38) } else { self }
    }
}
