//! Where files go: every write stays inside the output directory and replaces its target
//! atomically; every read of an icon stays inside the manifest's directory.

use crate::error::{Error, Result};
use std::io::Write;
use std::path::{Component, Path, PathBuf};

/// Resolves `relative` against `base` and checks that the result, symlinks followed, is a file
/// inside `base`.
pub fn resolve_input(field: &'static str, base: &Path, relative: &Path) -> Result<PathBuf> {
    if relative.is_absolute() || relative.has_root() {
        return Err(Error::icon(
            field,
            relative,
            "is absolute; write a path relative to NativeApp.toml",
        ));
    }
    let base = base
        .canonicalize()
        .map_err(|e| Error::io("open the manifest's directory", base, e))?;
    let joined = base.join(relative);
    let resolved = joined
        .canonicalize()
        .map_err(|e| Error::icon(field, &joined, format!("could not be found: {e}")))?;
    if !resolved.starts_with(&base) {
        return Err(Error::icon(
            field,
            &joined,
            format!(
                "resolves to {}, outside the manifest's directory {}; keep icons next to NativeApp.toml",
                resolved.display(),
                base.display()
            ),
        ));
    }
    if !resolved.is_file() {
        return Err(Error::icon(field, &resolved, "is not a regular file"));
    }
    Ok(resolved)
}

/// The output directory and the files written into it.
pub struct Output {
    root: PathBuf,
    written: Vec<PathBuf>,
}

impl Output {
    /// Creates `root` if needed and opens it.
    pub fn open(root: &Path) -> Result<Self> {
        std::fs::create_dir_all(root)
            .map_err(|e| Error::io("create the output directory", root, e))?;
        let root = root
            .canonicalize()
            .map_err(|e| Error::io("open the output directory", root, e))?;
        Ok(Self {
            root,
            written: Vec::new(),
        })
    }

    /// Files written so far, relative to the root, sorted.
    pub fn written(&self) -> Vec<PathBuf> {
        let mut written = self.written.clone();
        written.sort();
        written
    }

    /// The absolute path for `relative`, refusing anything but plain names.
    pub fn path(&self, relative: &str) -> Result<PathBuf> {
        let relative_path = Path::new(relative);
        let plain = !relative.is_empty()
            && !relative.contains('\\')
            && relative_path
                .components()
                .all(|c| matches!(c, Component::Normal(_)));
        if !plain {
            return Err(Error::output(relative_path, "is not a plain relative path"));
        }
        let path = self.root.join(relative_path);
        if !path.starts_with(&self.root) {
            return Err(Error::output(&path, "is outside the output directory"));
        }
        Ok(path)
    }

    /// The real directory `relative` (a plain path under the root) names, created as needed.
    /// `path` is the file being written, for errors.
    fn directory(&self, path: &Path, relative: Option<&Path>) -> Result<PathBuf> {
        let mut current = self.root.clone();
        for component in relative.into_iter().flat_map(Path::components) {
            let next = current.join(component);
            if let Err(error) = std::fs::create_dir(&next)
                && error.kind() != std::io::ErrorKind::AlreadyExists
            {
                return Err(Error::io("create the directory", &next, error));
            }
            let real = next
                .canonicalize()
                .map_err(|e| Error::io("open the directory", &next, e))?;
            if !real.starts_with(&self.root) {
                return Err(Error::output(
                    path,
                    format!(
                        "its directory resolves to {}, outside the output directory",
                        real.display()
                    ),
                ));
            }
            if !real.is_dir() {
                return Err(Error::output(
                    path,
                    format!("{} is not a directory", real.display()),
                ));
            }
            current = real;
        }
        Ok(current)
    }

    /// Writes `bytes` to `relative` atomically: a temporary file in the same directory, then a
    /// rename over the target. Directories are created one level at a time, each checked to
    /// resolve inside the root first, so a symlink planted in the output directory is refused
    /// before anything is created where it points.
    pub fn write(&mut self, relative: &str, bytes: &[u8]) -> Result<()> {
        let path = self.path(relative)?;
        let real_parent = self.directory(&path, Path::new(relative).parent())?;
        let name = path
            .file_name()
            .ok_or_else(|| Error::output(&path, "has no file name"))?
            .to_string_lossy()
            .into_owned();
        let target = real_parent.join(&name);
        let temporary = real_parent.join(format!(".{name}.{}.tmp", std::process::id()));
        let result = (|| {
            let mut file = std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&temporary)
                .map_err(|e| Error::io("create", &temporary, e))?;
            file.write_all(bytes)
                .map_err(|e| Error::io("write", &temporary, e))?;
            file.flush()
                .map_err(|e| Error::io("write", &temporary, e))?;
            drop(file);
            std::fs::rename(&temporary, &target).map_err(|e| Error::io("replace", &target, e))
        })();
        if result.is_err() {
            let _ = std::fs::remove_file(&temporary);
        }
        result?;
        self.written.push(PathBuf::from(relative));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("ng-app-output-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn write_creates_directories_and_records_the_file() {
        let dir = temp("write");
        let mut output = Output::open(&dir.join("out")).unwrap();
        output.write("linux/icons/a.png", b"x").unwrap();
        assert_eq!(
            std::fs::read(dir.join("out/linux/icons/a.png")).unwrap(),
            b"x"
        );
        assert_eq!(output.written(), [PathBuf::from("linux/icons/a.png")]);
    }

    #[test]
    fn write_replaces_an_existing_file_and_leaves_no_temporary() {
        let dir = temp("replace");
        let mut output = Output::open(&dir).unwrap();
        output.write("a.txt", b"one").unwrap();
        output.write("a.txt", b"two").unwrap();
        assert_eq!(std::fs::read(dir.join("a.txt")).unwrap(), b"two");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
    }

    #[test]
    fn path_rejects_parent_components() {
        let dir = temp("parent");
        let output = Output::open(&dir).unwrap();
        assert!(output.path("../escape.txt").is_err());
        assert!(output.path("a/../../escape.txt").is_err());
    }

    #[test]
    fn path_rejects_absolute_and_odd_paths() {
        let dir = temp("absolute");
        let output = Output::open(&dir).unwrap();
        assert!(output.path("/etc/passwd").is_err());
        assert!(output.path("").is_err());
        assert!(output.path("./a").is_err());
        assert!(output.path("a\\..\\b").is_err());
    }

    #[cfg(unix)]
    #[test]
    fn write_refuses_a_symlinked_directory_that_leaves_the_root() {
        let dir = temp("symlink-out");
        let outside = temp("symlink-out-target");
        std::os::unix::fs::symlink(&outside, dir.join("linux")).unwrap();
        let mut output = Output::open(&dir).unwrap();
        let message = output
            .write("linux/a.desktop", b"x")
            .unwrap_err()
            .to_string();
        assert!(
            message.contains("outside the output directory"),
            "{message}"
        );
        assert!(!outside.join("a.desktop").exists());
    }

    #[cfg(unix)]
    #[test]
    fn write_creates_nothing_where_a_symlinked_directory_points() {
        let dir = temp("symlink-mkdir");
        let outside = temp("symlink-mkdir-target");
        std::os::unix::fs::symlink(&outside, dir.join("linux")).unwrap();
        let mut output = Output::open(&dir).unwrap();
        assert!(output.write("linux/icons/hicolor/a.png", b"x").is_err());
        assert_eq!(std::fs::read_dir(&outside).unwrap().count(), 0);
    }

    #[cfg(unix)]
    #[test]
    fn write_follows_a_symlinked_directory_that_stays_inside() {
        let dir = temp("symlink-inside");
        std::fs::create_dir_all(dir.join("real")).unwrap();
        std::os::unix::fs::symlink(dir.join("real"), dir.join("linux")).unwrap();
        let mut output = Output::open(&dir).unwrap();
        output.write("linux/a/b.txt", b"x").unwrap();
        assert_eq!(std::fs::read(dir.join("real/a/b.txt")).unwrap(), b"x");
    }

    #[cfg(unix)]
    #[test]
    fn write_replaces_a_symlink_instead_of_following_it() {
        let dir = temp("symlink-file");
        let outside = temp("symlink-file-target");
        std::fs::write(outside.join("victim"), b"keep").unwrap();
        std::os::unix::fs::symlink(outside.join("victim"), dir.join("a.txt")).unwrap();
        let mut output = Output::open(&dir).unwrap();
        output.write("a.txt", b"new").unwrap();
        assert_eq!(std::fs::read(outside.join("victim")).unwrap(), b"keep");
        assert_eq!(std::fs::read(dir.join("a.txt")).unwrap(), b"new");
    }

    #[test]
    fn resolve_input_accepts_a_file_inside() {
        let dir = temp("input");
        std::fs::create_dir_all(dir.join("icons")).unwrap();
        std::fs::write(dir.join("icons/a.png"), b"x").unwrap();
        let resolved = resolve_input("[icon] source", &dir, Path::new("icons/a.png")).unwrap();
        assert!(resolved.ends_with("icons/a.png"));
    }

    #[test]
    fn resolve_input_rejects_dot_dot_escape() {
        let dir = temp("input-escape");
        std::fs::create_dir_all(dir.join("app")).unwrap();
        std::fs::write(dir.join("secret.png"), b"x").unwrap();
        let message = resolve_input(
            "[icon] source",
            &dir.join("app"),
            Path::new("../secret.png"),
        )
        .unwrap_err()
        .to_string();
        assert!(
            message.contains("outside the manifest's directory"),
            "{message}"
        );
    }

    #[cfg(unix)]
    #[test]
    fn resolve_input_rejects_a_symlink_that_leaves() {
        let dir = temp("input-symlink");
        let outside = temp("input-symlink-target");
        std::fs::write(outside.join("a.png"), b"x").unwrap();
        std::os::unix::fs::symlink(outside.join("a.png"), dir.join("icon.png")).unwrap();
        assert!(resolve_input("[icon] source", &dir, Path::new("icon.png")).is_err());
    }

    #[test]
    fn resolve_input_rejects_absolute() {
        let dir = temp("input-absolute");
        assert!(resolve_input("[icon] source", &dir, Path::new("/etc/hostname")).is_err());
    }

    #[test]
    fn resolve_input_rejects_missing_and_directories() {
        let dir = temp("input-missing");
        std::fs::create_dir_all(dir.join("d")).unwrap();
        assert!(
            resolve_input("f", &dir, Path::new("none.png"))
                .unwrap_err()
                .to_string()
                .contains("could not be found")
        );
        assert!(
            resolve_input("f", &dir, Path::new("d"))
                .unwrap_err()
                .to_string()
                .contains("regular file")
        );
    }
}
