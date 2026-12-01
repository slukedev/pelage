//! Hardware keys: `KeyEvent` keycodes and meta state to GPUI keystrokes.

use gpui::{Keystroke, Modifiers};

const META_SHIFT_ON: i32 = 0x1;
const META_ALT_ON: i32 = 0x2;
const META_FUNCTION_ON: i32 = 0x8;
const META_CTRL_ON: i32 = 0x1000;
const META_META_ON: i32 = 0x10000;
pub(crate) const META_CAPS_LOCK_ON: i32 = 0x100000;

pub(crate) fn modifiers(meta: i32) -> Modifiers {
    Modifiers {
        control: meta & META_CTRL_ON != 0,
        alt: meta & META_ALT_ON != 0,
        shift: meta & META_SHIFT_ON != 0,
        platform: meta & META_META_ON != 0,
        function: meta & META_FUNCTION_ON != 0,
    }
}

/// Whether `key_code` is a modifier key, which GPUI hears about as `ModifiersChanged`.
pub(crate) fn is_modifier(key_code: i32) -> bool {
    matches!(key_code, 57..=60 | 113..=119)
}

fn named(key_code: i32) -> Option<&'static str> {
    Some(match key_code {
        19 => "up",
        20 => "down",
        21 => "left",
        22 => "right",
        61 => "tab",
        62 => "space",
        66 | 160 => "enter",
        67 => "backspace",
        92 => "pageup",
        93 => "pagedown",
        111 => "escape",
        112 => "delete",
        122 => "home",
        123 => "end",
        124 => "insert",
        131 => "f1",
        132 => "f2",
        133 => "f3",
        134 => "f4",
        135 => "f5",
        136 => "f6",
        137 => "f7",
        138 => "f8",
        139 => "f9",
        140 => "f10",
        141 => "f11",
        142 => "f12",
        _ => return None,
    })
}

/// Letters and digits by keycode, so Ctrl+C is "c" whatever the layout's modified character is.
fn alphanumeric(key_code: i32) -> Option<char> {
    match key_code {
        7..=16 => char::from_digit((key_code - 7) as u32, 10),
        29..=54 => char::from_u32('a' as u32 + (key_code - 29) as u32),
        _ => None,
    }
}

/// The keystroke for a key, or `None` for a key GPUI has no name for. `unicode` is
/// `KeyEvent.getUnicodeChar` with the shift and caps state only: what the key types.
pub(crate) fn keystroke(key_code: i32, meta: i32, unicode: u32) -> Option<Keystroke> {
    let modifiers = modifiers(meta);
    let typed = char::from_u32(unicode).filter(|c| !c.is_control());
    let key = if let Some(name) = named(key_code) {
        name.to_string()
    } else if let Some(c) = alphanumeric(key_code) {
        c.to_string()
    } else {
        typed?.to_lowercase().to_string()
    };
    let key_char = if modifiers.control || modifiers.platform {
        None
    } else if key == "space" {
        Some(" ".to_string())
    } else if named(key_code).is_some() {
        None
    } else {
        typed.map(String::from)
    };
    Some(Keystroke {
        modifiers,
        key,
        key_char,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letter_keys_type_their_character() {
        let keystroke = keystroke(29, 0, 'a' as u32).expect("a key");
        assert_eq!(
            (keystroke.key.as_str(), keystroke.key_char.as_deref()),
            ("a", Some("a"))
        );
    }

    #[test]
    fn shifted_letter_keeps_its_key_and_types_the_capital() {
        let keystroke = keystroke(29, META_SHIFT_ON, 'A' as u32).expect("a key");
        assert_eq!(
            (keystroke.key.as_str(), keystroke.key_char.as_deref()),
            ("a", Some("A"))
        );
    }

    #[test]
    fn control_chords_type_nothing() {
        let keystroke = keystroke(31, META_CTRL_ON, 'c' as u32).expect("c key");
        assert_eq!(keystroke.key_char, None);
    }

    #[test]
    fn delete_key_is_backspace_and_forward_delete_is_delete() {
        let names = (
            keystroke(67, 0, 0).map(|k| k.key),
            keystroke(112, 0, 0).map(|k| k.key),
        );
        assert_eq!(names, (Some("backspace".into()), Some("delete".into())));
    }

    #[test]
    fn enter_types_nothing_of_its_own() {
        assert_eq!(keystroke(66, 0, '\n' as u32).and_then(|k| k.key_char), None);
    }

    #[test]
    fn punctuation_keys_are_named_by_their_character() {
        assert_eq!(
            keystroke(56, 0, '.' as u32).map(|k| k.key),
            Some(".".into())
        );
    }

    #[test]
    fn unknown_keys_without_a_character_are_dropped() {
        assert!(keystroke(24, 0, 0).is_none());
    }

    #[test]
    fn meta_state_maps_to_gpui_modifiers() {
        let modifiers = modifiers(META_CTRL_ON | META_META_ON);
        assert!(modifiers.control && modifiers.platform && !modifiers.shift);
    }

    #[test]
    fn shift_and_control_keys_are_modifiers() {
        assert!(is_modifier(59) && is_modifier(113) && !is_modifier(29));
    }
}
