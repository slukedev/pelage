//! Pure Material decisions the Android realizer makes, compiled everywhere so their tests run on
//! any host: where an alert's buttons go, what a form row is, how long a snackbar stays, and
//! where a released sheet settles.

use crate::core::alert::{AlertKeys, AlertRole};

/// Material lays a dialog's actions out at its end: the dismissive one left of the confirming
/// one. Cancel buttons come first, then the plain ones, then default and destructive at the
/// end, each group in the order it was added. Returns indices into `roles`, in display order.
pub(crate) fn alert_order(roles: &[AlertRole]) -> Vec<usize> {
    let rank = |role: AlertRole| match role {
        AlertRole::Cancel => 0,
        AlertRole::Normal => 1,
        AlertRole::Default | AlertRole::Destructive => 2,
    };
    let mut order: Vec<usize> = (0..roles.len()).collect();
    order.sort_by_key(|index| rank(roles[*index]));
    order
}

/// The role names Kotlin styles buttons by.
pub(crate) fn alert_role_name(role: AlertRole) -> &'static str {
    match role {
        AlertRole::Default => "default",
        AlertRole::Cancel => "cancel",
        AlertRole::Destructive => "destructive",
        AlertRole::Normal => "normal",
    }
}

/// Where Back and a tap outside land, in display order: the cancel button, if there is one.
pub(crate) fn alert_cancel_display(roles: &[AlertRole], order: &[usize]) -> Option<usize> {
    let cancel = AlertKeys::of(roles.iter().copied()).cancel?;
    order.iter().position(|index| *index == cancel)
}

/// What a form row is, as Kotlin's `FormList` draws it (`Prop::RowStyle`).
#[derive(Copy, Clone, PartialEq, Eq, Debug)]
#[repr(i32)]
pub(crate) enum RowStyle {
    /// A title with an optional trailing control; a chevron when it leads somewhere.
    Plain = 0,
    Switch = 1,
    Popup = 2,
    Entry = 3,
    SecureEntry = 4,
    Expander = 5,
    Button = 6,
}

/// Where a released sheet goes, as a fraction of its tallest detent: `stops` are its detents
/// the same way, smallest first, and 0 is gone. A fling moves one stop in its direction (down
/// from the lowest dismisses); a slow release settles on the nearest stop, or dismisses below
/// half the lowest. A sheet that is not `dismissible` never goes below its lowest stop.
pub(crate) fn sheet_release(
    at: f32,
    velocity: f32,
    fling: f32,
    stops: &[f32],
    dismissible: bool,
) -> f32 {
    let Some(&lowest) = stops.first() else {
        return 0.;
    };
    let floor = |to: f32| if dismissible { to } else { to.max(lowest) };
    if velocity > fling {
        return floor(
            stops
                .iter()
                .rev()
                .copied()
                .find(|s| *s < at - 0.01)
                .unwrap_or(0.),
        );
    }
    if velocity < -fling {
        return stops
            .iter()
            .copied()
            .find(|s| *s > at + 0.01)
            .unwrap_or(stops[stops.len() - 1]);
    }
    if at < lowest / 2. {
        return floor(0.);
    }
    stops
        .iter()
        .copied()
        .min_by(|a, b| (a - at).abs().total_cmp(&(b - at).abs()))
        .unwrap_or(lowest)
}

/// A tap on the drag handle: the next taller stop, or back to the lowest from the top.
pub(crate) fn sheet_tap(at: f32, stops: &[f32]) -> f32 {
    stops
        .iter()
        .copied()
        .find(|s| *s > at + 0.01)
        .or_else(|| stops.first().copied())
        .unwrap_or(at)
}

/// Four fields per swipe action, leading ones first: side, title, Material symbol, tone.
#[cfg(any(target_os = "android", test))]
pub(crate) fn swipe_fields(swipe: &crate::controls::form::Swipes) -> Vec<String> {
    swipe
        .leading
        .iter()
        .map(|action| ("leading", action))
        .chain(swipe.trailing.iter().map(|action| ("trailing", action)))
        .flat_map(|(side, action)| {
            let tone = if action.destructive {
                "destructive".to_owned()
            } else {
                action
                    .tint
                    .map(|tint| super::batch::argb(tint).to_string())
                    .unwrap_or_default()
            };
            [
                side.to_owned(),
                action.title.to_string(),
                action
                    .symbol
                    .as_deref()
                    .map(super::controls::symbols::material_name)
                    .unwrap_or_default()
                    .to_owned(),
                tone,
            ]
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use AlertRole::*;

    #[test]
    fn the_dismissive_action_sits_left_of_the_confirming_one() {
        assert_eq!(alert_order(&[Default, Cancel]), vec![1, 0]);
        assert_eq!(alert_order(&[Destructive, Cancel]), vec![1, 0]);
        assert_eq!(alert_order(&[Cancel, Default]), vec![0, 1]);
    }

    #[test]
    fn plain_buttons_go_between_and_keep_their_order() {
        assert_eq!(
            alert_order(&[Default, Normal, Cancel, Normal]),
            vec![2, 1, 3, 0]
        );
    }

    #[test]
    fn back_lands_on_the_cancel_button_wherever_it_is_shown() {
        let roles = [Destructive, Normal, Cancel];
        let order = alert_order(&roles);
        assert_eq!(alert_cancel_display(&roles, &order), Some(0));
        assert_eq!(order[0], 2);
        assert_eq!(alert_cancel_display(&[Default], &[0]), None);
    }

    #[test]
    fn swipe_actions_write_leading_first_with_their_tone() {
        let swipe = crate::controls::form::Swipes {
            leading: vec![crate::controls::swipe_action("Complete", |_, _| {}).symbol("checkmark")],
            trailing: vec![
                crate::controls::swipe_action("Delete", |_, _| {}).destructive(),
                crate::controls::swipe_action("More", |_, _| {}),
            ],
        };
        let fields = swipe_fields(&swipe);
        assert_eq!(fields.len(), 12);
        assert_eq!(fields[..4], ["leading", "Complete", "check", ""]);
        assert_eq!(fields[4..8], ["trailing", "Delete", "", "destructive"]);
        assert_eq!(fields[8..], ["trailing", "More", "", ""]);
    }

    #[test]
    fn a_released_sheet_settles_on_the_nearest_detent() {
        let stops = [0.5, 1.];
        assert_eq!(sheet_release(0.8, 0., 1000., &stops, true), 1.);
        assert_eq!(sheet_release(0.6, 0., 1000., &stops, true), 0.5);
        assert_eq!(sheet_release(0.2, 0., 1000., &stops, true), 0.);
        assert_eq!(sheet_release(0.2, 0., 1000., &stops, false), 0.5);
    }

    #[test]
    fn a_fling_moves_one_detent_and_down_from_the_lowest_dismisses() {
        let stops = [0.5, 1.];
        assert_eq!(sheet_release(0.95, 2000., 1000., &stops, true), 0.5);
        assert_eq!(sheet_release(0.5, 2000., 1000., &stops, true), 0.);
        assert_eq!(sheet_release(0.5, 2000., 1000., &stops, false), 0.5);
        assert_eq!(sheet_release(0.55, -2000., 1000., &stops, true), 1.);
        assert_eq!(sheet_release(1., -2000., 1000., &stops, true), 1.);
    }

    #[test]
    fn a_tap_on_the_handle_steps_up_then_wraps() {
        let stops = [0.5, 1.];
        assert_eq!(sheet_tap(0.5, &stops), 1.);
        assert_eq!(sheet_tap(1., &stops), 0.5);
        assert_eq!(sheet_tap(1., &[1.]), 1.);
    }
}
