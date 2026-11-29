//! Whether an X11 window manager runs. GPUI falls back to server decorations whenever no
//! compositor runs, but with no window manager at all nothing draws them, so the header bar
//! draws its own window controls and a close button stays reachable.

use gpui::{App, Global};
use x11rb::connection::Connection;
use x11rb::protocol::xproto::{AtomEnum, ConnectionExt, Window};

/// Set once the check has answered; until then a window manager is assumed.
struct Unmanaged(bool);

impl Global for Unmanaged {}

pub(crate) fn unmanaged(cx: &App) -> bool {
    cx.try_global::<Unmanaged>().is_some_and(|u| u.0)
}

/// Asks the X server off the UI thread, once; on Wayland the compositor is the window manager.
pub(crate) fn init(cx: &mut App) {
    if cx.compositor_name() != "X11" {
        return;
    }
    let check = cx.background_executor().spawn(async {
        x11_window_manager().unwrap_or_else(|error| {
            log::debug!("could not ask X11 for a window manager: {error}");
            true
        })
    });
    cx.spawn(async move |cx| {
        let managed = check.await;
        if !managed {
            log::info!("no X11 window manager: the header bar draws the window controls");
        }
        cx.update(|cx| {
            cx.set_global(Unmanaged(!managed));
            if !managed {
                cx.refresh_windows();
            }
        });
    })
    .detach();
}

/// EWMH's check: the root names a window that names itself in `_NET_SUPPORTING_WM_CHECK`.
fn x11_window_manager() -> Result<bool, Box<dyn std::error::Error>> {
    let (conn, screen) = x11rb::connect(None)?;
    let root = conn
        .setup()
        .roots
        .get(screen)
        .ok_or("no such X11 screen")?
        .root;
    let atom = conn
        .intern_atom(true, b"_NET_SUPPORTING_WM_CHECK")?
        .reply()?
        .atom;
    if atom == x11rb::NONE {
        return Ok(false);
    }
    let named = |window: Window| -> Result<Option<Window>, Box<dyn std::error::Error>> {
        let reply = conn
            .get_property(false, window, atom, AtomEnum::WINDOW, 0, 1)?
            .reply()?;
        Ok(reply.value32().and_then(|mut values| values.next()))
    };
    let Some(child) = named(root)? else {
        return Ok(false);
    };
    Ok(named(child).ok().flatten() == Some(child))
}
