//! The pure half of Android's file pickers: what Rust asks Kotlin to offer, and how Kotlin's
//! answer is read. Nothing here touches a descriptor or the file system.

use std::path::{Path, PathBuf};

use crate::core::dialogs::{DialogError, FileFilter};

pub(crate) type Answer = Result<Vec<Picked>, DialogError>;

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Picked {
    Path(PathBuf),
    Color(u32),
}

/// MIME types and `ext:` extensions Kotlin offers the picker, from the app's filters.
pub(crate) fn types(filters: &[FileFilter]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for filter in filters {
        out.extend(
            filter
                .mime_types
                .iter()
                .filter(|mime| valid_mime(mime))
                .cloned(),
        );
        out.extend(
            filter
                .patterns
                .iter()
                .filter_map(|pattern| extension(pattern))
                .map(|ext| format!("ext:{ext}")),
        );
    }
    out.dedup();
    out
}

fn valid_mime(mime: &str) -> bool {
    let mut parts = mime.split('/');
    let ok = |part: Option<&str>| {
        part.is_some_and(|part| {
            !part.is_empty()
                && part
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || "*.+-_".contains(c))
        })
    };
    ok(parts.next()) && ok(parts.next()) && parts.next().is_none()
}

/// `*.png` or `png` as `png`; anything with a path or wildcard inside is not an extension.
fn extension(pattern: &str) -> Option<String> {
    let ext = pattern
        .trim()
        .trim_start_matches("*.")
        .trim_start_matches('.');
    (!ext.is_empty() && ext.len() <= 16 && ext.chars().all(|c| c.is_ascii_alphanumeric()))
        .then(|| ext.to_ascii_lowercase())
}

/// No path separators, control characters or leading dots, and at most 128 characters.
pub(crate) fn sanitize_name(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .filter(|c| !c.is_control() && !matches!(c, '/' | '\\' | ':'))
        .take(128)
        .collect();
    cleaned.trim().trim_start_matches('.').to_owned()
}

/// The picks Kotlin sent: `fd:<n>`, `file:<path>`, `color:<argb hex>`, `unavailable:<what>` or
/// `error:<what>`. A descriptor is taken over through `keep`; anything malformed is dropped.
pub(crate) fn parse(lines: &[&str], keep: &mut dyn FnMut(i32) -> Option<PathBuf>) -> Answer {
    let mut out = Vec::new();
    for line in lines {
        let (kind, value) = line.split_once(':').unwrap_or((line, ""));
        match kind {
            "fd" => {
                if let Some(path) = value.parse::<i32>().ok().and_then(&mut *keep) {
                    out.push(Picked::Path(path));
                }
            }
            "file" => {
                let path = Path::new(value);
                if is_cached_copy(path) {
                    out.push(Picked::Path(path.to_owned()));
                }
            }
            "color" => {
                if let Ok(argb) = u32::from_str_radix(value, 16) {
                    out.push(Picked::Color(argb));
                }
            }
            "unavailable" => return Err(DialogError::Unavailable(value.to_owned())),
            "error" => return Err(DialogError::Failed(value.to_owned())),
            _ => {}
        }
    }
    Ok(out)
}

/// A copy Kotlin made of a document with no seekable descriptor: an absolute path in the app's
/// `cache/picked/` with no way out of it.
fn is_cached_copy(path: &Path) -> bool {
    use std::path::Component;
    path.to_str().is_some_and(|text| text.starts_with('/'))
        && path
            .components()
            .all(|part| !matches!(part, Component::ParentDir | Component::CurDir))
        && path
            .to_str()
            .is_some_and(|text| text.contains("/cache/picked/"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filters_become_mime_types_and_extensions() {
        let filters = [FileFilter::new("Images")
            .mime_type("image/png")
            .mime_type("not a mime")
            .pattern("*.jpg")
            .pattern("../*")];
        assert_eq!(types(&filters), ["image/png", "ext:jpg"]);
    }

    #[test]
    fn picks_parse_descriptors_copies_and_colours() {
        let mut taken = Vec::new();
        let answer = parse(
            &[
                "fd:42",
                "fd:nope",
                "file:/data/user/0/app/cache/picked/1/a.txt",
                "file:/data/user/0/app/cache/picked/../../secret",
                "file:relative/cache/picked/x",
                "color:ff336699",
            ],
            &mut |fd| {
                taken.push(fd);
                Some(PathBuf::from(format!("/proc/self/fd/{fd}")))
            },
        )
        .unwrap();
        assert_eq!(taken, [42]);
        assert_eq!(
            answer,
            [
                Picked::Path("/proc/self/fd/42".into()),
                Picked::Path("/data/user/0/app/cache/picked/1/a.txt".into()),
                Picked::Color(0xff33_6699),
            ]
        );
    }

    #[test]
    fn an_unavailable_answer_is_an_error_not_an_empty_pick() {
        assert_eq!(
            parse(&["unavailable:no documents app"], &mut |_| None),
            Err(DialogError::Unavailable("no documents app".into()))
        );
    }

    #[test]
    fn suggested_names_lose_paths_and_leading_dots() {
        assert_eq!(sanitize_name("../.secret/name.txt"), "secretname.txt");
        assert_eq!(sanitize_name("  .profile"), "profile");
        assert_eq!(sanitize_name(&"a".repeat(300)).len(), 128);
    }
}
