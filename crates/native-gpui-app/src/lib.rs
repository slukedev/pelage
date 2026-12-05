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
//! | Android | launcher icons (legacy, adaptive, themed), the notification icon, `strings.xml`, a manifest fragment, `app.properties` |
//!
//! From a build script use [`build::configure`]; from the command line run
//! `cargo run -p native-gpui-app -- generate`. Output is deterministic: the same manifest and
//! icons give the same bytes.
//!
//! ```no_run
//! use native_gpui_app::{Defaults, Manifest, Platform};
//! use std::path::Path;
//!
//! let manifest = Manifest::load(Path::new("NativeApp.toml"), &Defaults::from_cargo_toml(Path::new(".")))?;
//! let files = native_gpui_app::generate(&manifest, Path::new("."), Path::new("target/native-app"), &Platform::ALL)?;
//! # Ok::<(), native_gpui_app::Error>(())
//! ```
#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used))]

pub mod build;
mod error;
pub mod escape;
mod generate;
pub mod icns;
pub mod ico;
pub mod image;
pub mod manifest;
mod output;
mod platforms;
pub mod plist;
pub mod res;
mod svg;
pub mod validate;

pub use error::{Error, Result};
pub use generate::{Platform, check, generate};
pub use manifest::{Defaults, Manifest};
