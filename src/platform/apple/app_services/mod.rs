//! The parts of `pelage::system` that macOS and iOS share, so the two cannot drift: the
//! notification center, the Keychain, the system state, background refresh, and the rules that
//! map their answers. What differs stays with each platform: the app bundle check, the login
//! keychain fallback and the presentation (AppKit or UIKit).

#[cfg(any(target_os = "macos", target_os = "ios"))]
pub(crate) mod background;
#[cfg(any(target_os = "macos", target_os = "ios"))]
pub(crate) mod keychain;
#[cfg(any(target_os = "macos", target_os = "ios"))]
pub(crate) mod notifications;
pub(crate) mod rules;
#[cfg(any(target_os = "macos", target_os = "ios"))]
pub(crate) mod state;
pub(crate) mod state_rules;
