//! Symbolic icons from the user's icon theme, found by freedesktop name.
//!
//! The API names symbols as SF Symbols; [`freedesktop_name`] maps the common ones, and a name that
//! already looks like a freedesktop one (`folder-symbolic`, `edit-copy`) is used as is. Directories
//! are indexed and files read on the background executor; until an icon is in memory it draws as
//! blank space of its size, then the window refreshes. Icons the app registered
//! ([`crate::icons::register`]) win over the theme's. A mapped name an older theme lacks (Adwaita
//! 43 on Debian 12 has no `flag`, `tag` or `mail-inbox`) tries the older names, then a glyph.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use gpui::{App, Global, SharedString, Task};

use super::glyph::Glyph;

/// The freedesktop symbolic name for an SF Symbol name, or the name itself when it has no match.
pub(crate) fn freedesktop_name(symbol: &str) -> &str {
    let base = symbol.strip_suffix(".fill").unwrap_or(symbol);
    match base {
        "plus" => "list-add",
        "minus" => "list-remove",
        "trash" => "user-trash",
        "folder" => "folder",
        "folder.badge.plus" => "folder-new",
        "doc" | "doc.text" => "text-x-generic",
        "doc.on.doc" => "edit-copy",
        "doc.on.clipboard" => "edit-paste",
        "scissors" => "edit-cut",
        "pencil" | "square.and.pencil" => "document-edit",
        "magnifyingglass" => "system-search",
        "xmark" | "xmark.circle" => "window-close",
        "checkmark" => "object-select",
        "chevron.right" => "go-next",
        "chevron.left" => "go-previous",
        "chevron.up" => "go-up",
        "chevron.down" => "go-down",
        "arrow.clockwise" => "view-refresh",
        "arrow.uturn.backward" => "edit-undo",
        "arrow.uturn.forward" => "edit-redo",
        "square.and.arrow.up" => "document-send",
        "square.and.arrow.down" => "document-save",
        "gear" | "gearshape" => "emblem-system",
        "info.circle" => "dialog-information",
        "exclamationmark.triangle" => "dialog-warning",
        "questionmark.circle" => "help-about",
        "house" => "go-home",
        "star" => "starred",
        "heart" => "emblem-favorite",
        "bell" => "preferences-system-notifications",
        "sun.max" => "display-brightness",
        "person" | "person.crop.circle" => "avatar-default",
        "photo" => "image-x-generic",
        "music.note" => "audio-x-generic",
        "film" => "video-x-generic",
        "play" => "media-playback-start",
        "pause" => "media-playback-pause",
        "stop" => "media-playback-stop",
        "backward" => "media-seek-backward",
        "forward" => "media-seek-forward",
        "speaker.wave.2" => "audio-volume-high",
        "speaker.slash" => "audio-volume-muted",
        "wifi" => "network-wireless",
        "lock" => "changes-prevent",
        "lock.open" => "changes-allow",
        "eye" => "view-reveal",
        "eye.slash" => "view-conceal",
        "calendar" => "x-office-calendar",
        "clock" => "document-open-recent",
        "list.bullet" => "view-list",
        "square.grid.2x2" => "view-grid",
        "sidebar.left" | "sidebar.leading" => "sidebar-show",
        "ellipsis" | "ellipsis.circle" => "view-more",
        "line.3.horizontal" => "open-menu",
        "printer" => "printer",
        "envelope" => "mail-unread",
        "paperplane" => "mail-send",
        "tray" | "tray.full" => "mail-inbox",
        "externaldrive" => "drive-harddisk",
        "desktopcomputer" => "computer",
        "globe" => "web-browser",
        "link" => "insert-link",
        "tag" => "tag",
        "eject" => "media-eject",
        "flag" => "flag",
        "bookmark" => "user-bookmarks",
        "cloud" => "weather-overcast",
        "network" => "network-workgroup",
        "square.and.arrow.up.on.square" => "send-to",
        "bold" => "format-text-bold",
        "italic" => "format-text-italic",
        "underline" => "format-text-underline",
        "text.alignleft" => "format-justify-left",
        "text.aligncenter" => "format-justify-center",
        "text.alignright" => "format-justify-right",
        _ => symbol,
    }
}

/// Symbols the controls draw themselves, so they look the same with any icon theme.
pub(crate) fn builtin(symbol: &str) -> Option<Glyph> {
    Some(
        match freedesktop_name(symbol).trim_end_matches("-symbolic") {
            "list-add" => Glyph::Add,
            "list-remove" => Glyph::Remove,
            "window-close" => Glyph::Close,
            "object-select" => Glyph::Check,
            "go-next" => Glyph::PanEnd,
            "go-previous" => Glyph::PanStart,
            "go-up" | "pan-up" => Glyph::PanUp,
            "go-down" | "pan-down" => Glyph::PanDown,
            "system-search" | "edit-find" => Glyph::Search,
            "open-menu" => Glyph::Menu,
            "view-reveal" => Glyph::Reveal,
            "view-conceal" => Glyph::Conceal,
            "x-office-calendar" => Glyph::Calendar,
            "view-more" => Glyph::More,
            "weather-clear" => Glyph::Sun,
            _ => return None,
        },
    )
}

/// Older names for the same picture, tried after the mapped one, for themes that predate it.
fn older_names(name: &str) -> &'static [&'static str] {
    match name {
        "flag" => &["emoji-flags"],
        _ => &[],
    }
}

/// Drawn when the theme has none of a mapped symbol's names.
pub(crate) fn fallback(symbol: &str) -> Option<Glyph> {
    Some(
        match freedesktop_name(symbol).trim_end_matches("-symbolic") {
            "flag" => Glyph::Flag,
            "tag" => Glyph::Tag,
            "mail-inbox" => Glyph::Inbox,
            _ => return None,
        },
    )
}

/// An icon as far as the theme has answered.
pub(crate) enum Icon {
    Found(SharedString, Arc<[u8]>),
    Loading,
    Missing,
}

/// The theme's index and the icons read so far. Lives on the UI thread; the I/O does not.
#[derive(Default)]
struct Icons {
    theme: Option<String>,
    index: Option<Arc<HashMap<String, PathBuf>>>,
    loaded: HashMap<String, Option<(SharedString, Arc<[u8]>)>>,
    /// The app's own, by name; kept when the theme changes.
    registered: HashMap<String, (SharedString, Arc<[u8]>)>,
    pending: HashSet<String>,
    tasks: Vec<Task<()>>,
}

impl Global for Icons {}

/// The SVG for `name` when it is in memory; otherwise starts loading it.
pub(crate) fn lookup(name: &str, cx: &mut App) -> Icon {
    let icons = cx.default_global::<Icons>();
    if let Some((path, data)) = registered(&icons.registered, name) {
        return Icon::Found(path.clone(), data.clone());
    }
    let name = freedesktop_name(name);
    match icons.loaded.get(name) {
        Some(Some((path, data))) => return Icon::Found(path.clone(), data.clone()),
        Some(None) => return Icon::Missing,
        None => {}
    }
    if icons.index.is_none() {
        start_index(cx);
        return Icon::Loading;
    }
    if !cx.global::<Icons>().pending.contains(name) {
        start_read(name.to_owned(), cx);
    }
    Icon::Loading
}

/// Re-index when the user picks another icon theme.
pub(crate) fn set_theme(theme: Option<String>, cx: &mut App) {
    let icons = cx.default_global::<Icons>();
    if icons.theme == theme {
        return;
    }
    *icons = Icons {
        theme,
        registered: std::mem::take(&mut icons.registered),
        ..Icons::default()
    };
    cx.refresh_windows();
}

/// The app's icon for `name`, as asked or as its freedesktop name, the symbolic one first.
fn registered<'a, T>(registered: &'a HashMap<String, T>, name: &str) -> Option<&'a T> {
    [name, freedesktop_name(name)].into_iter().find_map(|name| {
        registered
            .get(&format!("{name}-symbolic"))
            .or_else(|| registered.get(name))
    })
}

pub(crate) fn register(name: &str, svg: Arc<[u8]>, cx: &mut App) {
    // A key of its own, so a replaced icon is not drawn from GPUI's cache of the old one.
    let key = SharedString::from(format!("pelage-registered:{name}:{:x}", fingerprint(&svg)));
    let icons = cx.default_global::<Icons>();
    icons.registered.insert(name.to_owned(), (key, svg));
    cx.refresh_windows();
}

fn fingerprint(bytes: &[u8]) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    bytes.hash(&mut hasher);
    hasher.finish()
}

fn start_index(cx: &mut App) {
    let icons = cx.global_mut::<Icons>();
    if icons.pending.contains("") {
        return;
    }
    icons.pending.insert(String::new());
    let theme = icons.theme.clone();
    let work = cx
        .background_executor()
        .spawn(async move { index(theme.as_deref()) });
    let task = cx.spawn(async move |cx| {
        let index = work.await;
        cx.update(|cx| {
            let icons = cx.default_global::<Icons>();
            icons.pending.remove("");
            icons.index = Some(Arc::new(index));
            cx.refresh_windows();
        });
    });
    cx.global_mut::<Icons>().tasks.push(task);
}

fn start_read(name: String, cx: &mut App) {
    let icons = cx.global_mut::<Icons>();
    let path = icons
        .index
        .as_ref()
        .and_then(|index| find(index, &name).cloned());
    let Some(path) = path else {
        icons.loaded.insert(name, None);
        return;
    };
    icons.pending.insert(name.clone());
    let work = cx
        .background_executor()
        .spawn(async move { read_svg(&path).map(|data| (path, data)) });
    let task = cx.spawn(async move |cx| {
        let read = work.await;
        cx.update(|cx| {
            let icons = cx.default_global::<Icons>();
            icons.pending.remove(&name);
            let entry = read.map(|(path, data)| {
                (
                    SharedString::from(path.to_string_lossy().into_owned()),
                    data,
                )
            });
            icons.loaded.insert(name, entry);
            icons.tasks.retain(|task| !task.is_ready());
            cx.refresh_windows();
        });
    });
    cx.global_mut::<Icons>().tasks.push(task);
}

/// The theme's file for `name` or one of its older names, symbolic first.
fn find<'a, T>(index: &'a HashMap<String, T>, name: &str) -> Option<&'a T> {
    std::iter::once(name)
        .chain(older_names(name).iter().copied())
        .find_map(|name| {
            index
                .get(&format!("{name}-symbolic"))
                .or_else(|| index.get(name))
        })
}

const MAX_SVG_BYTES: u64 = 256 * 1024;

fn read_svg(path: &Path) -> Option<Arc<[u8]>> {
    let meta = std::fs::metadata(path).ok()?;
    if !meta.is_file() || meta.len() > MAX_SVG_BYTES {
        return None;
    }
    std::fs::read(path).ok().map(Arc::from)
}

/// Every `.svg` under the theme's symbolic and scalable trees, then Adwaita's and hicolor's,
/// keyed by file stem; the first theme to name an icon wins.
fn index(theme: Option<&str>) -> HashMap<String, PathBuf> {
    let mut roots: Vec<PathBuf> = Vec::new();
    if let Some(home) = std::env::var_os("HOME") {
        roots.push(Path::new(&home).join(".local/share/icons"));
        roots.push(Path::new(&home).join(".icons"));
    }
    let data_dirs = std::env::var("XDG_DATA_DIRS")
        .ok()
        .filter(|dirs| !dirs.is_empty())
        .unwrap_or_else(|| "/usr/local/share:/usr/share".into());
    roots.extend(
        data_dirs
            .split(':')
            .filter(|dir| dir.starts_with('/'))
            .map(|dir| Path::new(dir).join("icons")),
    );

    let mut themes: Vec<&str> = theme
        .filter(|t| !t.is_empty() && !t.contains('/') && !t.starts_with('.'))
        .into_iter()
        .collect();
    themes.extend(["Adwaita", "hicolor"]);

    let mut found = HashMap::new();
    for theme in themes {
        for root in &roots {
            let base = root.join(theme);
            for sub in ["symbolic", "scalable", "16x16"] {
                walk(&base.join(sub), 0, &mut found);
            }
        }
    }
    found
}

fn walk(dir: &Path, depth: u8, found: &mut HashMap<String, PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        if kind.is_dir() && depth < 2 {
            walk(&path, depth + 1, found);
        } else if path.extension().is_some_and(|ext| ext == "svg") {
            if let Some(stem) = path.file_stem().and_then(|s| s.to_str()) {
                found.entry(stem.to_owned()).or_insert(path);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sf_symbols_map_to_freedesktop_names_and_others_pass_through() {
        assert_eq!(freedesktop_name("trash"), "user-trash");
        assert_eq!(freedesktop_name("trash.fill"), "user-trash");
        assert_eq!(
            freedesktop_name("folder-new-symbolic"),
            "folder-new-symbolic"
        );
        assert_eq!(freedesktop_name("no.such.symbol"), "no.such.symbol");
    }

    #[test]
    fn the_controls_own_symbols_never_hit_the_disk() {
        assert_eq!(builtin("plus"), Some(Glyph::Add));
        assert_eq!(builtin("magnifyingglass"), Some(Glyph::Search));
        assert_eq!(builtin("open-menu-symbolic"), Some(Glyph::Menu));
        assert_eq!(builtin("trash"), None);
    }

    #[test]
    fn a_registered_icon_answers_its_name_with_or_without_symbolic() {
        let mut icons = HashMap::new();
        icons.insert("school-symbolic".to_owned(), 1);
        icons.insert("trash".to_owned(), 2);
        assert_eq!(registered(&icons, "school"), Some(&1));
        assert_eq!(registered(&icons, "school-symbolic"), Some(&1));
        assert_eq!(registered(&icons, "trash.fill"), None);
        assert_eq!(registered(&icons, "trash"), Some(&2));
        assert_eq!(registered(&icons, "briefcase"), None);
    }

    /// Every SF Symbol name the map knows, each of which must draw on Debian 12's Adwaita 43.
    const MUST_RESOLVE: &[&str] = &[
        "plus",
        "minus",
        "trash",
        "folder",
        "folder.badge.plus",
        "doc",
        "doc.text",
        "doc.on.doc",
        "doc.on.clipboard",
        "scissors",
        "pencil",
        "square.and.pencil",
        "magnifyingglass",
        "xmark",
        "xmark.circle",
        "checkmark",
        "chevron.right",
        "chevron.left",
        "chevron.up",
        "chevron.down",
        "arrow.clockwise",
        "arrow.uturn.backward",
        "arrow.uturn.forward",
        "square.and.arrow.up",
        "square.and.arrow.down",
        "gear",
        "gearshape",
        "info.circle",
        "exclamationmark.triangle",
        "questionmark.circle",
        "house",
        "star",
        "heart",
        "bell",
        "sun.max",
        "person",
        "person.crop.circle",
        "photo",
        "music.note",
        "film",
        "play",
        "pause",
        "stop",
        "backward",
        "forward",
        "speaker.wave.2",
        "speaker.slash",
        "wifi",
        "lock",
        "lock.open",
        "eye",
        "eye.slash",
        "calendar",
        "clock",
        "list.bullet",
        "square.grid.2x2",
        "sidebar.left",
        "sidebar.leading",
        "ellipsis",
        "ellipsis.circle",
        "line.3.horizontal",
        "printer",
        "envelope",
        "paperplane",
        "tray",
        "tray.full",
        "externaldrive",
        "desktopcomputer",
        "globe",
        "link",
        "tag",
        "eject",
        "flag",
        "bookmark",
        "cloud",
        "network",
        "square.and.arrow.up.on.square",
        "bold",
        "italic",
        "underline",
        "text.alignleft",
        "text.aligncenter",
        "text.alignright",
        "star.fill",
        "flag.fill",
    ];

    #[test]
    fn every_mapped_symbol_draws_on_adwaita_43() {
        let index: HashMap<String, ()> = include_str!("fixtures/adwaita-43.txt")
            .lines()
            .map(|name| (format!("{name}-symbolic"), ()))
            .collect();
        let blank: Vec<_> = MUST_RESOLVE
            .iter()
            .filter(|symbol| {
                builtin(symbol).is_none()
                    && fallback(symbol).is_none()
                    && find(&index, freedesktop_name(symbol)).is_none()
            })
            .collect();
        assert!(blank.is_empty(), "no icon on Adwaita 43: {blank:?}");
    }

    #[test]
    fn some_symbols_draw_without_any_theme() {
        let without_theme: HashMap<String, ()> = HashMap::new();
        for symbol in [
            "ellipsis",
            "view-more-symbolic",
            "weather-clear",
            "flag",
            "tag",
            "tray",
        ] {
            assert!(
                builtin(symbol).is_some()
                    || (find(&without_theme, freedesktop_name(symbol)).is_none()
                        && fallback(symbol).is_some()),
                "{symbol} is blank without a theme"
            );
        }
    }

    #[test]
    fn an_older_theme_name_stands_in_before_the_glyph() {
        let mut index = HashMap::new();
        index.insert("emoji-flags-symbolic".to_owned(), 1);
        assert_eq!(find(&index, "flag"), Some(&1));
        index.insert("flag-symbolic".to_owned(), 2);
        assert_eq!(find(&index, "flag"), Some(&2));
        assert_eq!(find(&index, "tag"), None);
        assert_eq!(fallback("tag"), Some(Glyph::Tag));
        assert_eq!(fallback("tray.full"), Some(Glyph::Inbox));
        assert_eq!(fallback("trash"), None);
    }

    #[test]
    fn a_theme_name_cannot_walk_out_of_the_icon_roots() {
        let index = index(Some("../../etc"));
        assert!(index.values().all(|path| !path.starts_with("/etc")));
    }
}
