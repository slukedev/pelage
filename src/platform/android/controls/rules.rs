//! Which Material 3 Expressive button a shared button becomes (design 4.1). Pure, so the mapping
//! is tested on any host.

use crate::controls::button::ButtonBezel;
use crate::core::value::ControlSize;

/// The button composable Kotlin draws, sent as `Prop::ButtonKind`. Kotlin's `ButtonKind` mirrors
/// these values.
#[derive(Copy, Clone, PartialEq, Eq, Debug)]
#[repr(i32)]
pub(crate) enum ButtonKind {
    Filled = 0,
    Tonal = 1,
    Outlined = 2,
    Text = 3,
    /// Standard icon button: no container until selected.
    Icon = 4,
    FilledIcon = 5,
    TonalIcon = 6,
    OutlinedIcon = 7,
    /// An assist chip, Android's badge-like button.
    Chip = 8,
    /// An icon button with `expand_more`, turned half way when on.
    Disclosure = 9,
    /// A text button with a trailing `expand_more`.
    PushDisclosure = 10,
    /// An icon button with the `help` symbol.
    Help = 11,
}

/// `default` is Android's high-emphasis filled button; everything else that stands on its own
/// is the medium-emphasis tonal one, as iOS's default is tinted. Bars take text and icon buttons.
pub(crate) fn button_kind(
    bezel: ButtonBezel,
    default: bool,
    has_title: bool,
    has_symbol: bool,
) -> ButtonKind {
    let icon_only = has_symbol && !has_title;
    match bezel {
        ButtonBezel::Automatic
        | ButtonBezel::Push
        | ButtonBezel::FlexiblePush
        | ButtonBezel::Glass => match (default, icon_only) {
            (true, true) => ButtonKind::FilledIcon,
            (true, false) => ButtonKind::Filled,
            (false, true) => ButtonKind::TonalIcon,
            (false, false) => ButtonKind::Tonal,
        },
        ButtonBezel::Toolbar | ButtonBezel::AccessoryBar | ButtonBezel::AccessoryBarAction => {
            if icon_only {
                ButtonKind::Icon
            } else {
                ButtonKind::Text
            }
        }
        ButtonBezel::Circular => {
            if has_symbol {
                ButtonKind::TonalIcon
            } else {
                ButtonKind::Tonal
            }
        }
        ButtonBezel::SmallSquare => {
            if icon_only {
                ButtonKind::OutlinedIcon
            } else {
                ButtonKind::Outlined
            }
        }
        ButtonBezel::HelpButton => ButtonKind::Help,
        ButtonBezel::Badge => ButtonKind::Chip,
        ButtonBezel::Disclosure => ButtonKind::Disclosure,
        ButtonBezel::PushDisclosure => ButtonKind::PushDisclosure,
    }
}

/// The ordinal Kotlin reads as `Prop::ControlSize`: `Mini` = 0 up to `ExtraLarge` = 4.
pub(crate) fn control_size(size: ControlSize) -> i32 {
    match size {
        ControlSize::Mini => 0,
        ControlSize::Small => 1,
        ControlSize::Regular => 2,
        ControlSize::Large => 3,
        ControlSize::ExtraLarge => 4,
    }
}

/// A `char` range as the UTF-16 offsets Compose selects with, clamped to the text.
pub(crate) fn utf16_range(text: &str, chars: &std::ops::Range<usize>) -> (i32, i32) {
    let offset = |at: usize| -> i32 {
        let units: usize = text.chars().take(at).map(char::len_utf16).sum();
        i32::try_from(units).unwrap_or(i32::MAX)
    };
    let (start, end) = (offset(chars.start), offset(chars.end));
    (start.min(end), end.max(start))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_default_button_is_filled_and_the_rest_tonal() {
        assert_eq!(
            button_kind(ButtonBezel::Automatic, true, true, false),
            ButtonKind::Filled
        );
        assert_eq!(
            button_kind(ButtonBezel::Push, false, true, false),
            ButtonKind::Tonal
        );
        assert_eq!(
            button_kind(ButtonBezel::Glass, false, false, true),
            ButtonKind::TonalIcon
        );
        assert_eq!(
            button_kind(ButtonBezel::Glass, true, false, true),
            ButtonKind::FilledIcon
        );
    }

    #[test]
    fn bar_buttons_are_text_or_icon_buttons() {
        assert_eq!(
            button_kind(ButtonBezel::Toolbar, false, false, true),
            ButtonKind::Icon
        );
        assert_eq!(
            button_kind(ButtonBezel::AccessoryBar, false, true, true),
            ButtonKind::Text
        );
    }

    #[test]
    fn special_bezels_keep_their_meaning() {
        assert_eq!(
            button_kind(ButtonBezel::SmallSquare, false, false, true),
            ButtonKind::OutlinedIcon
        );
        assert_eq!(
            button_kind(ButtonBezel::HelpButton, false, true, false),
            ButtonKind::Help
        );
        assert_eq!(
            button_kind(ButtonBezel::Badge, false, true, false),
            ButtonKind::Chip
        );
        assert_eq!(
            button_kind(ButtonBezel::Disclosure, false, true, false),
            ButtonKind::Disclosure
        );
    }

    #[test]
    fn a_selection_in_characters_becomes_utf16_offsets() {
        assert_eq!(utf16_range("héllo", &(1..3)), (1, 3));
        // The emoji is two UTF-16 units.
        assert_eq!(utf16_range("a😀b", &(0..3)), (0, 4));
        assert_eq!(utf16_range("ab", &(5..9)), (2, 2));
    }
}
