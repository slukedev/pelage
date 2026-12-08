//! Keeping the display awake: the Inhibit portal's `Inhibit` with the `Idle` flag, which stops
//! the session going idle (screen blanking, the lock screen and idle suspend), released by
//! closing its request; without the portal, `org.freedesktop.ScreenSaver.Inhibit`, released
//! with its cookie. Both answer over D-Bus, so the inhibition starts on the background executor
//! and the token releases it from there, whenever it is dropped.
//!
//! So `keep_awake` answers before the desktop does. When neither service inhibits, the token
//! holds nothing and the failure is logged at `warn`, naming the service and never the reason.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

use ashpd::zbus::zvariant;
use gpui::BackgroundExecutor;

use super::bus::{self, Fault, PORTAL_DESTINATION};
use crate::core::system::SystemError;

const INHIBIT_INTERFACE: &str = "org.freedesktop.portal.Inhibit";
const REQUEST_INTERFACE: &str = "org.freedesktop.portal.Request";
const SCREEN_SAVER: &str = "org.freedesktop.ScreenSaver";
const SCREEN_SAVER_PATH: &str = "/org/freedesktop/ScreenSaver";
/// `Idle` in the portal's flags (`Logout` 1, `UserSwitch` 2, `Suspend` 4, `Idle` 8).
pub(super) const IDLE: u32 = 8;

/// What an inhibition holds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Held {
    /// The request is on its way.
    Starting,
    /// The portal's request handle.
    Portal(zvariant::OwnedObjectPath),
    /// The screen saver's cookie.
    ScreenSaver(u32),
    /// Released, or it never started.
    Released,
}

impl Held {
    /// Marks this released and hands back what must still be released on the bus.
    pub(super) fn release(&mut self) -> Option<Held> {
        match std::mem::replace(self, Held::Released) {
            Held::Starting | Held::Released => None,
            held => Some(held),
        }
    }

    /// Takes `held` from a finished request, unless the token was already dropped: then it is
    /// handed back to be released at once.
    pub(super) fn settle(&mut self, held: Held) -> Option<Held> {
        match self {
            Held::Starting => {
                *self = held;
                None
            }
            _ => Some(held),
        }
    }
}

/// The token behind an `AwakeGuard`.
pub(super) struct Inhibition {
    held: Arc<Mutex<Held>>,
    executor: BackgroundExecutor,
}

impl std::fmt::Debug for Inhibition {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Inhibition")
    }
}

impl Inhibition {
    /// Starts inhibiting on `executor`; the inhibition holds until the returned token drops.
    pub(super) fn start(
        executor: BackgroundExecutor,
        parent_window: String,
        app_name: String,
        reason: String,
    ) -> Self {
        let held = Arc::new(Mutex::new(Held::Starting));
        let slot = Arc::clone(&held);
        executor
            .spawn(async move {
                let started = inhibit(&parent_window, &app_name, &reason).await;
                let leftover = match started {
                    Ok(started) => lock(&slot).settle(started),
                    Err(error) => {
                        log::warn!("keep_awake: the session may still go idle: {error}");
                        lock(&slot).release();
                        None
                    }
                };
                if let Some(leftover) = leftover {
                    uninhibit(leftover).await;
                }
            })
            .detach();
        Self { held, executor }
    }
}

impl Drop for Inhibition {
    fn drop(&mut self) {
        if let Some(held) = lock(&self.held).release() {
            self.executor.spawn(uninhibit(held)).detach();
        }
    }
}

fn lock(held: &Mutex<Held>) -> std::sync::MutexGuard<'_, Held> {
    held.lock().unwrap_or_else(PoisonError::into_inner)
}

pub(super) async fn inhibit(
    parent_window: &str,
    app_name: &str,
    reason: &str,
) -> Result<Held, SystemError> {
    let connection = bus::session().await?;
    let options = HashMap::from([("reason", zvariant::Value::from(reason))]);
    let portal = connection
        .call_method(
            Some(PORTAL_DESTINATION),
            bus::PORTAL_PATH,
            Some(INHIBIT_INTERFACE),
            "Inhibit",
            &(parent_window, IDLE, options),
        )
        .await;
    let error = match portal {
        Ok(reply) => {
            let handle: zvariant::OwnedObjectPath = reply
                .body()
                .deserialize()
                .map_err(|error| SystemError::Failed(format!("Inhibit portal: {error}")))?;
            return Ok(Held::Portal(handle));
        }
        Err(error) => error,
    };
    if bus::fault(&error) != Fault::Missing {
        return Err(bus::bus_error(&error, "the Inhibit portal"));
    }
    let cookie = connection
        .call_method(
            Some(SCREEN_SAVER),
            SCREEN_SAVER_PATH,
            Some(SCREEN_SAVER),
            "Inhibit",
            &(app_name, reason),
        )
        .await
        .and_then(|reply| reply.body().deserialize::<u32>())
        .map_err(|error| {
            bus::bus_error(
                &error,
                "xdg-desktop-portal with the Inhibit portal, or org.freedesktop.ScreenSaver",
            )
        })?;
    Ok(Held::ScreenSaver(cookie))
}

pub(super) async fn uninhibit(held: Held) {
    let Ok(connection) = bus::session().await else {
        return;
    };
    let released = match &held {
        Held::Portal(handle) => {
            connection
                .call_method(
                    Some(PORTAL_DESTINATION),
                    handle.as_ref(),
                    Some(REQUEST_INTERFACE),
                    "Close",
                    &(),
                )
                .await
        }
        Held::ScreenSaver(cookie) => {
            connection
                .call_method(
                    Some(SCREEN_SAVER),
                    SCREEN_SAVER_PATH,
                    Some(SCREEN_SAVER),
                    "UnInhibit",
                    &(*cookie,),
                )
                .await
        }
        Held::Starting | Held::Released => return,
    };
    if let Err(error) = released {
        log::warn!("keep_awake release: {}", bus::describe(&error));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn handle() -> Held {
        Held::Portal(
            zvariant::OwnedObjectPath::try_from("/org/freedesktop/portal/desktop/request/1_2/t")
                .unwrap(),
        )
    }

    #[test]
    fn a_started_inhibition_is_kept_until_released() {
        let mut held = Held::Starting;
        assert_eq!(held.settle(handle()), None);
        assert_eq!(held, handle());
        assert_eq!(held.release(), Some(handle()));
        assert_eq!(held, Held::Released);
        assert_eq!(held.release(), None);
    }

    #[test]
    fn dropping_before_the_inhibit_returns_releases_it_when_it_does() {
        let mut held = Held::Starting;
        assert_eq!(held.release(), None);
        assert_eq!(
            held.settle(Held::ScreenSaver(7)),
            Some(Held::ScreenSaver(7))
        );
        assert_eq!(held, Held::Released);
    }

    #[test]
    fn idle_is_the_portals_idle_flag() {
        assert_eq!(IDLE, 8);
    }
}
