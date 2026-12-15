//! The system's look: the theme record Kotlin sends ([`theme`]) and what GPUI content reads
//! from it ([`tokens`]).

// Off Android only their tests use them.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub(crate) mod theme;
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub mod tokens;

#[cfg(target_os = "android")]
pub(crate) fn follow(cx: &mut gpui::App) {
    use std::cell::Cell;
    use std::rc::Rc;

    thread_local! {
        static FOLLOWING: Cell<bool> = const { Cell::new(false) };
    }
    if FOLLOWING.replace(true) {
        return;
    }
    if let Some(record) = gpui_android::theme_record() {
        apply(&record, cx);
    }
    let async_cx = cx.to_async();
    gpui_android::observe_theme(move |bytes| {
        // Inside the JNI call: copy the record and apply it a turn later.
        let bytes: Rc<[u8]> = Rc::from(bytes);
        async_cx
            .spawn(async move |cx| {
                cx.update(|cx| apply(&bytes, cx));
            })
            .detach();
    });
}

#[cfg(target_os = "android")]
fn apply(bytes: &[u8], cx: &mut gpui::App) {
    use crate::core::theme::{Appearance, feed};

    let system = match theme::SystemTheme::decode(bytes) {
        Ok(system) => system,
        Err(error) => {
            log::error!("theme record refused: {error}");
            return;
        }
    };
    crate::core::motion::set_duration_scale(if system.no_animations {
        0.
    } else {
        system.duration_scale
    });
    let accent = tokens::argb(system.color(tokens::MaterialRole::Primary));
    let (dark, high_contrast, reduced_motion, body) = (
        system.dark,
        system.high_contrast,
        system.reduced_motion(),
        system.body_size,
    );
    let (clock, first_weekday) = (system.clock, system.first_weekday);
    let repaint = tokens::set_current(system);
    let fed = feed(cx, |theme| {
        theme.appearance = if dark {
            Appearance::Dark
        } else {
            Appearance::Light
        };
        theme.accent = accent;
        theme.high_contrast = high_contrast;
        theme.reduced_motion = reduced_motion;
        theme.reduced_transparency = false;
        theme.font_size = gpui::px(body);
        theme.font_family = tokens::system_font_family().into();
        theme.clock = clock;
        theme.first_weekday = first_weekday;
    });
    if repaint && !fed {
        cx.refresh_windows();
    }
}
