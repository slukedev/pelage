//! For an app's `build.rs`: validate `NativeApp.toml`, hand its identity to the app, generate
//! the target platform's files and, on Windows with MSVC, link the icon and version resource.
//!
//! ```no_run
//! // build.rs, in `fn main`:
//! pelage_app::build::configure();
//! ```

use crate::error::{Error, Result};
use crate::generate::{self, Platform};
use crate::manifest::{self, Defaults, Manifest};
use std::path::{Path, PathBuf};

/// Environment variables the build sets for the crate being built, read by
/// `pelage::app_info!()`.
pub const ENV_ID: &str = "PELAGE_APP_ID";
/// The app's display name.
pub const ENV_NAME: &str = "PELAGE_APP_NAME";
/// The build number.
pub const ENV_BUILD: &str = "PELAGE_APP_BUILD";
/// The marketing version as the manifest resolved it (it can differ from `CARGO_PKG_VERSION`
/// when `[app] version` is set).
pub const ENV_VERSION: &str = "PELAGE_APP_VERSION";

/// What [`Config::run`] did.
#[derive(Debug)]
#[non_exhaustive]
pub struct Generated {
    /// The validated manifest.
    pub manifest: Manifest,
    /// `<OUT_DIR>/native-app`, holding `<platform>/...`.
    pub out_dir: PathBuf,
    /// The platform generated for, if the target is one the generator knows.
    pub platform: Option<Platform>,
    /// Files written, relative to `out_dir`.
    pub files: Vec<PathBuf>,
}

/// Build script settings. [`configure`] uses the defaults.
#[derive(Clone, Debug, Default)]
pub struct Config {
    manifest: Option<PathBuf>,
    embed_manifest: bool,
    link_resources: Option<bool>,
}

impl Config {
    /// The defaults: `NativeApp.toml` next to `Cargo.toml`, the icon and version resource
    /// linked on Windows MSVC, the application manifest left to GPUI.
    pub fn new() -> Self {
        Self::default()
    }

    /// Reads the manifest at `path` instead, relative to the crate's directory unless absolute.
    pub fn manifest(mut self, path: impl Into<PathBuf>) -> Self {
        self.manifest = Some(path.into());
        self
    }

    /// Links `app.res`, which includes the generated application manifest, instead of
    /// `app-no-manifest.res`.
    ///
    /// Off by default: GPUI's `windows-manifest` feature, on in Pelage's dependency, embeds a
    /// manifest of its own, and two manifests with the same id fail the link. Turn it on only
    /// when nothing else embeds one.
    pub fn embed_manifest(mut self, embed: bool) -> Self {
        self.embed_manifest = embed;
        self
    }

    /// Whether to link the Windows resource into the binaries. Default: on when the target is
    /// Windows with the MSVC linker.
    pub fn link_resources(mut self, link: bool) -> Self {
        self.link_resources = Some(link);
        self
    }

    /// Runs the build step, printing `cargo:` instructions to standard output.
    pub fn run(&self) -> Result<Generated> {
        let env = |key: &str| std::env::var(key).ok();
        let crate_dir =
            PathBuf::from(env("CARGO_MANIFEST_DIR").ok_or_else(|| missing("CARGO_MANIFEST_DIR"))?);
        let out_root = PathBuf::from(env("OUT_DIR").ok_or_else(|| missing("OUT_DIR"))?);
        let target_os = env("CARGO_CFG_TARGET_OS").unwrap_or_default();
        let target_env = env("CARGO_CFG_TARGET_ENV").unwrap_or_default();
        let defaults = Defaults {
            version: env("CARGO_PKG_VERSION"),
            executable: env("CARGO_PKG_NAME"),
        };
        let plan = Plan {
            manifest_path: match &self.manifest {
                Some(path) => crate_dir.join(path),
                None => crate_dir.join(manifest::FILE_NAME),
            },
            out_dir: out_root.join("native-app"),
            platform: Platform::from_target_os(&target_os),
            link_res: self
                .link_resources
                .unwrap_or(target_os == "windows" && target_env == "msvc"),
            embed_manifest: self.embed_manifest,
        };
        let (generated, instructions) = plan.execute(&defaults)?;
        for line in instructions {
            println!("{line}");
        }
        Ok(generated)
    }
}

fn missing(key: &str) -> Error {
    Error::invalid(
        key,
        "is not set; call pelage_app::build from a build script",
    )
}

/// Everything the build step does, with its inputs explicit so tests need no environment.
struct Plan {
    manifest_path: PathBuf,
    out_dir: PathBuf,
    platform: Option<Platform>,
    link_res: bool,
    embed_manifest: bool,
}

impl Plan {
    fn execute(&self, defaults: &Defaults) -> Result<(Generated, Vec<String>)> {
        let mut instructions = vec![format!(
            "cargo:rerun-if-changed={}",
            self.manifest_path.display()
        )];
        let manifest = Manifest::load(&self.manifest_path, defaults)?;
        let manifest_dir = self.manifest_path.parent().unwrap_or(Path::new("."));
        let icon = &manifest.icon;
        for relative in [
            Some(&icon.source),
            icon.dark.as_ref(),
            icon.tinted.as_ref(),
            icon.linux_svg.as_ref(),
        ]
        .into_iter()
        .flatten()
        .chain(&icon.symbols)
        {
            instructions.push(format!(
                "cargo:rerun-if-changed={}",
                manifest_dir.join(relative).display()
            ));
        }
        // Values are validated single-line text, so they cannot break the instruction format.
        instructions.push(format!("cargo:rustc-env={ENV_ID}={}", manifest.app.id));
        instructions.push(format!("cargo:rustc-env={ENV_NAME}={}", manifest.app.name));
        instructions.push(format!(
            "cargo:rustc-env={ENV_BUILD}={}",
            manifest.app.build
        ));
        instructions.push(format!(
            "cargo:rustc-env={ENV_VERSION}={}",
            manifest.app.version.text
        ));

        let files = match self.platform {
            Some(platform) => {
                generate::generate(&manifest, manifest_dir, &self.out_dir, &[platform])?
            }
            None => {
                generate::check(&manifest, manifest_dir)?;
                Vec::new()
            }
        };
        if self.platform == Some(Platform::Windows) && self.link_res {
            let name = if self.embed_manifest {
                "app.res"
            } else {
                "app-no-manifest.res"
            };
            let res = self.out_dir.join("windows").join(name);
            instructions.push(format!("cargo:rustc-link-arg-bins={}", res.display()));
        }
        Ok((
            Generated {
                manifest,
                out_dir: self.out_dir.clone(),
                platform: self.platform,
                files,
            },
            instructions,
        ))
    }
}

/// Runs [`Config::new`]: on any error it prints the message and fails the build.
pub fn configure() -> Generated {
    match Config::new().run() {
        Ok(generated) => generated,
        Err(error) => {
            eprintln!("error: NativeApp.toml: {error}");
            std::process::exit(1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::image::Rgba;

    fn fixture(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("ng-app-build-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("icon.png"),
            Rgba::filled(1024, 1024, [20, 40, 60, 255]).to_png(),
        )
        .unwrap();
        std::fs::write(
            dir.join("NativeApp.toml"),
            "[app]\nname = \"Notes\"\nid = \"com.example.notes\"\nbuild = 7\n\n[icon]\nsource = \"icon.png\"\n",
        )
        .unwrap();
        dir
    }

    fn plan(dir: &Path, platform: Option<Platform>, link_res: bool) -> Plan {
        Plan {
            manifest_path: dir.join("NativeApp.toml"),
            out_dir: dir.join("out/native-app"),
            platform,
            link_res,
            embed_manifest: false,
        }
    }

    fn defaults() -> Defaults {
        Defaults {
            version: Some("0.3.0".into()),
            executable: Some("notes".into()),
        }
    }

    #[test]
    fn sets_the_app_info_environment() {
        let dir = fixture("env");
        let (_, lines) = plan(&dir, None, false).execute(&defaults()).unwrap();
        assert!(lines.contains(&"cargo:rustc-env=PELAGE_APP_ID=com.example.notes".to_string()));
        assert!(lines.contains(&"cargo:rustc-env=PELAGE_APP_NAME=Notes".to_string()));
        assert!(lines.contains(&"cargo:rustc-env=PELAGE_APP_BUILD=7".to_string()));
        assert!(lines.contains(&"cargo:rustc-env=PELAGE_APP_VERSION=0.3.0".to_string()));
    }

    #[test]
    fn reruns_when_the_manifest_or_an_icon_changes() {
        let dir = fixture("rerun");
        let (_, lines) = plan(&dir, None, false).execute(&defaults()).unwrap();
        assert!(lines.contains(&format!(
            "cargo:rerun-if-changed={}",
            dir.join("NativeApp.toml").display()
        )));
        assert!(lines.contains(&format!(
            "cargo:rerun-if-changed={}",
            dir.join("icon.png").display()
        )));
    }

    #[test]
    fn links_the_resource_without_a_manifest_on_windows() {
        let dir = fixture("link");
        let (generated, lines) = plan(&dir, Some(Platform::Windows), true)
            .execute(&defaults())
            .unwrap();
        let res = dir.join("out/native-app/windows/app-no-manifest.res");
        assert!(lines.iter().any(|l| {
            l.strip_prefix("cargo:rustc-link-arg-bins=")
                .is_some_and(|path| Path::new(path) == res)
        }));
        assert!(res.is_file());
        assert!(generated.files.iter().all(|f| f.starts_with("windows")));
    }

    #[test]
    fn links_the_resource_with_the_manifest_when_asked() {
        let dir = fixture("link-manifest");
        let mut plan = plan(&dir, Some(Platform::Windows), true);
        plan.embed_manifest = true;
        let (_, lines) = plan.execute(&defaults()).unwrap();
        assert!(lines.iter().any(|l| {
            l.strip_prefix("cargo:rustc-link-arg-bins=")
                .is_some_and(|path| Path::new(path).ends_with("windows/app.res"))
        }));
    }

    #[test]
    fn does_not_link_when_not_msvc() {
        let dir = fixture("no-link");
        let (_, lines) = plan(&dir, Some(Platform::Windows), false)
            .execute(&defaults())
            .unwrap();
        assert!(!lines.iter().any(|l| l.starts_with("cargo:rustc-link-arg")));
    }

    #[test]
    fn an_unknown_target_only_checks() {
        let dir = fixture("check");
        let (generated, _) = plan(&dir, None, false).execute(&defaults()).unwrap();
        assert!(generated.files.is_empty());
        assert!(!dir.join("out").exists());
    }

    #[test]
    fn a_missing_manifest_fails_with_its_path() {
        let dir = fixture("missing");
        std::fs::remove_file(dir.join("NativeApp.toml")).unwrap();
        let message = plan(&dir, None, false)
            .execute(&defaults())
            .unwrap_err()
            .to_string();
        assert!(message.contains("NativeApp.toml"), "{message}");
    }

    #[test]
    fn an_invalid_icon_fails_the_build() {
        let dir = fixture("bad-icon");
        std::fs::write(dir.join("icon.png"), b"not a png").unwrap();
        let message = plan(&dir, None, false)
            .execute(&defaults())
            .unwrap_err()
            .to_string();
        assert!(message.contains("[icon] source"), "{message}");
    }
}
