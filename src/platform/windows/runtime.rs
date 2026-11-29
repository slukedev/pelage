use std::mem::ManuallyDrop;

use ::windows::Win32::UI::WindowsAndMessaging::MSG;
use gpui::{App, Global};

use crate::platform::windows::{menus, surface, theme};

/// The Windows App Runtime for GPUI's UI thread, started the first time a window hosts a control.
///
/// It is never shut down: GPUI drops globals in no set order at exit, and XAML must outlive every
/// island. The process ending reclaims it.
struct Runtime {
    winui: Option<ManuallyDrop<winui::WinUi>>,
}

impl Global for Runtime {}

const DEPLOYMENT: winui::Deployment = if cfg!(feature = "self-contained") {
    winui::Deployment::SelfContained
} else {
    winui::Deployment::FrameworkDependent
};

/// Starts WinUI on first use. `false` means controls render as nothing while keeping their place;
/// the reason is logged once.
pub(crate) fn ensure(cx: &mut App) -> bool {
    if let Some(runtime) = cx.try_global::<Runtime>() {
        return runtime.winui.is_some();
    }
    log::info!("NGDIAG ensure");
    theme::watch(cx);
    log::info!("NGDIAG theme watched");
    let options = winui::Options {
        deployment: DEPLOYMENT,
        show_install_prompt: false,
    };
    let winui = match winui::WinUi::init(options) {
        Ok(winui) => {
            log::info!("NGDIAG winui ready");
            install_message_filter(cx);
            Some(ManuallyDrop::new(winui))
        }
        Err(error) => {
            log::error!(
                "native-gpui: WinUI controls are unavailable and render as nothing. {error}"
            );
            None
        }
    };
    let ready = winui.is_some();
    cx.set_global(Runtime { winui });
    ready
}

pub(crate) fn ready(cx: &App) -> bool {
    cx.try_global::<Runtime>()
        .is_some_and(|runtime| runtime.winui.is_some())
}

/// Menu chords first, while an island holds focus; then Tab from GPUI into the islands; then XAML's
/// own keyboard handling, which must see every message before it is translated.
fn install_message_filter(cx: &App) {
    let app = cx.to_async();
    let mut previous = gpui_windows::clear_message_filter();
    gpui_windows::set_message_filter(Box::new(move |msg: &MSG| {
        if menus::intercept(msg, &app) || surface::tab_into_islands(msg) {
            return true;
        }
        // SAFETY: `msg` is a live MSG, and windows 0.62's MSG has the layout winui's has.
        if unsafe { winui::pre_translate_raw((msg as *const MSG).cast()) } {
            return true;
        }
        previous.as_mut().is_some_and(|filter| filter(msg))
    }));
}
