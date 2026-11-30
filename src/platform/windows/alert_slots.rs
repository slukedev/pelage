//! How an alert's buttons fill `ContentDialog`'s three: Primary, Secondary and Close.

use crate::core::alert::{AlertKeys, AlertRole};

/// Each slot's button, by its index in the alert. The `Default` button is Primary, accented and
/// on Return; the `Cancel` button is Close, which Escape also picks, and the default in place of
/// a destructive Primary; the next button in order is
/// Secondary, or Primary when there is no `Default`. A dialog has no room for more: those are
/// left out.
#[derive(Copy, Clone, PartialEq, Eq, Debug, Default)]
pub(crate) struct DialogSlots {
    pub primary: Option<usize>,
    pub secondary: Option<usize>,
    pub close: Option<usize>,
    /// Whether Primary is the accented default; never for a destructive button.
    pub accent: bool,
    /// Whether Close is the default instead: when Primary destroys and nothing else is the
    /// default, Return and the first focus go to the safe choice.
    pub safe_default: bool,
    pub left_out: usize,
}

/// `ContentDialogResult`: None is the Close button or Escape.
#[derive(Copy, Clone, PartialEq, Eq, Debug)]
pub(crate) enum DialogResult {
    None,
    Primary,
    Secondary,
}

impl DialogSlots {
    pub fn of(roles: &[AlertRole]) -> Self {
        let keys = AlertKeys::of(roles.iter().copied());
        let close = keys.cancel;
        let mut others = (0..roles.len()).filter(|index| Some(*index) != close);
        let (primary, secondary) = match keys.default {
            Some(default) => (
                Some(default),
                others.clone().find(|index| *index != default),
            ),
            None => (others.next(), others.next()),
        };
        let shown = [primary, secondary, close].iter().flatten().count();
        let destroys = primary.is_some_and(|index| roles[index] == AlertRole::Destructive);
        Self {
            primary,
            secondary,
            close,
            accent: keys.default.is_some(),
            safe_default: keys.default.is_none() && close.is_some() && destroys,
            left_out: roles.len() - shown,
        }
    }

    pub fn answer(&self, result: DialogResult) -> Option<usize> {
        match result {
            DialogResult::Primary => self.primary,
            DialogResult::Secondary => self.secondary,
            DialogResult::None => self.close,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use AlertRole::*;

    #[test]
    fn default_is_primary_and_cancel_is_close() {
        let slots = DialogSlots::of(&[Cancel, Default]);
        assert_eq!(
            (slots.primary, slots.secondary, slots.close),
            (Some(1), None, Some(0))
        );
        assert!(slots.accent);
        assert_eq!(slots.answer(DialogResult::Primary), Some(1));
        assert_eq!(slots.answer(DialogResult::None), Some(0));
    }

    #[test]
    fn a_lone_ok_is_primary_and_escape_dismisses() {
        let slots = DialogSlots::of(&[Default]);
        assert_eq!(slots.primary, Some(0));
        assert_eq!(slots.answer(DialogResult::None), None);
    }

    #[test]
    fn a_destructive_choice_is_never_accented() {
        let slots = DialogSlots::of(&[Destructive, Cancel]);
        assert_eq!((slots.primary, slots.close), (Some(0), Some(1)));
        assert!(!slots.accent);
        assert!(slots.safe_default);
        assert!(!DialogSlots::of(&[Destructive, Cancel, Default]).safe_default);
        assert!(!DialogSlots::of(&[Destructive]).safe_default);
    }

    #[test]
    fn the_next_button_in_order_is_secondary() {
        let slots = DialogSlots::of(&[Normal, Default, Destructive, Cancel]);
        assert_eq!(
            (slots.primary, slots.secondary, slots.close),
            (Some(1), Some(0), Some(3))
        );
        assert_eq!(slots.left_out, 1);
        assert_eq!(slots.answer(DialogResult::Secondary), Some(0));
    }

    #[test]
    fn without_a_default_the_first_two_others_fill_primary_and_secondary() {
        let slots = DialogSlots::of(&[Normal, Normal, Normal]);
        assert_eq!(
            (slots.primary, slots.secondary, slots.close),
            (Some(0), Some(1), None)
        );
        assert_eq!(slots.left_out, 1);
    }

    #[test]
    fn a_lone_cancel_is_close() {
        let slots = DialogSlots::of(&[Cancel]);
        assert_eq!(
            (slots.primary, slots.secondary, slots.close),
            (None, None, Some(0))
        );
    }
}
