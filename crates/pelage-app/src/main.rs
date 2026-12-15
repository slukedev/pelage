//! `pelage-app`: check `NativeApp.toml` or generate every platform's files from it.
#![cfg_attr(test, allow(clippy::unwrap_used))]

use pelage_app::{Defaults, Error, Manifest, Platform};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

const HELP: &str = "\
pelage-app: icons and packaging files for every platform from NativeApp.toml

USAGE:
    pelage-app generate [--manifest <path>] [--version <x.y.z>] [--out <dir>] [--platform <name>]...
    pelage-app check [--manifest <path>] [--version <x.y.z>]
    pelage-app --help

COMMANDS:
    generate    Validate the manifest and write <out>/<platform>/... for each platform
    check       Validate the manifest and its icons without writing anything

OPTIONS:
    --manifest <path>    The manifest (default: NativeApp.toml)
    --version <x.y.z>    The app's version when [app] version is missing (default: Cargo.toml's)
    --out <dir>          Output directory (default: target/native-app)
    --platform <name>    macos, ios, windows, linux or android; repeat for several
                         (default: all)
    -h, --help           Show this help

A missing [app] version or executable comes from the Cargo.toml next to the manifest, and
version.workspace = true from the workspace's [workspace.package] version.
";

#[derive(Debug, PartialEq)]
enum Command {
    Help,
    Check {
        manifest: PathBuf,
        version: Option<String>,
    },
    Generate {
        manifest: PathBuf,
        version: Option<String>,
        out: PathBuf,
        platforms: Vec<Platform>,
    },
}

fn parse_args(args: &[String]) -> Result<Command, String> {
    let mut args = args.iter();
    let command = match args.next().map(String::as_str) {
        None | Some("-h" | "--help" | "help") => return Ok(Command::Help),
        Some(command @ ("generate" | "check")) => command,
        Some(other) => return Err(format!("unknown command {other:?}; run with --help")),
    };
    let mut manifest = PathBuf::from("NativeApp.toml");
    let mut version = None;
    let mut out = PathBuf::from("target/native-app");
    let mut platforms = Vec::new();
    while let Some(arg) = args.next() {
        let mut value = |name: &str| {
            args.next()
                .cloned()
                .ok_or_else(|| format!("{name} needs a value"))
        };
        match arg.as_str() {
            "-h" | "--help" => return Ok(Command::Help),
            "--manifest" => manifest = PathBuf::from(value("--manifest")?),
            "--version" => version = Some(value("--version")?),
            "--out" if command == "generate" => out = PathBuf::from(value("--out")?),
            "--platform" if command == "generate" => {
                let name = value("--platform")?;
                platforms.push(name.parse::<Platform>().map_err(|e| e.to_string())?);
            }
            other => {
                return Err(format!(
                    "unknown option {other:?} for {command}; run with --help"
                ));
            }
        }
    }
    if platforms.is_empty() {
        platforms = Platform::ALL.to_vec();
    }
    Ok(match command {
        "check" => Command::Check { manifest, version },
        _ => Command::Generate {
            manifest,
            version,
            out,
            platforms,
        },
    })
}

fn load(manifest: &Path, version: Option<String>) -> Result<(Manifest, PathBuf), Error> {
    let dir = match manifest.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent.to_path_buf(),
        _ => PathBuf::from("."),
    };
    let mut defaults = Defaults::from_cargo_toml(&dir);
    if version.is_some() {
        defaults.version = version;
    }
    let parsed = Manifest::load(manifest, &defaults)?;
    Ok((parsed, dir))
}

fn run(command: Command) -> Result<(), Error> {
    match command {
        Command::Help => print!("{HELP}"),
        Command::Check { manifest, version } => {
            let (parsed, dir) = load(&manifest, version)?;
            pelage_app::check(&parsed, &dir)?;
            println!(
                "{}: {} ({}) is valid",
                manifest.display(),
                parsed.app.name,
                parsed.app.id
            );
        }
        Command::Generate {
            manifest,
            version,
            out,
            platforms,
        } => {
            let (parsed, dir) = load(&manifest, version)?;
            let files = pelage_app::generate(&parsed, &dir, &out, &platforms)?;
            for file in &files {
                println!("{}", out.join(file).display());
            }
        }
    }
    Ok(())
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let command = match parse_args(&args) {
        Ok(command) => command,
        Err(message) => {
            eprintln!("error: {message}");
            return ExitCode::from(2);
        }
    };
    match run(command) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("error: {error}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn no_arguments_shows_help() {
        assert_eq!(parse_args(&[]), Ok(Command::Help));
    }

    #[test]
    fn generate_defaults_to_every_platform() {
        assert_eq!(
            parse_args(&args(&["generate"])),
            Ok(Command::Generate {
                manifest: "NativeApp.toml".into(),
                version: None,
                out: "target/native-app".into(),
                platforms: Platform::ALL.to_vec(),
            })
        );
    }

    #[test]
    fn generate_takes_repeated_platforms() {
        let command = parse_args(&args(&[
            "generate",
            "--platform",
            "ios",
            "--platform",
            "linux",
            "--out",
            "o",
        ]))
        .unwrap();
        assert_eq!(
            command,
            Command::Generate {
                manifest: "NativeApp.toml".into(),
                version: None,
                out: "o".into(),
                platforms: vec![Platform::Ios, Platform::Linux],
            }
        );
    }

    #[test]
    fn version_overrides_cargo_for_both_commands() {
        assert_eq!(
            parse_args(&args(&["check", "--version", "1.2.0"])),
            Ok(Command::Check {
                manifest: "NativeApp.toml".into(),
                version: Some("1.2.0".into()),
            })
        );
        assert!(matches!(
            parse_args(&args(&["generate", "--version", "3.0.0"])),
            Ok(Command::Generate { version: Some(v), .. }) if v == "3.0.0"
        ));
        assert!(parse_args(&args(&["check", "--version"])).is_err());
    }

    #[test]
    fn unknown_platform_is_an_error() {
        assert!(
            parse_args(&args(&["generate", "--platform", "beos"]))
                .unwrap_err()
                .contains("beos")
        );
    }

    #[test]
    fn missing_option_value_is_an_error() {
        assert_eq!(
            parse_args(&args(&["check", "--manifest"])),
            Err("--manifest needs a value".into())
        );
    }

    #[test]
    fn check_refuses_generate_options() {
        assert!(
            parse_args(&args(&["check", "--out", "x"]))
                .unwrap_err()
                .contains("--out")
        );
    }

    #[test]
    fn unknown_command_is_an_error() {
        assert!(
            parse_args(&args(&["build"]))
                .unwrap_err()
                .contains("unknown command")
        );
    }
}
