//! `AdwBanner`: the title centered in a gray strip, its button at the end, or under the title
//! once both no longer fit side by side. Revealing slides it down, as its `GtkRevealer` does.

use gpui::{
    AnyElement, App, FontWeight, InteractiveElement, IntoElement, ParentElement, Pixels, Role,
    SharedString, StatefulInteractiveElement, Styled, TextRun, Window, div, font,
    prelude::FluentBuilder, px, relative,
};

use super::action::{Face, TextButton, text_button};
use super::button::{Look, blend};
use super::{keyed, text_base};
use crate::controls::NativeBanner;
use crate::controls::banner::Reveal;
use crate::core::element::{ComposedElement, composed_element};
use crate::core::motion::{Easing, Motion};
use crate::platform::linux::popover;
use crate::platform::linux::style::{Palette, hsla, palette};
use crate::platform::linux::tokens::adwaita::metrics as m;
use crate::platform::linux::tokens::rgb;

/// adw-banner.c:15-21.
const HORZ_SPACING: f32 = 6.;
const HORZ_SPACING_CENTERED: f32 = 36.;
const VERT_SPACING: f32 = 9.;
const HORZ_PADDING: f32 = 6.;
const VERT_PADDING: f32 = 6.;
const BUTTON_HORZ_MIN_WIDTH: f32 = 84.;
const BUTTON_VERT_MIN_WIDTH: f32 = 160.;
/// adw-banner.ui: the title wraps to at most three lines, then ends in an ellipsis.
const TITLE_LINES: usize = 3;
/// `_toolbars.scss`: `banner > revealer > widget { padding: 6px }`.
const PADDING: f32 = 6.;
/// `--banner-color`, mixed 30% into the window background, 15% in a backdrop window.
const BANNER_COLOR: u32 = rgb(0x7d7d83);
const MIX: f32 = 0.30;
const MIX_BACKDROP: f32 = 0.15;
/// `:backdrop > label, > button { filter: opacity(.5) }`.
const BACKDROP_CONTENT: f32 = 0.5;

/// How the title and the button share the strip, decided as `measure_content` and
/// `allocate_content` decide it.
#[derive(Copy, Clone, PartialEq, Debug)]
pub(crate) enum Arrangement {
    /// No button: the title centered, with padding all round when it fits with it.
    Alone { padded: bool },
    /// The button at the end; the title centered over the whole strip when that leaves room on
    /// both sides, else at the start.
    Beside { centered: bool },
    /// The title over the button, both centered.
    Stacked,
}

/// `width` is the strip's content width; `title` and `button` their natural widths.
pub(crate) fn arrange(width: f32, title: f32, button: Option<f32>) -> Arrangement {
    let Some(button) = button else {
        return Arrangement::Alone {
            padded: title <= width - HORZ_PADDING * 2.,
        };
    };
    let button = button.max(BUTTON_HORZ_MIN_WIDTH);
    if HORZ_PADDING + title + HORZ_SPACING + button > width {
        Arrangement::Stacked
    } else {
        Arrangement::Beside {
            centered: title + (button + HORZ_SPACING_CENTERED) * 2. <= width,
        }
    }
}

struct State {
    width: Pixels,
    reveal: Reveal,
    height: Pixels,
}

/// `GtkRevealer`'s slide: 250 ms, ease-out-cubic.
const SLIDE: Easing = Motion::ADWAITA.standard;

fn text_width(
    text: &SharedString,
    size: Pixels,
    weight: FontWeight,
    p: &Palette,
    w: &Window,
) -> f32 {
    let mut face = font(p.font_family.clone());
    face.weight = weight;
    let run = TextRun {
        len: text.len(),
        font: face,
        color: p.fg,
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let line = w.text_system().shape_line(text.clone(), size, &[run], None);
    f32::from(line.width).ceil()
}

impl ComposedElement for NativeBanner {
    fn render(&mut self, window: &mut Window, cx: &mut App) -> AnyElement {
        let p = palette();
        let revealed = self.revealed;
        let state = keyed(window, cx, |_| State {
            width: px(0.),
            reveal: Reveal::new(revealed),
            height: px(0.),
        });
        let now = state
            .read(cx)
            .reveal
            .progress(SLIDE, p.reduced_motion, window);
        state.update(cx, |state, _| state.reveal.set(revealed, now));
        let progress = state
            .read(cx)
            .reveal
            .progress(SLIDE, p.reduced_motion, window);
        let read = state.read(cx);
        let (width, height) = (f32::from(read.width), read.height);
        if state.read(cx).reveal.gone(progress) {
            return div().id(self.id.clone()).w_full().into_any_element();
        }

        let active = window.is_window_active();
        let fill = blend(
            p.window_bg,
            hsla(BANNER_COLOR).opacity(if active { MIX } else { MIX_BACKDROP }),
        );
        let weight = FontWeight::BOLD;
        let title_width = text_width(&self.title, p.font_size, weight, &p, window);
        let button_width = self.button.as_ref().map(|label| {
            text_width(label, p.font_size, weight, &p, window) + 2. * m::TEXT_BUTTON_PAD_X
        });
        let content = (width - 2. * PADDING).max(0.);
        let arrangement = if width > 0. {
            arrange(content, title_width, button_width)
        } else {
            arrange(f32::INFINITY, title_width, button_width)
        };

        let title = div()
            .min_w_0()
            .font_weight(weight)
            .line_height(relative(1.2))
            .line_clamp(TITLE_LINES)
            .text_ellipsis()
            .child(self.title.clone());
        let button = self.button.clone().map(|label| {
            let look = if self.suggested {
                Look::Suggested
            } else {
                Look::Raised
            };
            text_button(
                TextButton {
                    id: (self.id.clone(), "button").into(),
                    label,
                    face: Face::Text,
                    look,
                    handler: self.on_button.clone(),
                },
                &p,
                window,
                cx,
            )
        });

        let body = match (arrangement, button) {
            (Arrangement::Stacked, Some(button)) => div()
                .flex()
                .flex_col()
                .items_center()
                .gap(px(VERT_SPACING))
                .py(px(VERT_PADDING))
                .child(title.px(px(HORZ_PADDING)).text_center())
                .child(
                    div()
                        .flex()
                        .justify_center()
                        .min_w(px(BUTTON_VERT_MIN_WIDTH))
                        .child(button),
                ),
            (Arrangement::Beside { centered }, Some(button)) => {
                let side = button_width.unwrap_or(0.).max(BUTTON_HORZ_MIN_WIDTH);
                div()
                    .relative()
                    .flex()
                    .items_center()
                    .min_h(px(m::BUTTON_HEIGHT))
                    .map(|this| {
                        if centered {
                            this.child(
                                title
                                    .flex_1()
                                    .text_center()
                                    .mx(px(side + HORZ_SPACING_CENTERED)),
                            )
                        } else {
                            this.child(title.flex_1().ml(px(HORZ_PADDING)).mr(px(HORZ_SPACING)))
                        }
                    })
                    .child(
                        div()
                            .absolute()
                            .right_0()
                            .top_0()
                            .bottom_0()
                            .flex()
                            .items_center()
                            .child(div().min_w(px(BUTTON_HORZ_MIN_WIDTH)).flex().child(button)),
                    )
            }
            (Arrangement::Alone { .. }, _) | (_, None) => {
                let padded = matches!(arrangement, Arrangement::Alone { padded: true });
                div()
                    .flex()
                    .justify_center()
                    .when(padded, |this| this.p(px(HORZ_PADDING)))
                    .child(title.text_center())
            }
        };

        let store = state.clone();
        let content = text_base(div(), &p)
            .relative()
            .flex_none()
            .w_full()
            .p(px(PADDING))
            .text_color(p.fg)
            .when(!active, |this| this.opacity(BACKDROP_CONTENT))
            .child(body)
            .child(popover::track_bounds(move |bounds, window, cx| {
                let read = store.read(cx);
                if read.width != bounds.size.width || read.height != bounds.size.height {
                    store.update(cx, |state, _| {
                        state.width = bounds.size.width;
                        state.height = bounds.size.height;
                    });
                    window.refresh();
                }
            }));

        div()
            .id(self.id.clone())
            .role(Role::Group)
            .aria_label(self.title.clone())
            .w_full()
            .overflow_hidden()
            .bg(fill)
            .when(progress < 1., |this| {
                this.h(height * progress).flex().flex_col().justify_end()
            })
            .child(content)
            .into_any_element()
    }
}

composed_element!(NativeBanner);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_button_that_fits_sits_beside_a_centered_title() {
        assert_eq!(
            arrange(800., 200., Some(70.)),
            Arrangement::Beside { centered: true }
        );
    }

    #[test]
    fn a_title_too_wide_to_center_starts_at_the_edge() {
        assert_eq!(
            arrange(400., 200., Some(90.)),
            Arrangement::Beside { centered: false }
        );
    }

    #[test]
    fn a_button_that_does_not_fit_goes_under_the_title() {
        assert_eq!(arrange(300., 220., Some(90.)), Arrangement::Stacked);
    }

    #[test]
    fn a_short_button_counts_as_its_minimum_width() {
        // 6 + 200 + 6 + 84 = 296: fits at 296, not at 295, though the label is 40 wide.
        assert!(matches!(
            arrange(296., 200., Some(40.)),
            Arrangement::Beside { .. }
        ));
        assert_eq!(arrange(295., 200., Some(40.)), Arrangement::Stacked);
    }

    #[test]
    fn a_title_alone_is_padded_only_when_it_fits_with_the_padding() {
        assert_eq!(
            arrange(300., 280., None),
            Arrangement::Alone { padded: true }
        );
        assert_eq!(
            arrange(300., 295., None),
            Arrangement::Alone { padded: false }
        );
    }
}
