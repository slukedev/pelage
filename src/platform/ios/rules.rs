//! The feedback, menu and dialog realizers' pure decisions, compiled everywhere so their tests run
//! on any host.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};

use gpui::Keystroke;

use crate::core::alert::{AlertRole, return_button};
use crate::core::dialogs::FileFilter;
use crate::core::menu::TextCommand;

#[derive(Copy, Clone, PartialEq, Eq, Debug)]
pub(crate) enum AlertShape {
    Alert,
    /// From the bottom edge, as iOS asks "Delete?": the choice is a loss or nothing.
    ActionSheet,
}

/// A confirmation of a loss with no constructive choice beside it is an action sheet; anything
/// that offers a way forward, or asks a question, is an alert.
pub(crate) fn alert_shape(roles: &[AlertRole]) -> AlertShape {
    let destroys = roles.contains(&AlertRole::Destructive);
    let constructive = roles
        .iter()
        .any(|role| matches!(role, AlertRole::Default | AlertRole::Normal));
    if destroys && !constructive {
        AlertShape::ActionSheet
    } else {
        AlertShape::Alert
    }
}

/// The action UIKit draws bold and gives Return: never the loss, and only in an alert, where
/// UIKit honours it.
pub(crate) fn preferred_action(roles: &[AlertRole]) -> Option<usize> {
    match alert_shape(roles) {
        AlertShape::Alert => {
            return_button(roles).filter(|index| roles[*index] != AlertRole::Destructive)
        }
        AlertShape::ActionSheet => None,
    }
}

/// Alerts waiting their turn: one is up at a time, the rest shown in order as each closes.
pub(crate) struct Turns<T> {
    up: bool,
    waiting: VecDeque<T>,
}

impl<T> Default for Turns<T> {
    fn default() -> Self {
        Self {
            up: false,
            waiting: VecDeque::new(),
        }
    }
}

impl<T> Turns<T> {
    /// `alert` back to show now, or `None` when it waits behind the one up.
    pub(crate) fn arrive(&mut self, alert: T) -> Option<T> {
        if self.up {
            self.waiting.push_back(alert);
            return None;
        }
        self.up = true;
        Some(alert)
    }

    /// The one up closed: the next to show, if any waits.
    pub(crate) fn closed(&mut self) -> Option<T> {
        let next = self.waiting.pop_front();
        self.up = next.is_some();
        next
    }

    /// Everything waiting, for when the window goes away; nothing is up afterwards.
    pub(crate) fn drain(&mut self) -> Vec<T> {
        self.up = false;
        self.waiting.drain(..).collect()
    }
}

/// A key a `UIKeyCommand` matches: a character, or one of UIKit's named keys.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) enum KeyInput {
    Text(String),
    Escape,
    Delete,
    Up,
    Down,
    Left,
    Right,
    Home,
    End,
    PageUp,
    PageDown,
    Function(u8),
}

#[derive(Copy, Clone, PartialEq, Eq, Debug, Default)]
pub(crate) struct KeyModifiers {
    pub command: bool,
    pub shift: bool,
    pub option: bool,
    pub control: bool,
}

/// A menu chord such as `cmd-shift-n` as the key and modifiers a `UIKeyCommand` takes, or
/// `None` for one a hardware keyboard cannot type.
pub(crate) fn key_command(chord: &str) -> Option<(KeyInput, KeyModifiers)> {
    let keystroke = Keystroke::parse(chord).ok()?;
    let modifiers = KeyModifiers {
        command: keystroke.modifiers.platform,
        shift: keystroke.modifiers.shift,
        option: keystroke.modifiers.alt,
        control: keystroke.modifiers.control,
    };
    let input = match keystroke.key.as_str() {
        "escape" => KeyInput::Escape,
        "delete" => KeyInput::Delete,
        "up" => KeyInput::Up,
        "down" => KeyInput::Down,
        "left" => KeyInput::Left,
        "right" => KeyInput::Right,
        "home" => KeyInput::Home,
        "end" => KeyInput::End,
        "pageup" => KeyInput::PageUp,
        "pagedown" => KeyInput::PageDown,
        "enter" => KeyInput::Text("\r".into()),
        "tab" => KeyInput::Text("\t".into()),
        "space" => KeyInput::Text(" ".into()),
        "backspace" => KeyInput::Text("\u{8}".into()),
        key => match key.strip_prefix('f').and_then(|n| n.parse::<u8>().ok()) {
            Some(n @ 1..=12) => KeyInput::Function(n),
            _ if key.chars().count() == 1 => KeyInput::Text(key.to_lowercase()),
            _ => return None,
        },
    };
    Some((input, modifiers))
}

/// The responder action UIKit's own text views answer for a stock Edit row; Undo and Redo
/// reach their undo manager instead.
pub(crate) fn text_selector(command: TextCommand) -> Option<&'static str> {
    match command {
        TextCommand::Cut => Some("cut:"),
        TextCommand::Copy => Some("copy:"),
        TextCommand::Paste => Some("paste:"),
        TextCommand::SelectAll => Some("selectAll:"),
        TextCommand::Undo | TextCommand::Redo => None,
    }
}

/// How far a toast follows a vertical drag: one to one upwards, the way it leaves, and with a
/// scroll view's rubber band downwards, where it cannot go.
pub(crate) fn toast_drag(dy: f64, height: f64) -> f64 {
    if dy <= 0. {
        return dy;
    }
    let reach = height.max(1.);
    (1. - 1. / (dy * 0.55 / reach + 1.)) * reach
}

/// Whether a drag that ends at `offset`, moving at `velocity` points a second, sends the toast
/// away: half its height up, or a flick up.
pub(crate) fn toast_dismisses(offset: f64, velocity: f64, height: f64) -> bool {
    offset < -height / 2. || velocity < -500.
}

#[derive(Copy, Clone, PartialEq, Eq, Debug)]
pub(crate) enum Star {
    Full,
    Half,
    Empty,
}

impl Star {
    #[cfg_attr(not(target_os = "ios"), allow(dead_code))]
    pub(crate) fn symbol(self) -> &'static str {
        match self {
            Self::Full => "star.fill",
            Self::Half => "star.leadinghalf.filled",
            Self::Empty => "star",
        }
    }
}

/// Star `index` of a rating of `value` between `min` and `max`, one star a unit, to the half.
pub(crate) fn star(value: f64, min: f64, index: usize) -> Star {
    let filled = if value.is_finite() { value - min } else { 0. };
    let halves = (filled * 2.).round();
    let at = index as f64 * 2.;
    if halves >= at + 2. {
        Star::Full
    } else if halves >= at + 1. {
        Star::Half
    } else {
        Star::Empty
    }
}

/// How many stars a rating from `min` to `max` draws: one a unit, between one and ten.
pub(crate) fn star_count(min: f64, max: f64) -> usize {
    let span = max - min;
    if !span.is_finite() || span < 1. {
        return 1;
    }
    (span.round() as usize).clamp(1, 10)
}

/// A file type the document picker is asked to offer, resolved to a `UTType` by UIKit.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) enum TypeQuery {
    Extension(String),
    Mime(String),
}

/// The types `filters` name; empty when any of them takes every file, or none narrows.
pub(crate) fn type_queries(filters: &[FileFilter]) -> Vec<TypeQuery> {
    let mut queries = Vec::new();
    for filter in filters {
        for pattern in &filter.patterns {
            let Some(extension) = pattern.trim().strip_prefix("*.") else {
                return Vec::new();
            };
            if extension.is_empty()
                || extension == "*"
                || !extension
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '-')
            {
                return Vec::new();
            }
            queries.push(TypeQuery::Extension(extension.to_ascii_lowercase()));
        }
        for mime in &filter.mime_types {
            let mime = mime.trim();
            if mime.ends_with("/*") || mime.is_empty() {
                return Vec::new();
            }
            queries.push(TypeQuery::Mime(mime.to_ascii_lowercase()));
        }
    }
    queries.dedup();
    queries
}

/// The longest file name APFS takes, in UTF-8 bytes.
const NAME_MAX: usize = 255;

/// The name a saved file is staged under: a single path component, never empty, never hidden,
/// and short enough for the file system.
pub(crate) fn save_name(name: Option<&str>) -> String {
    let name = name.unwrap_or_default();
    let leaf = name.rsplit(['/', '\\']).next().unwrap_or_default();
    let leaf: String = leaf.chars().filter(|c| !c.is_control()).collect();
    let mut leaf = leaf.trim().trim_start_matches('.');
    if leaf.len() > NAME_MAX {
        let mut end = NAME_MAX;
        while !leaf.is_char_boundary(end) {
            end -= 1;
        }
        leaf = leaf[..end].trim_end();
    }
    if leaf.is_empty() {
        "Untitled".to_owned()
    } else {
        leaf.to_owned()
    }
}

/// Where bytes wait for the export picker: a folder of their own inside `tmp`, named for this
/// process and save, holding one file named by [`save_name`]. Returns the folder and the file.
pub(crate) fn staging(
    tmp: &Path,
    process: u32,
    save: u64,
    name: Option<&str>,
) -> (PathBuf, PathBuf) {
    let folder = tmp.join(format!("ng-save-{process}-{save}"));
    let file = folder.join(save_name(name));
    (folder, file)
}

/// A staging folder older than this was left by a save that never finished.
pub(crate) const STALE_STAGING: std::time::Duration = std::time::Duration::from_secs(24 * 60 * 60);

/// Whether `name`, an entry of `tmp` last changed `age` ago, is a stale staging folder of
/// another process: this one's may still be on their way to the picker.
pub(crate) fn stale_staging(name: &str, age: std::time::Duration, process: u32) -> bool {
    let Some(rest) = name.strip_prefix("ng-save-") else {
        return false;
    };
    let owner = rest
        .split('-')
        .next()
        .and_then(|pid| pid.parse::<u32>().ok());
    owner.is_some_and(|owner| owner != process) && age >= STALE_STAGING
}

/// A combo box's rows as a pop-up menu, and the row checked: its items, and before them, set
/// apart, a current value that is none of them, so the face never shows a value it does not hold.
pub(crate) fn combo_choices<'a>(items: &[&'a str], current: &'a str) -> ComboChoices<'a> {
    match items.iter().position(|item| *item == current) {
        Some(at) => ComboChoices {
            rows: items.to_vec(),
            checked: Some(at),
            current_apart: false,
        },
        None if current.is_empty() => ComboChoices {
            rows: items.to_vec(),
            checked: None,
            current_apart: false,
        },
        None => ComboChoices {
            rows: std::iter::once(current)
                .chain(items.iter().copied())
                .collect(),
            checked: Some(0),
            current_apart: true,
        },
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct ComboChoices<'a> {
    pub rows: Vec<&'a str>,
    pub checked: Option<usize>,
    /// The first row is the current value, which no item matches.
    pub current_apart: bool,
}

#[cfg(test)]
mod tests {
    use super::*;
    use AlertRole::*;
    use std::path::Component;

    const DAY: std::time::Duration = STALE_STAGING;

    #[test]
    fn a_day_old_staging_folder_of_another_process_is_stale() {
        assert!(stale_staging("ng-save-41-3", DAY, 7));
        assert!(stale_staging("ng-save-41", DAY, 7));
    }

    #[test]
    fn a_recent_staging_folder_is_kept() {
        assert!(!stale_staging("ng-save-41-3", DAY / 2, 7));
    }

    #[test]
    fn this_process_keeps_its_own_staging_folders() {
        assert!(!stale_staging("ng-save-7-3", DAY * 3, 7));
    }

    #[test]
    fn entries_that_are_not_staging_folders_are_left_alone() {
        assert!(!stale_staging("ng-save-x-3", DAY * 3, 7));
        assert!(!stale_staging("notes.txt", DAY * 3, 7));
        assert!(!stale_staging("ng-saved", DAY * 3, 7));
    }

    #[test]
    fn a_combo_value_among_its_items_checks_that_item() {
        let choices = combo_choices(&["13", "17", "24"], "17");
        assert_eq!(choices.rows, ["13", "17", "24"]);
        assert_eq!(choices.checked, Some(1));
        assert!(!choices.current_apart);
    }

    #[test]
    fn a_typed_combo_value_leads_the_menu_apart_and_checked() {
        let choices = combo_choices(&["13", "17"], "15");
        assert_eq!(choices.rows, ["15", "13", "17"]);
        assert_eq!(choices.checked, Some(0));
        assert!(choices.current_apart);
    }

    #[test]
    fn an_empty_combo_value_checks_nothing() {
        let choices = combo_choices(&["13", "17"], "");
        assert_eq!(choices.rows, ["13", "17"]);
        assert_eq!(choices.checked, None);
    }

    #[test]
    fn a_loss_with_only_a_way_back_is_an_action_sheet() {
        assert_eq!(alert_shape(&[Cancel, Destructive]), AlertShape::ActionSheet);
        assert_eq!(alert_shape(&[Destructive]), AlertShape::ActionSheet);
        assert_eq!(
            alert_shape(&[Cancel, Destructive, Default]),
            AlertShape::Alert
        );
        assert_eq!(alert_shape(&[Normal, Destructive]), AlertShape::Alert);
        assert_eq!(alert_shape(&[Cancel, Default]), AlertShape::Alert);
        assert_eq!(alert_shape(&[]), AlertShape::Alert);
    }

    #[test]
    fn return_never_lands_on_the_loss_and_a_sheet_has_no_preferred_action() {
        assert_eq!(preferred_action(&[Cancel, Destructive, Default]), Some(2));
        assert_eq!(preferred_action(&[Cancel, Destructive]), None);
        assert_eq!(preferred_action(&[Normal, Cancel]), None);
        assert_eq!(preferred_action(&[Default]), Some(0));
    }

    #[test]
    fn a_second_alert_waits_for_the_first_and_shows_when_it_closes() {
        let mut turns = Turns::default();
        assert_eq!(turns.arrive(1), Some(1));
        assert_eq!(turns.arrive(2), None);
        assert_eq!(turns.arrive(3), None);
        assert_eq!(turns.closed(), Some(2));
        assert_eq!(turns.closed(), Some(3));
        assert_eq!(turns.closed(), None);
        assert_eq!(turns.arrive(4), Some(4));
    }

    #[test]
    fn draining_hands_back_every_waiting_alert_and_frees_the_turn() {
        let mut turns = Turns::default();
        turns.arrive(1);
        turns.arrive(2);
        assert_eq!(turns.drain(), vec![2]);
        assert_eq!(turns.arrive(3), Some(3));
    }

    #[test]
    fn chords_become_uikit_keys_and_modifiers() {
        let (input, modifiers) = key_command("cmd-shift-N").unwrap();
        assert_eq!(input, KeyInput::Text("n".into()));
        assert_eq!(
            modifiers,
            KeyModifiers {
                command: true,
                shift: true,
                ..KeyModifiers::default()
            }
        );
        assert_eq!(key_command("cmd-,").unwrap().0, KeyInput::Text(",".into()));
        assert_eq!(key_command("escape").unwrap().0, KeyInput::Escape);
        assert_eq!(
            key_command("cmd-enter").unwrap().0,
            KeyInput::Text("\r".into())
        );
        assert!(key_command("alt-up").unwrap().1.option);
        assert_eq!(key_command("f5").unwrap().0, KeyInput::Function(5));
        assert_eq!(key_command("cmd-f13"), None);
        assert_eq!(key_command("cmd-"), None);
    }

    #[test]
    fn stock_edit_rows_reach_uikit_text_through_its_own_actions() {
        assert_eq!(text_selector(TextCommand::Copy), Some("copy:"));
        assert_eq!(text_selector(TextCommand::SelectAll), Some("selectAll:"));
        assert_eq!(text_selector(TextCommand::Undo), None);
    }

    #[test]
    fn a_toast_follows_up_freely_and_resists_down() {
        assert_eq!(toast_drag(-30., 50.), -30.);
        let pulled = toast_drag(100., 50.);
        assert!(pulled > 0. && pulled < 50., "{pulled}");
        assert!(toast_drag(200., 50.) > pulled);
        assert!(toast_drag(10_000., 50.) < 50.);
    }

    #[test]
    fn half_way_up_or_a_flick_sends_a_toast_away() {
        assert!(toast_dismisses(-30., 0., 50.));
        assert!(!toast_dismisses(-20., 0., 50.));
        assert!(toast_dismisses(-5., -800., 50.));
        assert!(!toast_dismisses(20., 800., 50.));
    }

    #[test]
    fn a_rating_rounds_to_the_half_star() {
        let stars = |value| (0..5).map(|i| star(value, 0., i)).collect::<Vec<_>>();
        use Star::*;
        assert_eq!(stars(3.5), [Full, Full, Full, Half, Empty]);
        assert_eq!(stars(3.74), [Full, Full, Full, Half, Empty]);
        assert_eq!(stars(3.76), [Full, Full, Full, Full, Empty]);
        assert_eq!(stars(0.2), [Empty; 5]);
        assert_eq!(stars(9.), [Full; 5]);
        assert_eq!(stars(f64::NAN), [Empty; 5]);
        assert_eq!(star(2., 1., 0), Full);
        assert_eq!(star_count(0., 5.), 5);
        assert_eq!(star_count(0., f64::INFINITY), 1);
        assert_eq!(star_count(0., 100.), 10);
    }

    #[test]
    fn filters_narrow_the_picker_unless_one_takes_everything() {
        let images = FileFilter::new("Images")
            .pattern("*.PNG")
            .pattern("*.jpg")
            .mime_type("image/heic");
        assert_eq!(
            type_queries(std::slice::from_ref(&images)),
            vec![
                TypeQuery::Extension("png".into()),
                TypeQuery::Extension("jpg".into()),
                TypeQuery::Mime("image/heic".into()),
            ]
        );
        let all = FileFilter::new("All").pattern("*");
        assert!(type_queries(&[images.clone(), all]).is_empty());
        assert!(type_queries(&[FileFilter::new("Any").mime_type("image/*")]).is_empty());
        assert!(type_queries(&[FileFilter::new("Odd").pattern("*.a/b")]).is_empty());
        assert!(type_queries(&[]).is_empty());
    }

    #[test]
    fn a_saved_name_is_one_visible_path_component() {
        assert_eq!(save_name(Some("Gallery.txt")), "Gallery.txt");
        assert_eq!(save_name(Some("../../etc/passwd")), "passwd");
        assert_eq!(save_name(Some("a\\b.txt")), "b.txt");
        assert_eq!(save_name(Some(".hidden")), "hidden");
        assert_eq!(save_name(Some("..")), "Untitled");
        assert_eq!(save_name(Some("x\u{0}y")), "xy");
        assert_eq!(save_name(None), "Untitled");
    }

    #[test]
    fn a_saved_name_fits_the_file_system_without_splitting_a_character() {
        let long = "é".repeat(200);
        let name = save_name(Some(&long));
        assert!(name.len() <= NAME_MAX, "{}", name.len());
        assert_eq!(name, "é".repeat(127));
        assert_eq!(save_name(Some(&"a".repeat(300))).len(), NAME_MAX);
    }

    #[test]
    fn staged_bytes_stay_one_folder_inside_tmp_whatever_the_name() {
        let tmp = Path::new("/private/var/mobile/Containers/Data/Application/X/tmp");
        for name in [
            Some("Report.pdf"),
            Some("../../Documents/Report.pdf"),
            Some("/etc/passwd"),
            Some(".."),
            Some("a/../../b"),
            Some("..\\..\\c"),
            None,
        ] {
            let (folder, file) = staging(tmp, 7, 3, name);
            assert_eq!(folder.parent(), Some(tmp), "{name:?}");
            assert_eq!(file.parent(), Some(folder.as_path()), "{name:?}");
            let leaf: Vec<_> = file.strip_prefix(&folder).unwrap().components().collect();
            assert!(
                matches!(leaf[..], [Component::Normal(_)]),
                "{name:?}: {leaf:?}"
            );
        }
    }

    #[test]
    fn each_save_stages_in_its_own_folder() {
        let tmp = Path::new("/tmp");
        assert_ne!(staging(tmp, 7, 1, None).0, staging(tmp, 7, 2, None).0);
        assert_ne!(staging(tmp, 7, 1, None).0, staging(tmp, 8, 1, None).0);
    }
}
