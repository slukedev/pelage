//! SF Symbol names as the Material Symbols Rounded glyphs Kotlin draws (`controls/Symbols.kt`),
//! in one table. A name with `.fill` maps to the filled glyph, written `<name>-fill` on the wire
//! (Material names never contain a hyphen). Material names pass through unchanged, so an app can
//! name either; a name Kotlin has no glyph for draws nothing.

/// `(SF name, Material Symbols name)`. Fill variants are derived, not listed.
const TABLE: &[(&str, &str)] = &[
    ("airplane", "flight"),
    ("archivebox", "archive"),
    ("arrow.clockwise", "refresh"),
    ("arrow.counterclockwise", "refresh"),
    ("arrow.down", "arrow_downward"),
    ("arrow.left", "arrow_back"),
    ("arrow.right", "arrow_forward"),
    ("arrow.up", "arrow_upward"),
    ("arrow.up.right.square", "open_in_new"),
    ("arrow.uturn.backward", "undo"),
    ("arrow.uturn.forward", "redo"),
    ("arrowshape.turn.up.left", "reply"),
    ("bell", "notifications"),
    ("bold", "format_bold"),
    ("bolt", "bolt"),
    ("book", "menu_book"),
    ("bookmark", "bookmark"),
    ("calendar", "calendar_today"),
    ("camera", "photo_camera"),
    ("cart", "shopping_cart"),
    ("checkmark", "check"),
    ("checkmark.circle", "check_circle"),
    ("chevron.down", "expand_more"),
    ("chevron.left", "chevron_left"),
    ("chevron.right", "chevron_right"),
    ("chevron.up", "expand_less"),
    ("circle", "circle"),
    ("clock", "schedule"),
    ("cloud", "cloud"),
    ("creditcard", "credit_card"),
    ("doc", "description"),
    ("doc.badge.plus", "note_add"),
    ("doc.on.clipboard", "content_paste"),
    ("doc.on.doc", "content_copy"),
    ("doc.richtext", "description"),
    ("doc.text", "description"),
    ("drop", "water_drop"),
    ("ellipsis", "more_horiz"),
    ("ellipsis.circle", "more_horiz"),
    ("ellipsis.vertical", "more_vert"),
    ("envelope", "mail"),
    ("envelope.badge", "mark_email_unread"),
    ("envelope.open", "drafts"),
    ("exclamationmark.triangle", "warning"),
    ("eye", "visibility"),
    ("eye.slash", "visibility_off"),
    ("film", "movie"),
    ("flag", "flag"),
    ("folder", "folder"),
    ("gear", "settings"),
    ("gearshape", "settings"),
    ("globe", "language"),
    ("heart", "favorite"),
    ("house", "home"),
    ("info.circle", "info"),
    ("italic", "format_italic"),
    ("keyboard", "keyboard"),
    ("line.3.horizontal", "menu"),
    ("line.3.horizontal.decrease", "filter_list"),
    ("link", "link"),
    ("list.bullet", "format_list_bulleted"),
    ("list.dash", "format_list_bulleted"),
    ("location", "near_me"),
    ("lock", "lock"),
    ("lock.open", "lock_open"),
    ("magnifyingglass", "search"),
    ("map", "map"),
    ("mappin", "location_on"),
    ("message", "chat"),
    ("mic", "mic"),
    ("minus", "remove"),
    ("minus.circle", "do_not_disturb_on"),
    ("moon", "dark_mode"),
    ("music.note", "music_note"),
    ("paintpalette", "palette"),
    ("paperplane", "send"),
    ("pause", "pause"),
    ("pencil", "edit"),
    ("person", "person"),
    ("person.circle", "account_circle"),
    ("phone", "call"),
    ("photo", "image"),
    ("photo.on.rectangle", "photo_library"),
    ("pin", "keep"),
    ("play", "play_arrow"),
    ("plus", "add"),
    ("plus.circle", "add_circle"),
    ("plus.square.on.square", "library_add"),
    ("printer", "print"),
    ("questionmark.circle", "help"),
    ("safari", "open_in_new"),
    ("scissors", "content_cut"),
    ("sidebar.left", "dock_to_right"),
    ("slider.horizontal.3", "tune"),
    ("sparkles", "wand_shine"),
    ("speaker.wave.2", "volume_up"),
    ("square.and.arrow.down", "download"),
    ("square.and.arrow.up", "share"),
    ("square.and.pencil", "edit_square"),
    ("square.grid.2x2", "grid_view"),
    ("square.grid.3x3", "grid_view"),
    ("star", "star"),
    ("stop", "stop"),
    ("sun.max", "light_mode"),
    ("tag", "sell"),
    ("text.aligncenter", "format_align_center"),
    ("text.alignleft", "format_align_left"),
    ("text.alignright", "format_align_right"),
    ("textformat", "text_fields"),
    ("trash", "delete"),
    ("tray", "inbox"),
    ("tray.2", "inbox"),
    ("tray.full", "inbox"),
    ("underline", "format_underlined"),
    ("wand.and.stars", "wand_shine"),
    ("wifi", "wifi"),
    ("x", "close"),
    ("xmark", "close"),
    ("xmark.circle", "cancel"),
];

/// Filled glyphs on the wire, so the result can be `&'static`.
const FILLED: &[(&str, &str)] = &[
    ("archive", "archive-fill"),
    ("bolt", "bolt-fill"),
    ("bookmark", "bookmark-fill"),
    ("cancel", "cancel-fill"),
    ("check_circle", "check_circle-fill"),
    ("circle", "circle-fill"),
    ("cloud", "cloud-fill"),
    ("dark_mode", "dark_mode-fill"),
    ("delete", "delete-fill"),
    ("description", "description-fill"),
    ("favorite", "favorite-fill"),
    ("flag", "flag-fill"),
    ("folder", "folder-fill"),
    ("help", "help-fill"),
    ("home", "home-fill"),
    ("info", "info-fill"),
    ("light_mode", "light_mode-fill"),
    ("location_on", "location_on-fill"),
    ("lock", "lock-fill"),
    ("mail", "mail-fill"),
    ("notifications", "notifications-fill"),
    ("person", "person-fill"),
    ("play_arrow", "play_arrow-fill"),
    ("sell", "sell-fill"),
    ("settings", "settings-fill"),
    ("star", "star-fill"),
    ("warning", "warning-fill"),
    ("water_drop", "water_drop-fill"),
];

/// The Material Symbols name Kotlin draws for `name`, an SF Symbol or Material name.
pub(crate) fn material_name(name: &str) -> &str {
    let (base, filled) = match name.strip_suffix(".fill") {
        Some(base) => (base, true),
        None => (name, false),
    };
    let material = TABLE
        .iter()
        .find(|(sf, _)| *sf == base)
        .map(|(_, material)| *material);
    let Some(material) = material else {
        return name;
    };
    if filled {
        if let Some((_, glyph)) = FILLED.iter().find(|(plain, _)| *plain == material) {
            return glyph;
        }
    }
    material
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sf_names_map_to_material_symbols() {
        assert_eq!(material_name("trash"), "delete");
        assert_eq!(material_name("magnifyingglass"), "search");
        assert_eq!(material_name("chevron.down"), "expand_more");
    }

    #[test]
    fn a_fill_suffix_picks_the_filled_glyph_where_there_is_one() {
        assert_eq!(material_name("star.fill"), "star-fill");
        assert_eq!(material_name("circle.fill"), "circle-fill");
        assert_eq!(material_name("plus.fill"), "add");
    }

    #[test]
    fn material_and_unknown_names_pass_through() {
        assert_eq!(material_name("tune"), "tune");
        assert_eq!(material_name("not.a.symbol"), "not.a.symbol");
    }

    #[test]
    fn every_name_is_listed_once() {
        let mut names: Vec<_> = TABLE.iter().map(|(sf, _)| sf).collect();
        names.sort_unstable();
        let count = names.len();
        names.dedup();
        assert_eq!(names.len(), count);
    }

    /// Kotlin's glyph table must have every name Rust can send.
    #[test]
    fn kotlin_draws_every_mapped_glyph() {
        let kotlin = include_str!(
            "../../../../android/nativegpui/src/main/kotlin/dev/sluke/nativegpui/controls/Symbols.kt"
        );
        for name in TABLE
            .iter()
            .map(|(_, material)| *material)
            .chain(FILLED.iter().map(|(_, glyph)| *glyph))
        {
            assert!(
                kotlin.contains(&format!("\"{name}\" to ")),
                "Symbols.kt has no glyph for {name}"
            );
        }
    }
}
