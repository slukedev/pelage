use collections::HashMap;
use gpui::{
    Capslock, KeybindingKeystroke, Keystroke, Modifiers, PlatformKeyboardLayout,
    PlatformKeyboardMapper,
};
use objc2_ui_kit::{UIKey, UIKeyModifierFlags};
use std::cell::Cell;

/// UIKit has no API naming the hardware keyboard layout, and key equivalents need no remapping:
/// `UIKey` already reports layout-translated characters.
pub(crate) struct IosKeyboardLayout;

impl PlatformKeyboardLayout for IosKeyboardLayout {
    fn id(&self) -> &str {
        "ios"
    }

    fn name(&self) -> &str {
        "iOS"
    }
}

pub(crate) struct IosKeyboardMapper;

impl PlatformKeyboardMapper for IosKeyboardMapper {
    fn map_key_equivalent(
        &self,
        keystroke: Keystroke,
        _use_key_equivalents: bool,
    ) -> KeybindingKeystroke {
        KeybindingKeystroke::from_keystroke(keystroke)
    }

    fn get_key_equivalents(&self) -> Option<&HashMap<char, char>> {
        None
    }
}

/// The hardware key GPUI is repeating. UIKit sends `pressesBegan` once for a held key, so GPUI
/// bindings (Backspace, arrows) repeat from a main-queue timer while it is down. Keys UIKit's
/// text system types repeat there instead.
#[derive(Default)]
pub(crate) struct KeyRepeat {
    held: Cell<Option<isize>>,
    generation: Cell<u64>,
}

impl KeyRepeat {
    /// UIKit has no API for the user's Key Repeat setting; these are iOS's defaults.
    pub(crate) const DELAY: std::time::Duration = std::time::Duration::from_millis(400);
    pub(crate) const INTERVAL: std::time::Duration = std::time::Duration::from_millis(100);

    pub(crate) fn begin(&self, usage: isize) -> u64 {
        let generation = self.generation.get().wrapping_add(1);
        self.generation.set(generation);
        self.held.set(Some(usage));
        generation
    }

    pub(crate) fn is_current(&self, generation: u64) -> bool {
        self.held.get().is_some() && self.generation.get() == generation
    }

    pub(crate) fn release(&self, usage: isize) {
        if self.held.get() == Some(usage) {
            self.stop();
        }
    }

    pub(crate) fn stop(&self) {
        self.held.set(None);
        self.generation.set(self.generation.get().wrapping_add(1));
    }
}

/// A modifier key, by its USB HID usage on the keyboard page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ModifierKey {
    Control,
    Shift,
    Alt,
    Platform,
    CapsLock,
}

impl ModifierKey {
    pub(crate) fn from_hid_usage(usage: isize) -> Option<Self> {
        match usage {
            0xE0 | 0xE4 => Some(Self::Control),
            0xE1 | 0xE5 => Some(Self::Shift),
            0xE2 | 0xE6 => Some(Self::Alt),
            0xE3 | 0xE7 => Some(Self::Platform),
            0x39 => Some(Self::CapsLock),
            _ => None,
        }
    }
}

/// Which modifier keys are down, counted per physical key so releasing one Shift while the
/// other is held keeps Shift.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct HeldModifiers {
    control: u8,
    shift: u8,
    alt: u8,
    platform: u8,
}

impl HeldModifiers {
    pub(crate) fn press(&mut self, key: ModifierKey) {
        if let Some(count) = self.count_mut(key) {
            *count = count.saturating_add(1);
        }
    }

    pub(crate) fn release(&mut self, key: ModifierKey) {
        if let Some(count) = self.count_mut(key) {
            *count = count.saturating_sub(1);
        }
    }

    fn count_mut(&mut self, key: ModifierKey) -> Option<&mut u8> {
        match key {
            ModifierKey::Control => Some(&mut self.control),
            ModifierKey::Shift => Some(&mut self.shift),
            ModifierKey::Alt => Some(&mut self.alt),
            ModifierKey::Platform => Some(&mut self.platform),
            ModifierKey::CapsLock => None,
        }
    }

    pub(crate) fn modifiers(&self) -> Modifiers {
        Modifiers {
            control: self.control > 0,
            alt: self.alt > 0,
            shift: self.shift > 0,
            platform: self.platform > 0,
            function: false,
        }
    }
}

pub(crate) fn modifiers_from_flags(flags: UIKeyModifierFlags) -> Modifiers {
    Modifiers {
        control: flags.contains(UIKeyModifierFlags::Control),
        alt: flags.contains(UIKeyModifierFlags::Alternate),
        shift: flags.contains(UIKeyModifierFlags::Shift),
        platform: flags.contains(UIKeyModifierFlags::Command),
        function: false,
    }
}

pub(crate) fn capslock_from_flags(flags: UIKeyModifierFlags) -> Capslock {
    Capslock {
        on: flags.contains(UIKeyModifierFlags::AlphaShift),
    }
}

/// GPUI's name for a key that does not type a character, by HID usage.
fn named_key(usage: isize) -> Option<&'static str> {
    Some(match usage {
        0x28 | 0x58 => "enter",
        0x29 => "escape",
        0x2A => "backspace",
        0x2B => "tab",
        0x2C => "space",
        0x49 => "insert",
        0x4A => "home",
        0x4B => "pageup",
        0x4C => "delete",
        0x4D => "end",
        0x4E => "pagedown",
        0x4F => "right",
        0x50 => "left",
        0x51 => "down",
        0x52 => "up",
        0x3A => "f1",
        0x3B => "f2",
        0x3C => "f3",
        0x3D => "f4",
        0x3E => "f5",
        0x3F => "f6",
        0x40 => "f7",
        0x41 => "f8",
        0x42 => "f9",
        0x43 => "f10",
        0x44 => "f11",
        0x45 => "f12",
        0x68 => "f13",
        0x69 => "f14",
        0x6A => "f15",
        0x6B => "f16",
        0x6C => "f17",
        0x6D => "f18",
        0x6E => "f19",
        0x6F => "f20",
        0x70 => "f21",
        0x71 => "f22",
        0x72 => "f23",
        0x73 => "f24",
        _ => return None,
    })
}

/// The keystroke for a hardware key press, following gpui_macos: a shifted letter keeps
/// `shift` with the lowercase key, any other shifted key names the character it types.
pub(crate) fn keystroke(key: &UIKey) -> Keystroke {
    let usage = key.keyCode().0;
    let flags = key.modifierFlags();
    let characters = key.characters().to_string();
    let ignoring = key.charactersIgnoringModifiers().to_string();
    keystroke_from_parts(usage, flags, &characters, &ignoring)
}

pub(crate) fn keystroke_from_parts(
    usage: isize,
    flags: UIKeyModifierFlags,
    characters: &str,
    ignoring: &str,
) -> Keystroke {
    let mut modifiers = modifiers_from_flags(flags);
    let typing = !modifiers.control && !modifiers.platform;

    if let Some(name) = named_key(usage) {
        let key_char = match name {
            "enter" => Some("\n"),
            "tab" => Some("\t"),
            "space" => Some(" "),
            _ => None,
        };
        return Keystroke {
            modifiers,
            key: name.to_string(),
            key_char: key_char.filter(|_| typing).map(str::to_string),
        };
    }

    let printable = |text: &str| !text.is_empty() && !text.chars().any(char::is_control);
    let key_char = (typing && printable(characters)).then(|| characters.to_string());

    let mut chars = ignoring.chars();
    let single_letter = match (chars.next(), chars.next()) {
        (Some(ch), None) if ch.is_ascii_alphabetic() => Some(ch.to_ascii_lowercase()),
        _ => None,
    };
    let key = if let Some(letter) = single_letter {
        letter.to_string()
    } else if modifiers.shift && typing && printable(characters) && characters != ignoring {
        modifiers.shift = false;
        characters.to_string()
    } else {
        if modifiers.shift && printable(ignoring) && ignoring.chars().all(|c| !c.is_alphanumeric())
        {
            modifiers.shift = false;
        }
        ignoring.to_lowercase()
    };

    Keystroke {
        modifiers,
        key,
        key_char,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: isize = 0x04;
    const ONE: isize = 0x1E;

    #[test]
    fn plain_letter_types_itself() {
        let stroke = keystroke_from_parts(A, UIKeyModifierFlags::empty(), "a", "a");
        assert_eq!(
            (stroke.key.as_str(), stroke.key_char.as_deref()),
            ("a", Some("a"))
        );
    }

    #[test]
    fn shifted_letter_keeps_shift() {
        let stroke = keystroke_from_parts(A, UIKeyModifierFlags::Shift, "A", "a");
        assert!(stroke.modifiers.shift && stroke.key == "a");
    }

    #[test]
    fn shifted_digit_names_the_symbol() {
        let stroke = keystroke_from_parts(ONE, UIKeyModifierFlags::Shift, "!", "1");
        assert!(!stroke.modifiers.shift && stroke.key == "!");
    }

    #[test]
    fn command_letter_types_nothing() {
        let stroke = keystroke_from_parts(A, UIKeyModifierFlags::Command, "a", "a");
        assert!(stroke.modifiers.platform && stroke.key_char.is_none());
    }

    #[test]
    fn return_key_is_enter() {
        let stroke = keystroke_from_parts(0x28, UIKeyModifierFlags::empty(), "\r", "\r");
        assert_eq!(stroke.key, "enter");
    }

    #[test]
    fn up_arrow_is_named_and_types_nothing() {
        let stroke = keystroke_from_parts(
            0x52,
            UIKeyModifierFlags::Shift,
            "UIKeyInputUpArrow",
            "UIKeyInputUpArrow",
        );
        assert_eq!(
            (
                stroke.key.as_str(),
                stroke.key_char.as_deref(),
                stroke.modifiers.shift
            ),
            ("up", None, true)
        );
    }

    #[test]
    fn escape_is_named() {
        let stroke = keystroke_from_parts(0x29, UIKeyModifierFlags::empty(), "\u{1b}", "\u{1b}");
        assert_eq!((stroke.key.as_str(), stroke.key_char), ("escape", None));
    }

    #[test]
    fn backspace_and_tab_are_named() {
        let backspace = keystroke_from_parts(0x2A, UIKeyModifierFlags::empty(), "\u{8}", "\u{8}");
        let tab = keystroke_from_parts(0x2B, UIKeyModifierFlags::empty(), "\t", "\t");
        assert_eq!(
            (backspace.key.as_str(), tab.key.as_str()),
            ("backspace", "tab")
        );
    }

    #[test]
    fn command_shift_letter_keeps_both_modifiers() {
        let flags = UIKeyModifierFlags::Command | UIKeyModifierFlags::Shift;
        let stroke = keystroke_from_parts(0x1D, flags, "Z", "Z");
        assert!(stroke.modifiers.platform && stroke.modifiers.shift && stroke.key == "z");
    }

    #[test]
    fn option_letter_types_its_character() {
        let stroke = keystroke_from_parts(A, UIKeyModifierFlags::Alternate, "\u{e5}", "a");
        assert_eq!(
            (
                stroke.key.as_str(),
                stroke.key_char.as_deref(),
                stroke.modifiers.alt
            ),
            ("a", Some("\u{e5}"), true)
        );
    }

    #[test]
    fn digit_types_itself() {
        let stroke = keystroke_from_parts(ONE, UIKeyModifierFlags::empty(), "1", "1");
        assert_eq!(
            (stroke.key.as_str(), stroke.key_char.as_deref()),
            ("1", Some("1"))
        );
    }

    #[test]
    fn releasing_the_repeating_key_stops_its_repeat() {
        let repeat = KeyRepeat::default();
        let generation = repeat.begin(A);
        repeat.release(A);
        assert!(!repeat.is_current(generation));
    }

    #[test]
    fn releasing_another_key_keeps_the_repeat() {
        let repeat = KeyRepeat::default();
        let generation = repeat.begin(A);
        repeat.release(ONE);
        assert!(repeat.is_current(generation));
    }

    #[test]
    fn a_new_key_supersedes_the_old_repeat() {
        let repeat = KeyRepeat::default();
        let first = repeat.begin(A);
        repeat.begin(ONE);
        assert!(!repeat.is_current(first));
    }

    #[test]
    fn released_shift_stays_held_while_other_shift_is_down() {
        let mut held = HeldModifiers::default();
        held.press(ModifierKey::Shift);
        held.press(ModifierKey::Shift);
        held.release(ModifierKey::Shift);
        assert!(held.modifiers().shift);
    }
}
