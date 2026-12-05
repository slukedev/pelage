//! One place to set up a NativeGPUI app: `NativeApp.toml` describes the app (name, id, version,
//! icon, URL schemes, document types, permission strings) and the generator writes every
//! platform's icons and packaging files from it.
//!
//! | Platform | Files |
//! |---|---|
//! | macOS | `AppIcon.icns`, `Info.plist` |
//! | iOS | `Assets.xcassets` (single-size icon with dark and tinted appearances), bundle-ready PNGs, `Info.plist` |
//! | Windows | `app.ico`, `app.manifest`, `app.rc`, `app.res`, MSIX `AppxManifest.xml` and assets |
//! | Linux | `<id>.desktop`, `<id>.metainfo.xml`, hicolor icons, a shared-mime-info package |
//! | Android | launcher icons (legacy, adaptive, themed), `strings.xml`, a manifest fragment, `app.properties` |
//!
//! The generator and its build-script helper build on these; from the command line run
//! `cargo run -p native-gpui-app -- generate`. Output is deterministic: the same manifest and
//! icons give the same bytes.
//!
#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used))]

mod error;
pub mod escape;
pub mod icns;
pub mod ico;
pub mod image;
pub mod manifest;
#[allow(dead_code)]
mod output;
pub mod plist;
pub mod res;
pub mod validate;

pub use error::{Error, Result};
pub use manifest::{Defaults, Manifest};
