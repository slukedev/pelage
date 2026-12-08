//! The status item in the menu bar, notification area or system tray, and the progress on the
//! app's Dock or taskbar icon: what the app asks for, checked before any platform sees it.

use std::fmt;
use std::sync::Arc;

use super::{SystemError, TextRules, check_line};

/// The longest tray tooltip, in bytes.
pub const TRAY_TOOLTIP_MAX_BYTES: usize = 128;
/// The longest menu item title, in bytes.
pub const TRAY_TITLE_MAX_BYTES: usize = 128;
/// The most items a tray menu holds, separators included.
pub const TRAY_MENU_MAX_ITEMS: usize = 64;
/// The longest menu item id, in bytes.
pub const TRAY_ID_MAX_BYTES: usize = 64;
/// The largest tray icon PNG, in bytes.
pub const TRAY_ICON_MAX_BYTES: usize = 1024 * 1024;
/// The widest or tallest tray icon, in pixels.
pub const TRAY_ICON_MAX_SIDE: u32 = 512;

/// The tray icon: a PNG, square or close to it, drawn at the size the platform shows (16 to 32
/// points). A template icon is drawn by the system in the menu bar's colour on macOS, so it
/// should be black on transparency; elsewhere it is shown as it is.
#[derive(Clone, PartialEq, Eq)]
pub struct TrayIcon {
    png: Arc<[u8]>,
    template: bool,
}

impl TrayIcon {
    /// An icon from PNG bytes: at most 1 MiB and 512 pixels on a side.
    pub fn png(bytes: impl Into<Arc<[u8]>>) -> Self {
        Self {
            png: bytes.into(),
            template: false,
        }
    }

    /// Whether macOS draws the icon as a template, tinted for the menu bar. Off by default.
    pub fn template(mut self, template: bool) -> Self {
        self.template = template;
        self
    }

    pub fn is_template(&self) -> bool {
        self.template
    }

    pub fn png_bytes(&self) -> &[u8] {
        &self.png
    }

    /// The icon's pixels as straight (not premultiplied) RGBA. Decoding is slow next to a
    /// frame: call it off the UI thread.
    #[cfg_attr(not(any(target_os = "linux", target_os = "windows")), allow(dead_code))]
    pub(crate) fn decode(&self) -> Result<RgbaIcon, SystemError> {
        let image = image::load_from_memory_with_format(&self.png, image::ImageFormat::Png)
            .map_err(|_| SystemError::InvalidInput("the tray icon is not a valid PNG"))?
            .into_rgba8();
        Ok(RgbaIcon {
            width: image.width(),
            height: image.height(),
            rgba: image.into_raw(),
        })
    }
}

impl fmt::Debug for TrayIcon {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TrayIcon")
            .field("bytes", &self.png.len())
            .field("template", &self.template)
            .finish()
    }
}

/// A decoded tray icon: `width * height` pixels, four bytes each, row by row from the top.
#[derive(Clone, PartialEq, Eq, Debug)]
#[cfg_attr(not(any(target_os = "linux", target_os = "windows")), allow(dead_code))]
pub(crate) struct RgbaIcon {
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) rgba: Vec<u8>,
}

/// One row of the tray's menu.
#[derive(Clone, PartialEq, Eq, Debug)]
#[non_exhaustive]
pub enum TrayMenuItem {
    /// A command. Choosing it sends [`TrayEvent::Action`] with its id.
    Action {
        id: String,
        title: String,
        enabled: bool,
        checked: bool,
    },
    Separator,
}

impl TrayMenuItem {
    /// An enabled, unchecked command. `id` is 1 to 64 ASCII letters, digits, `.`, `_` and `-`,
    /// unique in the menu; `title` one line of 1 to 128 bytes.
    pub fn action(id: impl Into<String>, title: impl Into<String>) -> Self {
        Self::Action {
            id: id.into(),
            title: title.into(),
            enabled: true,
            checked: false,
        }
    }

    pub fn separator() -> Self {
        Self::Separator
    }

    /// Whether the command can be chosen. A separator ignores it.
    pub fn enabled(mut self, value: bool) -> Self {
        if let Self::Action { enabled, .. } = &mut self {
            *enabled = value;
        }
        self
    }

    /// Whether the command shows a check mark. A separator ignores it.
    pub fn checked(mut self, value: bool) -> Self {
        if let Self::Action { checked, .. } = &mut self {
            *checked = value;
        }
        self
    }
}

/// What the user did with the tray item.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
#[non_exhaustive]
pub enum TrayEvent {
    /// The icon itself was clicked, where clicking it does not open the menu: a left click on
    /// Windows, the desktop's activate action on Linux. On macOS a click always opens the menu
    /// when there is one.
    Activated,
    /// A menu command was chosen; its id.
    Action(String),
}

/// A status item: its icon, tooltip and menu.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Tray {
    icon: TrayIcon,
    tooltip: String,
    menu: Vec<TrayMenuItem>,
}

impl Tray {
    pub fn new(icon: TrayIcon) -> Self {
        Self {
            icon,
            tooltip: String::new(),
            menu: Vec::new(),
        }
    }

    /// One line of at most 128 bytes, shown on hover and read by screen readers. Empty by
    /// default; set it to the app's name or what the item shows.
    pub fn tooltip(mut self, tooltip: impl Into<String>) -> Self {
        self.tooltip = tooltip.into();
        self
    }

    /// The menu's rows, at most 64. Leading, trailing and repeated separators are dropped.
    pub fn menu(mut self, items: impl IntoIterator<Item = TrayMenuItem>) -> Self {
        self.menu = items.into_iter().collect();
        self
    }

    pub fn icon(&self) -> &TrayIcon {
        &self.icon
    }

    pub fn tooltip_text(&self) -> &str {
        &self.tooltip
    }

    pub fn menu_items(&self) -> &[TrayMenuItem] {
        &self.menu
    }

    /// The tray with every rule checked and its separators tidied.
    pub(crate) fn prepare(mut self) -> Result<Self, SystemError> {
        if self.icon.png.len() > TRAY_ICON_MAX_BYTES {
            return Err(SystemError::InvalidInput(
                "the tray icon is larger than 1 MiB",
            ));
        }
        let (width, height) = super::clipboard::png_size(&self.icon.png)
            .map_err(|_| SystemError::InvalidInput("the tray icon is not a valid PNG"))?;
        if width > TRAY_ICON_MAX_SIDE || height > TRAY_ICON_MAX_SIDE {
            return Err(SystemError::InvalidInput(
                "the tray icon is wider or taller than 512 pixels",
            ));
        }
        check_line(&self.tooltip, TRAY_TOOLTIP_MAX_BYTES, false, TOOLTIP)?;
        if self.menu.len() > TRAY_MENU_MAX_ITEMS {
            return Err(SystemError::InvalidInput(
                "a tray menu holds at most 64 items",
            ));
        }
        let mut ids: Vec<&str> = Vec::new();
        for item in &self.menu {
            if let TrayMenuItem::Action { id, title, .. } = item {
                validate_id(id)?;
                check_line(title, TRAY_TITLE_MAX_BYTES, true, TITLE)?;
                if ids.contains(&id.as_str()) {
                    return Err(SystemError::InvalidInput(
                        "two tray menu items have the same id",
                    ));
                }
                ids.push(id);
            }
        }
        self.menu = tidy_separators(self.menu);
        Ok(self)
    }
}

const TOOLTIP: TextRules = TextRules {
    blank: "the tray tooltip is empty",
    too_long: "the tray tooltip is longer than 128 bytes",
    control: "the tray tooltip holds a control character",
};

const TITLE: TextRules = TextRules {
    blank: "a tray menu item's title is empty",
    too_long: "a tray menu item's title is longer than 128 bytes",
    control: "a tray menu item's title holds a control character",
};

fn validate_id(id: &str) -> Result<(), SystemError> {
    if id.is_empty() {
        return Err(SystemError::InvalidInput("a tray menu item's id is empty"));
    }
    if id.len() > TRAY_ID_MAX_BYTES {
        return Err(SystemError::InvalidInput(
            "a tray menu item's id is longer than 64 bytes",
        ));
    }
    if !id
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
    {
        return Err(SystemError::InvalidInput(
            "a tray menu item's id may hold only ASCII letters, digits, '.', '_' and '-'",
        ));
    }
    Ok(())
}

fn tidy_separators(items: Vec<TrayMenuItem>) -> Vec<TrayMenuItem> {
    let mut tidy: Vec<TrayMenuItem> = Vec::with_capacity(items.len());
    for item in items {
        let separator = item == TrayMenuItem::Separator;
        if separator
            && tidy
                .last()
                .is_none_or(|last| *last == TrayMenuItem::Separator)
        {
            continue;
        }
        tidy.push(item);
    }
    if tidy.last() == Some(&TrayMenuItem::Separator) {
        tidy.pop();
    }
    tidy
}

/// Progress shown on the app's Dock tile or taskbar button.
#[derive(Copy, Clone, PartialEq, Debug, Default)]
#[non_exhaustive]
pub enum TaskbarProgress {
    /// No progress shown.
    #[default]
    Hidden,
    /// Work whose length is not known.
    Indeterminate,
    /// Work this far along, from 0 to 1.
    Normal(f64),
    /// Work stopped this far along, waiting for the user.
    Paused(f64),
    /// Work that failed this far along.
    Error(f64),
}

impl TaskbarProgress {
    /// The progress with its fraction clamped to 0 to 1; a fraction that is not a number is
    /// [`SystemError::InvalidInput`].
    pub(crate) fn prepare(self) -> Result<Self, SystemError> {
        let clamp = |fraction: f64| {
            if fraction.is_nan() {
                Err(SystemError::InvalidInput("the progress is not a number"))
            } else {
                Ok(fraction.clamp(0.0, 1.0))
            }
        };
        Ok(match self {
            Self::Normal(fraction) => Self::Normal(clamp(fraction)?),
            Self::Paused(fraction) => Self::Paused(clamp(fraction)?),
            Self::Error(fraction) => Self::Error(clamp(fraction)?),
            other => other,
        })
    }

    /// The fraction done, for the states that have one.
    pub fn fraction(self) -> Option<f64> {
        match self {
            Self::Normal(fraction) | Self::Paused(fraction) | Self::Error(fraction) => {
                Some(fraction)
            }
            Self::Hidden | Self::Indeterminate => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn png(side: u32) -> Vec<u8> {
        let mut png = Vec::new();
        image::RgbaImage::from_pixel(side, side, image::Rgba([1, 2, 3, 4]))
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .unwrap();
        png
    }

    fn tray() -> Tray {
        Tray::new(TrayIcon::png(png(16))).tooltip("Notes")
    }

    fn invalid(rule: &'static str) -> Result<Tray, SystemError> {
        Err(SystemError::InvalidInput(rule))
    }

    #[test]
    fn a_plain_tray_is_valid() {
        let prepared = tray()
            .menu([
                TrayMenuItem::action("open", "Open Notes"),
                TrayMenuItem::separator(),
                TrayMenuItem::action("quit", "Quit Notes"),
            ])
            .prepare()
            .unwrap();
        assert_eq!(prepared.menu_items().len(), 3);
        assert_eq!(prepared.tooltip_text(), "Notes");
    }

    #[test]
    fn stray_separators_are_dropped() {
        let prepared = tray()
            .menu([
                TrayMenuItem::separator(),
                TrayMenuItem::action("a", "A"),
                TrayMenuItem::separator(),
                TrayMenuItem::separator(),
                TrayMenuItem::action("b", "B"),
                TrayMenuItem::separator(),
            ])
            .prepare()
            .unwrap();
        assert_eq!(
            prepared.menu_items(),
            [
                TrayMenuItem::action("a", "A"),
                TrayMenuItem::separator(),
                TrayMenuItem::action("b", "B"),
            ]
        );
        let only = tray().menu([TrayMenuItem::separator()]).prepare().unwrap();
        assert!(only.menu_items().is_empty());
    }

    #[test]
    fn ids_follow_the_token_rules_and_are_unique() {
        assert_eq!(
            tray().menu([TrayMenuItem::action("", "A")]).prepare(),
            invalid("a tray menu item's id is empty")
        );
        assert_eq!(
            tray().menu([TrayMenuItem::action("a b", "A")]).prepare(),
            invalid("a tray menu item's id may hold only ASCII letters, digits, '.', '_' and '-'")
        );
        assert_eq!(
            tray()
                .menu([TrayMenuItem::action("x".repeat(65), "A")])
                .prepare(),
            invalid("a tray menu item's id is longer than 64 bytes")
        );
        assert_eq!(
            tray()
                .menu([
                    TrayMenuItem::action("a", "A"),
                    TrayMenuItem::action("a", "B")
                ])
                .prepare(),
            invalid("two tray menu items have the same id")
        );
    }

    #[test]
    fn titles_are_one_short_line() {
        assert_eq!(
            tray().menu([TrayMenuItem::action("a", " ")]).prepare(),
            invalid("a tray menu item's title is empty")
        );
        assert_eq!(
            tray().menu([TrayMenuItem::action("a", "A\nB")]).prepare(),
            invalid("a tray menu item's title holds a control character")
        );
        assert_eq!(
            tray()
                .menu([TrayMenuItem::action("a", "é".repeat(65))])
                .prepare(),
            invalid("a tray menu item's title is longer than 128 bytes")
        );
    }

    #[test]
    fn the_tooltip_may_be_empty_but_is_one_line() {
        assert!(Tray::new(TrayIcon::png(png(16))).prepare().is_ok());
        assert_eq!(
            tray().tooltip("a\tb").prepare(),
            invalid("the tray tooltip holds a control character")
        );
        assert_eq!(
            tray().tooltip("a".repeat(129)).prepare(),
            invalid("the tray tooltip is longer than 128 bytes")
        );
    }

    #[test]
    fn the_menu_holds_at_most_64_items() {
        let items = |n: usize| (0..n).map(|i| TrayMenuItem::action(format!("i{i}"), "Item"));
        assert!(tray().menu(items(64)).prepare().is_ok());
        assert_eq!(
            tray().menu(items(65)).prepare(),
            invalid("a tray menu holds at most 64 items")
        );
    }

    #[test]
    fn the_icon_must_be_a_small_png() {
        assert_eq!(
            Tray::new(TrayIcon::png(b"not a png".to_vec())).prepare(),
            invalid("the tray icon is not a valid PNG")
        );
        assert_eq!(
            Tray::new(TrayIcon::png(png(513))).prepare(),
            invalid("the tray icon is wider or taller than 512 pixels")
        );
        assert_eq!(
            Tray::new(TrayIcon::png(vec![0; TRAY_ICON_MAX_BYTES + 1])).prepare(),
            invalid("the tray icon is larger than 1 MiB")
        );
    }

    #[test]
    fn the_icon_decodes_to_straight_rgba() {
        let decoded = TrayIcon::png(png(2)).decode().unwrap();
        assert_eq!((decoded.width, decoded.height), (2, 2));
        assert_eq!(decoded.rgba, [1, 2, 3, 4].repeat(4));
        assert!(
            TrayIcon::png(b"\x89PNG\r\n\x1a\n".to_vec())
                .decode()
                .is_err()
        );
    }

    #[test]
    fn the_icon_debug_hides_its_bytes() {
        let shown = format!("{:?}", TrayIcon::png(vec![1, 2, 3]).template(true));
        assert_eq!(shown, "TrayIcon { bytes: 3, template: true }");
    }

    #[test]
    fn enabled_and_checked_leave_separators_alone() {
        assert_eq!(
            TrayMenuItem::separator().enabled(false).checked(true),
            TrayMenuItem::Separator
        );
        assert_eq!(
            TrayMenuItem::action("a", "A").enabled(false).checked(true),
            TrayMenuItem::Action {
                id: "a".into(),
                title: "A".into(),
                enabled: false,
                checked: true
            }
        );
    }

    #[test]
    fn progress_is_clamped_and_nan_is_refused() {
        assert_eq!(
            TaskbarProgress::Normal(1.5).prepare(),
            Ok(TaskbarProgress::Normal(1.0))
        );
        assert_eq!(
            TaskbarProgress::Paused(-0.5).prepare(),
            Ok(TaskbarProgress::Paused(0.0))
        );
        assert_eq!(
            TaskbarProgress::Error(f64::INFINITY).prepare(),
            Ok(TaskbarProgress::Error(1.0))
        );
        assert_eq!(
            TaskbarProgress::Normal(f64::NAN).prepare(),
            Err(SystemError::InvalidInput("the progress is not a number"))
        );
        assert_eq!(
            TaskbarProgress::Indeterminate.prepare(),
            Ok(TaskbarProgress::Indeterminate)
        );
    }

    #[test]
    fn only_determinate_progress_has_a_fraction() {
        assert_eq!(TaskbarProgress::Normal(0.25).fraction(), Some(0.25));
        assert_eq!(TaskbarProgress::Error(0.5).fraction(), Some(0.5));
        assert_eq!(TaskbarProgress::Indeterminate.fraction(), None);
        assert_eq!(TaskbarProgress::default().fraction(), None);
    }
}
