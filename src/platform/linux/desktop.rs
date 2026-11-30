use std::sync::OnceLock;

/// The desktop the app runs in, which decides the look's deltas and the window's decorations.
#[derive(Copy, Clone, PartialEq, Eq, Debug)]
pub enum Desktop {
    Gnome,
    Kde,
    Other,
}

impl Desktop {
    pub fn current() -> Desktop {
        static CURRENT: OnceLock<Desktop> = OnceLock::new();
        *CURRENT
            .get_or_init(|| Self::parse(&std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default()))
    }

    /// `XDG_CURRENT_DESKTOP` is a colon-separated list, most specific first.
    pub fn parse(value: &str) -> Desktop {
        for name in value.split(':').map(str::trim) {
            if name.eq_ignore_ascii_case("KDE") {
                return Desktop::Kde;
            }
            if name.eq_ignore_ascii_case("GNOME") {
                return Desktop::Gnome;
            }
        }
        Desktop::Other
    }

    pub fn is_kde(self) -> bool {
        self == Desktop::Kde
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_known_name_in_the_list_wins() {
        assert_eq!(Desktop::parse("ubuntu:GNOME"), Desktop::Gnome);
        assert_eq!(Desktop::parse("KDE"), Desktop::Kde);
        assert_eq!(Desktop::parse("kde:gnome"), Desktop::Kde);
        assert_eq!(Desktop::parse("X-Cinnamon"), Desktop::Other);
        assert_eq!(Desktop::parse(""), Desktop::Other);
    }
}
