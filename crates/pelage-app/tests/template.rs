//! The app template in `templates/app` stays a valid starting point: its manifest loads with the
//! defaults its Cargo.toml gives, and its icons produce every platform's files.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use pelage_app::{Defaults, Manifest, Platform};
use std::path::{Path, PathBuf};

fn template() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../templates/app")
}

#[test]
fn the_template_manifest_loads_and_generates_every_platform() {
    let dir = template();
    let defaults = Defaults::from_cargo_toml(&dir);
    assert_eq!(defaults.executable.as_deref(), Some("hello"));
    let manifest = Manifest::load(&dir.join("NativeApp.toml"), &defaults).unwrap();
    pelage_app::check(&manifest, &dir).unwrap();

    let out = std::env::temp_dir().join(format!("ng-app-template-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&out);
    let written = pelage_app::generate(&manifest, &dir, &out, &Platform::ALL).unwrap();
    assert!(!written.is_empty());
    let _ = std::fs::remove_dir_all(&out);
}
