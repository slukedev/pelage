use gpui::{App, Window};

pub use crate::core::haptics::Haptic;
use crate::platform::haptics;

/// Plays `haptic` now. iPhone and Android; a no-op where there are no haptics.
pub fn haptic(haptic: Haptic, window: &mut Window, cx: &mut App) {
    haptics::play(haptic, window, cx);
}

/// Wakes the haptic engine for `haptic`, so a `haptic` call soon after plays without delay:
/// call it when a touch begins that may end in one.
pub fn prepare_haptic(haptic: Haptic, window: &mut Window, cx: &mut App) {
    haptics::prepare(haptic, window, cx);
}
