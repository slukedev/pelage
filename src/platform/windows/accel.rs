use gpui::{Keystroke, Modifiers};

/// A menu chord as Windows shows and matches it. `cmd` becomes Ctrl, as GPUI's `secondary` does.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) struct Accelerator {
    /// For a GPUI key binding.
    pub(crate) binding: String,
    /// Drawn at a menu row's trailing edge, e.g. `Ctrl+Shift+S`.
    pub(crate) label: String,
    /// Matched in the message filter while an island has focus; `None` for keys whose virtual-key
    /// code depends on the keyboard layout.
    pub(crate) vk: Option<u16>,
    pub(crate) ctrl: bool,
    pub(crate) alt: bool,
    pub(crate) shift: bool,
}

impl Accelerator {
    pub(crate) fn parse(chord: &str) -> Option<Self> {
        let first = chord.split_whitespace().next()?;
        let keystroke = Keystroke::parse(first).ok()?;
        Self::from_parts(&keystroke.key, keystroke.modifiers)
    }

    /// A menu row's key equivalent, the unmodified key and what is held with it.
    pub(crate) fn from_parts(key: &str, held: Modifiers) -> Option<Self> {
        let ctrl = held.control || held.platform;
        let (alt, shift) = (held.alt, held.shift);
        let key = key.to_ascii_lowercase();
        let name = key_label(&key)?;

        let mut binding = String::new();
        let mut label = String::new();
        for (on, bind, show) in [
            (ctrl, "ctrl-", "Ctrl+"),
            (alt, "alt-", "Alt+"),
            (shift, "shift-", "Shift+"),
        ] {
            if on {
                binding.push_str(bind);
                label.push_str(show);
            }
        }
        binding.push_str(&key);
        label.push_str(&name);
        Some(Self {
            binding,
            label,
            vk: virtual_key(&key),
            ctrl,
            alt,
            shift,
        })
    }

    /// Whether a key-down of `vk` with these modifiers held is this chord.
    pub(crate) fn matches(&self, vk: u16, ctrl: bool, alt: bool, shift: bool) -> bool {
        self.vk == Some(vk) && self.ctrl == ctrl && self.alt == alt && self.shift == shift
    }
}

fn key_label(key: &str) -> Option<String> {
    let named = match key {
        "backspace" => "Backspace",
        "delete" => "Del",
        "insert" => "Ins",
        "enter" => "Enter",
        "tab" => "Tab",
        "escape" => "Esc",
        "space" => "Space",
        "up" => "Up",
        "down" => "Down",
        "left" => "Left",
        "right" => "Right",
        "home" => "Home",
        "end" => "End",
        "pageup" => "PgUp",
        "pagedown" => "PgDn",
        _ => {
            if let Some(number) = function_key(key) {
                return Some(format!("F{number}"));
            }
            let mut chars = key.chars();
            let single = chars.next().filter(|_| chars.next().is_none())?;
            return Some(single.to_uppercase().collect());
        }
    };
    Some(named.into())
}

fn function_key(key: &str) -> Option<u16> {
    let number: u16 = key.strip_prefix('f')?.parse().ok()?;
    (1..=24).contains(&number).then_some(number)
}

fn virtual_key(key: &str) -> Option<u16> {
    let code = match key {
        "backspace" => 0x08,
        "tab" => 0x09,
        "enter" => 0x0D,
        "escape" => 0x1B,
        "space" => 0x20,
        "pageup" => 0x21,
        "pagedown" => 0x22,
        "end" => 0x23,
        "home" => 0x24,
        "left" => 0x25,
        "up" => 0x26,
        "right" => 0x27,
        "down" => 0x28,
        "insert" => 0x2D,
        "delete" => 0x2E,
        _ => {
            if let Some(number) = function_key(key) {
                return Some(0x6F + number);
            }
            let mut chars = key.chars();
            let single = chars.next().filter(|_| chars.next().is_none())?;
            if !single.is_ascii_alphanumeric() {
                return None;
            }
            single.to_ascii_uppercase() as u16
        }
    };
    Some(code)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cmd_reads_as_ctrl_in_windows_order() {
        let save = Accelerator::parse("cmd-shift-s").unwrap();
        assert_eq!(save.label, "Ctrl+Shift+S");
        assert_eq!(save.binding, "ctrl-shift-s");
        assert_eq!(save.vk, Some(u16::from(b'S')));
        assert!(save.matches(0x53, true, false, true));
        assert!(!save.matches(0x53, true, false, false));
        let alt = Accelerator::parse("alt-ctrl-delete").unwrap();
        assert_eq!(alt.label, "Ctrl+Alt+Del");
    }

    #[test]
    fn secondary_and_function_keys() {
        assert_eq!(Accelerator::parse("secondary-o").unwrap().label, "Ctrl+O");
        let f5 = Accelerator::parse("f5").unwrap();
        assert_eq!((f5.label.as_str(), f5.vk), ("F5", Some(0x74)));
        assert_eq!(Accelerator::parse("f25"), None);
    }

    #[test]
    fn layout_dependent_keys_show_but_are_not_matched() {
        let comma = Accelerator::parse("cmd-,").unwrap();
        assert_eq!(comma.label, "Ctrl+,");
        assert_eq!(comma.vk, None);
    }

    #[test]
    fn a_context_row_key_reads_the_same_way() {
        let copy = Accelerator::from_parts("c", Modifiers::command()).unwrap();
        assert_eq!(copy.label, "Ctrl+C");
    }

    #[test]
    fn garbage_is_refused() {
        assert_eq!(Accelerator::parse(""), None);
        assert_eq!(Accelerator::parse("cmd-"), None);
        assert_eq!(Accelerator::parse("cmd-banana"), None);
    }
}
