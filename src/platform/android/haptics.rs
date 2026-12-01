//! Haptics through `View.performHapticFeedback` on the activity's decor view, which plays only
//! when the user's touch feedback setting allows. Android has one failure effect, so `Warning`
//! and `Error` share it.

use crate::core::haptics::Haptic;

/// `HapticFeedbackConstants` values.
mod constant {
    pub const LONG_PRESS: i32 = 0;
    pub const CLOCK_TICK: i32 = 4;
    pub const CONTEXT_CLICK: i32 = 6;
    pub const CONFIRM: i32 = 16;
    pub const REJECT: i32 = 17;
    pub const SEGMENT_TICK: i32 = 26;
    pub const SEGMENT_FREQUENT_TICK: i32 = 27;
}

/// API 34 added the segment ticks.
const UPSIDE_DOWN_CAKE: i32 = 34;

/// The constant `haptic` plays on a device running `sdk`.
pub(crate) fn constant(haptic: Haptic, sdk: i32) -> i32 {
    use constant::*;
    let modern = sdk >= UPSIDE_DOWN_CAKE;
    match haptic {
        Haptic::Selection if modern => SEGMENT_TICK,
        Haptic::Light if modern => SEGMENT_FREQUENT_TICK,
        Haptic::Selection | Haptic::Light => CLOCK_TICK,
        Haptic::Medium => CONTEXT_CLICK,
        Haptic::Heavy => LONG_PRESS,
        Haptic::Success => CONFIRM,
        Haptic::Warning | Haptic::Error => REJECT,
    }
}

#[cfg(target_os = "android")]
pub(crate) fn play(haptic: Haptic, window: &mut gpui::Window, _: &mut gpui::App) {
    let Some(native) = gpui_android::NativeWindow::for_window(window.window_handle()) else {
        return;
    };
    let sdk = native.sdk_int().unwrap_or(0);
    native.perform_haptic(constant(haptic, sdk));
}

/// Android's vibrator needs no warming up.
#[cfg(target_os = "android")]
pub(crate) fn prepare(_: Haptic, _: &mut gpui::Window, _: &mut gpui::App) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selection_ticks_use_the_segment_constants_from_api_34() {
        assert_eq!(constant(Haptic::Selection, 36), constant::SEGMENT_TICK);
        assert_eq!(constant(Haptic::Light, 34), constant::SEGMENT_FREQUENT_TICK);
        assert_eq!(constant(Haptic::Selection, 33), constant::CLOCK_TICK);
        assert_eq!(constant(Haptic::Light, 31), constant::CLOCK_TICK);
    }

    #[test]
    fn outcomes_map_to_confirm_and_reject() {
        assert_eq!(constant(Haptic::Success, 31), constant::CONFIRM);
        assert_eq!(constant(Haptic::Warning, 36), constant::REJECT);
        assert_eq!(constant(Haptic::Error, 36), constant::REJECT);
        assert_eq!(constant(Haptic::Heavy, 36), constant::LONG_PRESS);
    }
}
