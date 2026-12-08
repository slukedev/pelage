//! `native-gpui-app`: check `NativeApp.toml` or generate every platform's files from it.
#![cfg_attr(test, allow(clippy::unwrap_used))]

use native_gpui_app::{Defaults, Error, Manifest, Platform};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

const HELP: &str = "\
native-gpui-app: icons and packaging files for every platform from NativeApp.toml

USAGE:
    native-gpui-app generate [--manifest <path>] [--out <dir>] [--platform <name>]...
    native-gpui-app check [--manifest <path>]
    native-gpui-app --help

COMMANDS:
    generate    Validate the manifest and write <out>/<platform>/... for each platform
    check       Validate the manifest and its icons without writing anything

OPTIONS:
    --manifest <path>    The manifest (default: NativeApp.toml)
    --out <dir>          Output directory (default: target/native-app)
    --platform <name>    macos, ios, windows, linux or android; repeat for several
                         (default: all)
    -h, --help           Show this help

A missing [app] version or executable comes from the Cargo.toml next to the manifest.
";

#[derive(Debug, PartialEq)]
enum Command {
    Help,
    Check {
        manifest: PathBuf,
    },
    Generate {
        manifest: PathBuf,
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
        "check" => Command::Check { manifest },
        _ => Command::Generate {
            manifest,
            out,
            platforms,
        },
    })
}

fn load(manifest: &Path) -> Result<(Manifest, PathBuf), Error> {
    let dir = match manifest.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent.to_path_buf(),
        _ => PathBuf::from("."),
    };
    let parsed = Manifest::load(manifest, &Defaults::from_cargo_toml(&dir))?;
    Ok((parsed, dir))
}

fn run(command: Command) -> Result<(), Error> {
    match command {
        Command::Help => print!("{HELP}"),
        Command::Check { manifest } => {
            let (parsed, dir) = load(&manifest)?;
            native_gpui_app::check(&parsed, &dir)?;
            println!(
                "{}: {} ({}) is valid",
                manifest.display(),
                parsed.app.name,
                parsed.app.id
            );
        }
        Command::Generate {
            manifest,
            out,
            platforms,
        } => {
            let (parsed, dir) = load(&manifest)?;
            let files = native_gpui_app::generate(&parsed, &dir, &out, &platforms)?;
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
                out: "o".into(),
                platforms: vec![Platform::Ios, Platform::Linux],
            }
        );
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
