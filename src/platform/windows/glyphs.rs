/// SF Symbol names to Segoe Fluent Icons code points, sorted by name for a binary search. A name
/// missing here leaves a button with its title alone.
const GLYPHS: &[(&str, u32)] = &[
    ("airplane", 0xE709),
    ("archivebox", 0xE7B8),
    ("arrow.clockwise", 0xE72C),
    ("arrow.down.circle", 0xE896),
    ("arrow.left", 0xE72B),
    ("arrow.right", 0xE72A),
    ("arrow.triangle.2.circlepath", 0xE895),
    ("arrow.up.arrow.down", 0xE8CB),
    ("arrow.uturn.backward", 0xE7A7),
    ("arrow.uturn.forward", 0xE7A6),
    ("bell", 0xEA8F),
    ("bell.badge", 0xEA8F),
    ("bolt", 0xE945),
    ("bolt.fill", 0xE945),
    ("book", 0xE8F1),
    ("bookmark", 0xE8A4),
    ("books.vertical", 0xE8F1),
    ("bubble.left", 0xE8BD),
    ("calendar", 0xE787),
    ("camera", 0xE722),
    ("checkmark", 0xE73E),
    ("checkmark.circle", 0xE930),
    ("checkmark.seal.fill", 0xE930),
    ("chevron.down", 0xE70D),
    ("chevron.left", 0xE76B),
    ("chevron.right", 0xE76C),
    ("chevron.up", 0xE70E),
    ("circle", 0xEA3A),
    ("circle.fill", 0xEA3B),
    ("clock", 0xE917),
    ("clock.arrow.circlepath", 0xE81C),
    ("cloud", 0xE753),
    ("delete.left", 0xE750),
    ("desktopcomputer", 0xE7F4),
    ("doc", 0xE8A5),
    ("doc.badge.plus", 0xE8A5),
    ("doc.on.clipboard", 0xE77F),
    ("doc.on.doc", 0xE8C8),
    ("doc.text", 0xE8A5),
    ("drop", 0xEB42),
    ("drop.fill", 0xEB42),
    ("edit.backspace", 0xE750),
    ("ellipsis", 0xE712),
    ("ellipsis.circle", 0xE712),
    ("envelope", 0xE715),
    ("envelope.badge", 0xE715),
    ("exclamationmark.octagon", 0xE783),
    ("exclamationmark.triangle", 0xE7BA),
    ("eye", 0xE890),
    ("eye.slash", 0xED1A),
    ("face.smiling", 0xE899),
    ("flag", 0xE7C1),
    ("folder", 0xE8B7),
    ("folder.badge.gearshape", 0xE8B7),
    ("folder.badge.plus", 0xE8F4),
    ("folder.fill", 0xE8B7),
    ("gear", 0xE713),
    ("gearshape", 0xE713),
    ("globe", 0xE774),
    ("heart", 0xEB51),
    ("heart.fill", 0xEB52),
    ("house", 0xE80F),
    ("info.circle", 0xE946),
    ("iphone", 0xE8EA),
    ("keyboard", 0xE765),
    ("lightbulb", 0xEA80),
    ("line.3.horizontal.decrease", 0xE71C),
    ("link", 0xE71B),
    ("list.bullet", 0xE8FD),
    ("lock", 0xE72E),
    ("lock.open", 0xE785),
    ("magnifyingglass", 0xE721),
    ("mic", 0xE720),
    ("minus", 0xE738),
    ("moon", 0xE708),
    ("music.note", 0xE8D6),
    ("paintpalette", 0xE790),
    ("paintpalette.fill", 0xE790),
    ("paperclip", 0xE723),
    ("paperplane", 0xE724),
    ("pause.fill", 0xE769),
    ("pencil", 0xE70F),
    ("person", 0xE77B),
    ("person.2", 0xE716),
    ("photo", 0xE8B9),
    ("pin", 0xE718),
    ("pin.fill", 0xE840),
    ("pin.slash", 0xE77A),
    ("play.fill", 0xE768),
    ("plus", 0xE710),
    ("plus.magnifyingglass", 0xE8A3),
    ("printer", 0xE749),
    ("questionmark.circle", 0xE897),
    ("scissors", 0xE8C6),
    ("shield", 0xEA18),
    ("sidebar.left", 0xE90C),
    ("slider.horizontal.3", 0xE9E9),
    ("speaker.slash", 0xE74F),
    ("speaker.wave.2", 0xE767),
    ("square.and.arrow.down", 0xE896),
    ("square.and.arrow.up", 0xE72D),
    ("square.and.pencil", 0xE70F),
    ("square.grid.2x2", 0xF0E2),
    ("square.grid.3x3", 0xE8A9),
    ("star", 0xE734),
    ("star.fill", 0xE735),
    ("stop.fill", 0xE71A),
    ("sun.max", 0xE706),
    ("tag", 0xE8EC),
    ("textformat", 0xE8D2),
    ("trash", 0xE74D),
    ("tray.and.arrow.down", 0xE896),
    ("tray.and.arrow.up", 0xE898),
    ("video", 0xE714),
    ("wifi", 0xE701),
    ("xmark", 0xE711),
];

/// The Fluent glyph for an SF Symbol name; a lone private-use character passes through, so an
/// app can name any Fluent glyph directly.
pub(crate) fn fluent_glyph(symbol: &str) -> Option<char> {
    let mut chars = symbol.chars();
    if let (Some(only), None) = (chars.next(), chars.next()) {
        return ('\u{E000}'..='\u{F8FF}').contains(&only).then_some(only);
    }
    let at = GLYPHS
        .binary_search_by(|(name, _)| name.cmp(&symbol))
        .ok()?;
    char::from_u32(GLYPHS[at].1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_table_is_sorted_and_unique_so_lookups_find_every_row() {
        assert!(GLYPHS.windows(2).all(|pair| pair[0].0 < pair[1].0));
        for (name, code) in GLYPHS {
            assert_eq!(fluent_glyph(name).map(u32::from), Some(*code), "{name}");
        }
    }

    #[test]
    fn every_glyph_is_in_the_private_use_area() {
        assert!(
            GLYPHS
                .iter()
                .all(|(_, code)| (0xE000..=0xF8FF).contains(code))
        );
    }

    #[test]
    fn the_symbols_the_examples_use_have_glyphs() {
        for name in [
            "folder",
            "trash",
            "tag",
            "flag",
            "paperplane",
            "sidebar.left",
            "star.fill",
        ] {
            assert!(fluent_glyph(name).is_some(), "{name}");
        }
    }

    #[test]
    fn an_unknown_name_has_none_and_a_private_use_character_passes_through() {
        assert_eq!(fluent_glyph("ng.unknown.symbol"), None);
        assert_eq!(fluent_glyph(""), None);
        assert_eq!(fluent_glyph("\u{E8FB}"), Some('\u{E8FB}'));
        assert_eq!(fluent_glyph("x"), None);
    }
}
