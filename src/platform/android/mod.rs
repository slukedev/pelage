//! Android: Material 3 Compose controls hosted over GPUI's surface, from the same shared
//! builders (ADR-003 in the Android design). This first stage builds the library for Android
//! and realizes what the shared layers need to run there; the hosted control layer, its frame
//! batch and the Material feedback arrive in the next stages.

pub(crate) mod batch;
#[cfg(target_os = "android")]
pub(crate) mod dialogs;
#[cfg(target_os = "android")]
pub(crate) mod feedback;
#[cfg(target_os = "android")]
pub(crate) mod root;
#[cfg(target_os = "android")]
mod scroll;
