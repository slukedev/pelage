//! What an alert asks: its tone, its buttons and the keys that pick them.

#[derive(Copy, Clone, PartialEq, Eq, Hash, Debug, Default)]
pub enum AlertStyle {
    #[default]
    Informational,
    Warning,
    /// The action cannot be undone: macOS badges the icon, the others tint the tone.
    Critical,
}

/// What a button does in its alert. Return picks the `Default` button and Escape the `Cancel`.
#[derive(Copy, Clone, PartialEq, Eq, Hash, Debug, Default)]
pub enum AlertRole {
    Default,
    Cancel,
    /// Deletes, discards or otherwise loses something: drawn in the platform's warning tone.
    Destructive,
    #[default]
    Normal,
}

/// Which buttons the keyboard reaches: the first `Default` for Return, the first `Cancel` for
/// Escape. A destructive button is never the default, whatever its order.
#[derive(Copy, Clone, PartialEq, Eq, Debug, Default)]
pub struct AlertKeys {
    pub default: Option<usize>,
    pub cancel: Option<usize>,
}

impl AlertKeys {
    pub fn of(roles: impl IntoIterator<Item = AlertRole>) -> Self {
        let mut keys = Self::default();
        for (index, role) in roles.into_iter().enumerate() {
            match role {
                AlertRole::Default if keys.default.is_none() => keys.default = Some(index),
                AlertRole::Cancel if keys.cancel.is_none() => keys.cancel = Some(index),
                _ => {}
            }
        }
        keys
    }
}

/// The button Return picks: the `Default` one; without one, `Cancel` when a button destroys, so
/// Return never picks the loss. Otherwise Return picks nothing.
pub fn return_button(roles: &[AlertRole]) -> Option<usize> {
    let keys = AlertKeys::of(roles.iter().copied());
    keys.default.or(keys
        .cancel
        .filter(|_| roles.contains(&AlertRole::Destructive)))
}

/// A chosen button's index, checked against how many there are: a platform's answer is untrusted.
pub fn chosen(index: Option<usize>, buttons: usize) -> Option<usize> {
    index.filter(|index| *index < buttons)
}

#[cfg(test)]
mod tests {
    use super::*;
    use AlertRole::*;

    #[test]
    fn return_and_escape_reach_the_first_of_their_roles() {
        let keys = AlertKeys::of([Normal, Cancel, Default, Default, Cancel]);
        assert_eq!(keys.default, Some(2));
        assert_eq!(keys.cancel, Some(1));
    }

    #[test]
    fn a_destructive_button_is_never_the_default() {
        assert_eq!(AlertKeys::of([Destructive, Cancel]).default, None);
        assert_eq!(AlertKeys::of([Destructive, Cancel]).cancel, Some(1));
    }

    #[test]
    fn return_picks_the_safe_choice_over_a_loss() {
        assert_eq!(return_button(&[Destructive, Cancel]), Some(1));
        assert_eq!(return_button(&[Destructive, Cancel, Default]), Some(2));
        assert_eq!(return_button(&[Normal, Cancel]), None);
        assert_eq!(return_button(&[Destructive]), None);
        assert_eq!(return_button(&[Default]), Some(0));
    }

    #[test]
    fn no_buttons_no_keys() {
        assert_eq!(AlertKeys::of([]), AlertKeys::default());
    }

    #[test]
    fn an_out_of_range_answer_is_dismissal() {
        assert_eq!(chosen(Some(1), 2), Some(1));
        assert_eq!(chosen(Some(2), 2), None);
        assert_eq!(chosen(None, 2), None);
    }

    mod properties {
        use proptest::prelude::*;

        use super::*;

        fn roles() -> impl Strategy<Value = Vec<AlertRole>> {
            let role = prop_oneof![Just(Default), Just(Cancel), Just(Destructive), Just(Normal)];
            prop::collection::vec(role, 0..8)
        }

        proptest! {
            /// Return and Escape reach the first button of their role, in range, and Return
            /// never reaches a destructive button.
            #[test]
            fn the_keys_reach_the_first_of_their_role_and_never_a_loss(roles in roles()) {
                let keys = AlertKeys::of(roles.iter().copied());
                prop_assert_eq!(keys.default, roles.iter().position(|role| *role == Default));
                prop_assert_eq!(keys.cancel, roles.iter().position(|role| *role == Cancel));
                if let Some(index) = return_button(&roles) {
                    prop_assert!(index < roles.len());
                    prop_assert_ne!(roles[index], Destructive);
                }
            }

            /// Whatever index a platform answers, only a real button is chosen.
            #[test]
            fn only_a_real_button_is_chosen(index in prop::option::of(any::<usize>()), buttons in 0usize..8) {
                let picked = chosen(index, buttons);
                prop_assert!(picked.is_none_or(|index| index < buttons));
                prop_assert!(picked.is_none() || picked == index);
            }
        }
    }
}
