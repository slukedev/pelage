//! SF Symbols names, which the shared builders take, as the Material Symbols Rounded names
//! Kotlin's `MaterialSymbols` draws. A name with no `.` is taken to be a Material name already,
//! so an app can name Material symbols directly; an unknown SF name maps to nothing.

/// The Material Symbols name for `sf`, or `None` when there is no faithful counterpart.
pub(crate) fn material(sf: &str) -> Option<&'static str> {
    let base = sf
        .strip_suffix(".fill")
        .or_else(|| sf.strip_suffix(".circle.fill"))
        .unwrap_or(sf);
    let name = match base {
        "square.grid.2x2" | "square.grid.3x3" | "rectangle.grid.2x2" => "grid_view",
        "pencil" | "pencil.line" => "edit",
        "square.and.pencil" | "pencil.and.outline" => "edit_square",
        "calendar" | "calendar.badge.clock" => "calendar_month",
        "ellipsis" | "ellipsis.circle" => "more_horiz",
        "ellipsis.vertical" => "more_vert",
        "list.bullet" | "list.dash" => "format_list_bulleted",
        "list.bullet.rectangle" | "rectangle.grid.1x2" => "view_list",
        "folder" | "folder.badge.plus" => "folder",
        "play" | "play.circle" => "play_arrow",
        "sun.max" | "sun.min" => "light_mode",
        "moon" | "moon.stars" => "dark_mode",
        "tray" | "tray.full" | "tray.2" => "inbox",
        "paperplane" => "send",
        "doc" | "doc.text" | "doc.richtext" => "description",
        "flag" => "flag",
        "envelope.badge" => "mark_email_unread",
        "envelope" | "envelope.open" => "mail",
        "paperclip" => "attach_file",
        "circle" | "largecircle" => "circle",
        "airplane" => "flight",
        "bookmark" | "book" => "bookmark",
        "trash" | "trash.circle" => "delete",
        "plus" | "plus.circle" => "add",
        "photo" | "photo.artframe" => "image",
        "photo.on.rectangle" | "photo.stack" => "photo_library",
        "music.note" | "music.note.list" => "music_note",
        "gear" | "gearshape" | "gearshape.2" => "settings",
        "slider.horizontal.3" => "tune",
        "house" => "home",
        "person" | "person.crop.circle" => "person",
        "magnifyingglass" => "search",
        "star" => "star",
        "heart" => "favorite",
        "bell" | "bell.badge" => "notifications",
        "square.and.arrow.up" => "share",
        "square.and.arrow.down" | "arrow.down.circle" => "download",
        "arrow.up.circle" | "icloud.and.arrow.up" => "upload",
        "doc.on.doc" => "content_copy",
        "scissors" => "content_cut",
        "doc.on.clipboard" | "clipboard" => "content_paste",
        "checkmark" | "checkmark.circle" => "check",
        "checkmark.square" => "check_box",
        "xmark" | "xmark.circle" => "close",
        "chevron.right" => "chevron_right",
        "chevron.down" => "keyboard_arrow_down",
        "chevron.up" => "keyboard_arrow_up",
        "chevron.left" | "arrow.left" | "chevron.backward" => "arrow_back",
        "info.circle" | "info" => "info",
        "exclamationmark.triangle" => "warning",
        "link" => "link",
        "globe" => "language",
        "clock" => "schedule",
        "arrow.clockwise" | "arrow.triangle.2.circlepath" => "refresh",
        "arrow.uturn.backward" => "undo",
        "arrow.uturn.forward" => "redo",
        "tag" => "sell",
        "text.alignleft" => "format_align_left",
        "text.aligncenter" => "format_align_center",
        "text.alignright" => "format_align_right",
        "bold" => "format_bold",
        "italic" => "format_italic",
        "underline" => "format_underlined",
        "textformat" | "textformat.size" => "text_format",
        "archivebox" => "archive",
        "arrowshape.turn.up.left" => "reply",
        "pin" => "keep",
        "lock" => "lock",
        "eye" => "visibility",
        "paintpalette" => "palette",
        "wifi" => "wifi",
        "bolt" => "bolt",
        "line.3.horizontal" => "menu",
        "arrow.up.right.square" | "safari" => "open_in_new",
        "printer" => "print",
        "keyboard" => "keyboard",
        "square.stack.3d.up" | "puzzlepiece" => "widgets",
        "switch.2" | "togglepower" => "toggle_on",
        "smallcircle.filled.circle" | "record.circle" => "radio_button_checked",
        "square.and.arrow.down.on.square" => "save",
        other if !other.contains('.') && !other.is_empty() => return material_name(other),
        _ => return None,
    };
    Some(name)
}

/// A Material name the app gave directly, interned so the caller can hold it.
fn material_name(name: &str) -> Option<&'static str> {
    // The few names the Kotlin side draws; anything else draws nothing, so is not sent.
    const KNOWN: &[&str] = &[
        "add",
        "archive",
        "arrow_back",
        "attach_file",
        "bolt",
        "bookmark",
        "calendar_month",
        "check",
        "check_box",
        "chevron_right",
        "circle",
        "close",
        "content_copy",
        "content_cut",
        "content_paste",
        "dark_mode",
        "delete",
        "description",
        "download",
        "edit",
        "edit_square",
        "favorite",
        "flag",
        "flight",
        "folder",
        "format_align_center",
        "format_align_left",
        "format_align_right",
        "format_bold",
        "format_italic",
        "format_list_bulleted",
        "format_underlined",
        "grid_view",
        "home",
        "image",
        "inbox",
        "info",
        "keep",
        "keyboard",
        "keyboard_arrow_down",
        "keyboard_arrow_up",
        "language",
        "light_mode",
        "link",
        "lock",
        "mail",
        "mark_email_unread",
        "menu",
        "more_horiz",
        "more_vert",
        "music_note",
        "notifications",
        "open_in_new",
        "palette",
        "person",
        "photo_library",
        "play_arrow",
        "print",
        "radio_button_checked",
        "redo",
        "refresh",
        "reply",
        "save",
        "schedule",
        "search",
        "select_all",
        "sell",
        "send",
        "settings",
        "share",
        "star",
        "text_format",
        "toggle_on",
        "tune",
        "undo",
        "upload",
        "view_list",
        "visibility",
        "warning",
        "widgets",
        "wifi",
    ];
    KNOWN.iter().copied().find(|known| *known == name)
}

#[cfg(test)]
mod tests {
    use super::material;

    #[test]
    fn sf_names_map_to_material_ones_with_or_without_fill() {
        assert_eq!(material("tray.full"), Some("inbox"));
        assert_eq!(material("play.fill"), Some("play_arrow"));
        assert_eq!(material("trash"), Some("delete"));
    }

    #[test]
    fn a_material_name_passes_through_only_when_drawn() {
        assert_eq!(material("settings"), Some("settings"));
        assert_eq!(material("no_such_symbol"), None);
    }

    #[test]
    fn an_unknown_sf_name_maps_to_nothing() {
        assert_eq!(material("figure.walk.motion"), None);
        assert_eq!(material(""), None);
    }
}
