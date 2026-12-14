//! The platform's resolved design tokens, so a component drawn with GPUI sits beside the hosted
//! controls without a `cfg`.

use gpui::{App, BoxShadow, FontWeight, Hsla, Pixels, SharedString, Styled, Window, px};

use super::interaction::Interaction;
use crate::core::motion::{Animation, Easing, Motion};
use crate::core::theme::{Appearance, SystemColor, Theme};
use crate::core::value::ControlSize;

/// Whose design language the tokens come from.
#[derive(Copy, Clone, PartialEq, Eq, Hash, Debug)]
#[non_exhaustive]
pub enum Idiom {
    /// macOS 26.
    Mac,
    /// iOS 26 on iPhone.
    Phone,
    /// Windows 11's Fluent 2, as WinUI 3 draws it.
    Fluent,
    /// GNOME's libadwaita 1.9.
    Adwaita,
    /// KDE Plasma's Breeze.
    Breeze,
    /// Android's Material 3 Expressive.
    Material,
}

/// Distances between things, named by what they separate.
#[derive(Copy, Clone, PartialEq, Debug)]
#[non_exhaustive]
pub struct Spacing {
    /// Between an icon and its label inside one control.
    pub inline: Pixels,
    /// Between controls that belong together, such as a row of buttons.
    pub related: Pixels,
    /// From a container's edge to what it holds.
    pub content: Pixels,
    /// Between groups.
    pub section: Pixels,
    /// From the window's edge to its content.
    pub margin: Pixels,
}

#[derive(Copy, Clone, PartialEq, Debug)]
#[non_exhaustive]
pub struct Radii {
    /// Buttons and fields.
    pub control: Pixels,
    /// Small parts inside a control: a check box, a chip, a thumb's track.
    pub small: Pixels,
    /// Cards and grouped lists.
    pub container: Pixels,
    /// Menus, popovers and dialogs.
    pub overlay: Pixels,
}

/// How the platform marks the control that has keyboard focus.
#[derive(Copy, Clone, PartialEq, Debug)]
#[non_exhaustive]
pub struct FocusRing {
    pub width: Pixels,
    /// How far outside the control's edge the ring starts; negative is inside.
    pub offset: Pixels,
    pub color: Hsla,
    /// A second, inner line in a contrasting colour, as Fluent draws its focus visual.
    pub inner: Option<Hsla>,
    /// The ring eases in from this far further out, as libadwaita's does.
    pub(crate) settle: Option<(Easing, f32)>,
}

/// The opacity of the content colour laid over a control in each state: Material's state
/// layers, Adwaita's `currentColor` mixes, Fluent's subtle fills.
#[derive(Copy, Clone, PartialEq, Debug)]
#[non_exhaustive]
pub struct StateLayers {
    pub hover: f32,
    pub pressed: f32,
    pub selected: f32,
}

/// A card or grouped list: what a stat tile or a custom list sits on.
#[derive(Clone, PartialEq, Debug)]
#[non_exhaustive]
pub struct Container {
    pub background: Hsla,
    pub border: Option<Hsla>,
    /// Where the platform lifts its cards off the window, as libadwaita does.
    pub shadow: Vec<BoxShadow>,
    pub radius: Pixels,
}

/// Text by role. Sizes follow the user's text size where the platform has one.
#[derive(Copy, Clone, PartialEq, Eq, Hash, Debug)]
pub enum TextRole {
    LargeTitle,
    Title,
    /// Emphasized body text: a row's title, a section heading.
    Headline,
    Body,
    /// Secondary text under a title.
    Subheadline,
    Caption,
}

impl TextRole {
    pub const ALL: [TextRole; 6] = [
        TextRole::LargeTitle,
        TextRole::Title,
        TextRole::Headline,
        TextRole::Body,
        TextRole::Subheadline,
        TextRole::Caption,
    ];
}

#[derive(Copy, Clone, PartialEq, Debug)]
#[non_exhaustive]
pub struct TypeStyle {
    pub size: Pixels,
    pub weight: FontWeight,
    pub line_height: Pixels,
}

/// Everything a custom component needs to look native here: the platform's metrics, its focus
/// ring, state layers and motion, and the current appearance and accessibility settings.
///
/// Read it each render with [`Design::current`]; it is a few dozen copies, and it changes when
/// the [`Theme`] does.
#[derive(Clone, PartialEq, Debug)]
#[non_exhaustive]
pub struct Design {
    pub idiom: Idiom,
    pub appearance: Appearance,
    pub high_contrast: bool,
    pub reduced_motion: bool,
    pub reduced_transparency: bool,
    pub font_family: SharedString,
    pub spacing: Spacing,
    pub radius: Radii,
    pub focus_ring: FocusRing,
    pub state: StateLayers,
    pub container: Container,
    pub motion: Motion,
    /// The smallest side a pointer or finger target should have.
    pub min_target: Pixels,
    /// What a disabled control's whole face is dimmed to.
    pub disabled_opacity: f32,
    pub(crate) heights: [Pixels; 5],
    pub(crate) ramp: [TypeStyle; 6],
}

impl Design {
    /// The tokens for the platform this runs on, in the theme the system reports now.
    pub fn current(cx: &App) -> Design {
        crate::platform::kit::design(Theme::global(cx))
    }

    /// The height of a standard control, a button or a field, at `size`.
    pub fn control_height(&self, size: ControlSize) -> Pixels {
        self.heights[size_index(size)]
    }

    pub fn text(&self, role: TextRole) -> TypeStyle {
        self.ramp[role_index(role)]
    }

    /// A semantic colour, resolved as the platform's own controls resolve it.
    pub fn color(&self, color: SystemColor) -> Hsla {
        crate::tokens::system_color(color)
    }

    /// The colour the user picked, or the platform's.
    pub fn accent(&self) -> Hsla {
        crate::tokens::accent()
    }

    /// One device pixel on iPhone, where rules are hairlines; one point elsewhere.
    pub fn hairline(&self, window: &Window) -> Pixels {
        match self.idiom {
            Idiom::Phone => px(1. / window.scale_factor().max(1.)),
            _ => px(1.),
        }
    }

    /// The overlay opacity for `interaction`; nothing while disabled.
    pub fn state_alpha(&self, interaction: Interaction) -> f32 {
        if interaction.disabled {
            0.
        } else if interaction.pressed {
            self.state.pressed
        } else if interaction.hovered {
            self.state.hover
        } else {
            0.
        }
    }

    /// `content` at the opacity `interaction` calls for: lay it over a control's face.
    pub fn state_fill(&self, content: Hsla, interaction: Interaction) -> Hsla {
        content.opacity(self.state_alpha(interaction))
    }

    /// An animation of `easing` starting now. Under Reduce Motion it lands at once and crossfades
    /// for [`CROSSFADE`](crate::CROSSFADE).
    pub fn animation(&self, easing: Easing) -> Animation {
        Animation::new(easing, self.reduced_motion)
    }
}

/// One platform's numbers, before the theme scales and colours them.
pub(crate) struct Table {
    pub idiom: Idiom,
    pub spacing: [f32; 5],
    pub radius: [f32; 4],
    pub heights: [f32; 5],
    /// Size, weight and line height of each [`TextRole`] at the default text size.
    pub ramp: [(f32, FontWeight, f32); 6],
    pub state: [f32; 3],
    pub min_target: f32,
    pub disabled_opacity: f32,
    pub focus: (f32, f32),
    pub settle: Option<(Easing, f32)>,
    pub motion: Motion,
}

/// The colours a platform picks for what has no [`SystemColor`].
pub(crate) struct Ink {
    pub focus: Hsla,
    pub focus_inner: Option<Hsla>,
    pub container: Hsla,
    pub container_border: Option<Hsla>,
    pub container_shadow: Vec<BoxShadow>,
}

impl Design {
    /// `text_scale` multiplies the ramp: the user's text size over the platform's default.
    pub(crate) fn assemble(table: Table, ink: Ink, theme: &Theme, text_scale: f32) -> Design {
        let scale = if text_scale.is_finite() {
            text_scale.clamp(0.5, 4.)
        } else {
            1.
        };
        let [inline, related, content, section, margin] = table.spacing.map(px);
        let [control, small, container, overlay] = table.radius.map(px);
        let [hover, pressed, selected] = table.state;
        Design {
            idiom: table.idiom,
            appearance: theme.appearance,
            high_contrast: theme.high_contrast,
            reduced_motion: theme.reduced_motion,
            reduced_transparency: theme.reduced_transparency,
            font_family: theme.font_family.clone(),
            spacing: Spacing {
                inline,
                related,
                content,
                section,
                margin,
            },
            radius: Radii {
                control,
                small,
                container,
                overlay,
            },
            focus_ring: FocusRing {
                width: px(table.focus.0),
                offset: px(table.focus.1),
                color: ink.focus,
                inner: ink.focus_inner,
                settle: table.settle,
            },
            state: StateLayers {
                hover,
                pressed,
                selected,
            },
            container: Container {
                background: ink.container,
                border: ink.container_border,
                shadow: ink.container_shadow,
                radius: container,
            },
            motion: table.motion,
            min_target: px(table.min_target),
            disabled_opacity: table.disabled_opacity,
            heights: table.heights.map(px),
            ramp: table.ramp.map(|(size, weight, line)| TypeStyle {
                size: px((size * scale).round()),
                weight,
                line_height: px((line * scale).round()),
            }),
        }
    }
}

fn size_index(size: ControlSize) -> usize {
    match size {
        ControlSize::Mini => 0,
        ControlSize::Small => 1,
        ControlSize::Regular => 2,
        ControlSize::Large => 3,
        ControlSize::ExtraLarge => 4,
    }
}

fn role_index(role: TextRole) -> usize {
    match role {
        TextRole::LargeTitle => 0,
        TextRole::Title => 1,
        TextRole::Headline => 2,
        TextRole::Body => 3,
        TextRole::Subheadline => 4,
        TextRole::Caption => 5,
    }
}

/// Styles from a [`Design`] on any GPUI element.
pub trait DesignStyled: Styled + Sized {
    /// The platform's font at `role`'s size, weight and line height.
    fn text_role(self, design: &Design, role: TextRole) -> Self {
        let style = design.text(role);
        self.font_family(design.font_family.clone())
            .text_size(style.size)
            .font_weight(style.weight)
            .line_height(style.line_height)
    }

    /// A card: the platform's container fill, border and corner radius.
    fn container(self, design: &Design) -> Self {
        let container = &design.container;
        let mut this = self.bg(container.background).rounded(container.radius);
        if let Some(border) = container.border {
            this = this.border_1().border_color(border);
        }
        if !container.shadow.is_empty() {
            this = this.shadow(container.shadow.clone());
        }
        this
    }
}

impl<T: Styled> DesignStyled for T {}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::core::motion::Motion;

    pub(crate) fn ink() -> Ink {
        Ink {
            focus: gpui::blue(),
            focus_inner: None,
            container: gpui::white(),
            container_border: None,
            container_shadow: Vec::new(),
        }
    }

    fn table() -> Table {
        Table {
            idiom: Idiom::Mac,
            spacing: [6., 8., 10., 20., 20.],
            radius: [6., 4., 12., 12.],
            heights: [16., 20., 24., 28., 36.],
            ramp: [(26., FontWeight::NORMAL, 32.); 6],
            state: [0.05, 0.1, 0.1],
            min_target: 28.,
            disabled_opacity: 0.35,
            focus: (3., 0.),
            settle: None,
            motion: Motion::APPLE,
        }
    }

    #[test]
    fn the_ramp_follows_the_users_text_size_and_lands_on_whole_pixels() {
        let theme = Theme::default();
        let design = Design::assemble(table(), ink(), &theme, 1.5);
        let title = design.text(TextRole::LargeTitle);
        assert_eq!(title.size, px(39.));
        assert_eq!(title.line_height, px(48.));
    }

    #[test]
    fn a_broken_text_scale_leaves_the_ramp_alone() {
        let theme = Theme::default();
        for scale in [f32::NAN, f32::INFINITY] {
            let design = Design::assemble(table(), ink(), &theme, scale);
            assert_eq!(design.text(TextRole::Body).size, px(26.));
        }
        let tiny = Design::assemble(table(), ink(), &theme, 0.01);
        assert_eq!(tiny.text(TextRole::Body).size, px(13.));
    }

    #[test]
    fn heights_are_read_by_control_size() {
        let design = Design::assemble(table(), ink(), &Theme::default(), 1.);
        assert_eq!(design.control_height(ControlSize::Mini), px(16.));
        assert_eq!(design.control_height(ControlSize::ExtraLarge), px(36.));
    }

    #[test]
    fn pressing_wins_over_hovering_and_a_disabled_control_shows_neither() {
        let design = Design::assemble(table(), ink(), &Theme::default(), 1.);
        let at = |hovered, pressed, disabled| {
            design.state_alpha(Interaction {
                hovered,
                pressed,
                disabled,
                ..Interaction::default()
            })
        };
        assert_eq!(at(false, false, false), 0.);
        assert_eq!(at(true, false, false), 0.05);
        assert_eq!(at(true, true, false), 0.1);
        assert_eq!(at(true, true, true), 0.);
    }

    #[test]
    fn the_theme_carries_through() {
        let theme = Theme {
            appearance: Appearance::Dark,
            reduced_motion: true,
            ..Theme::default()
        };
        let design = Design::assemble(table(), ink(), &theme, 1.);
        assert_eq!(design.appearance, Appearance::Dark);
        let animation = design.animation(Motion::APPLE.standard);
        let now = std::time::Instant::now();
        assert_eq!(animation.progress(now), 1.);
        assert!(animation.is_done(now + crate::CROSSFADE));
    }
}
