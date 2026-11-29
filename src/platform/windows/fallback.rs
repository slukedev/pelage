/// Without the Windows App Runtime nothing is measured, yet layout must still hold each control's
/// place. These are Fluent's default metrics with text estimated at an average glyph width.
pub(crate) fn text_width(text: &str, font_size: f32) -> f32 {
    (text.chars().count() as f32 * font_size * 0.55).ceil()
}

/// A control with a label: Fluent's 32 epx tall, 11 epx of padding a side.
pub(crate) fn labelled(text: &str, font_size: f32, chrome: f32) -> (f32, f32) {
    (text_width(text, font_size) + chrome, 32.)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn width_grows_with_the_text_and_never_vanishes_for_chrome() {
        assert_eq!(text_width("", 14.), 0.);
        assert!(text_width("Save Changes", 14.) > text_width("Save", 14.));
        assert_eq!(labelled("", 14., 22.), (22., 32.));
    }

    #[test]
    fn characters_not_bytes_are_counted() {
        assert_eq!(text_width("日本", 14.), text_width("ab", 14.));
    }
}
