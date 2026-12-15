//! App services: notifications and their buttons, the app badge, sharing, opening a link, the
//! file manager, opening at login, keeping the display awake, asking for attention, secure
//! storage, the clipboard, dropped files, a tray item, taskbar progress, the system state and the
//! app's phase, in one settings window built from native controls. Clicks on its notifications,
//! links and files the system hands it, and a second launch show up as a toast; a second launch
//! on Windows or Linux hands its command line to the first and exits. It registers the
//! `pelage-services` scheme where an install does not, so `pelage-services://hello` opens it,
//! and, where the system offers one, a background refresh about every 15 minutes. A row the
//! platform cannot offer is not shown; the last line names what is missing here.
//!
//! Run it with `cargo run --example app_services`; on iOS `scripts/ios/run.sh app_services`, on
//! Android `scripts/android/run.sh app_services`. On macOS notifications, the badge and opening
//! at login need the app bundle a real app ships as.

use std::collections::HashSet;
use std::path::PathBuf;
use std::time::Duration;

use gpui::{
    App, Bounds, Context, ExternalPaths, Render, ScrollHandle, SharedString, Subscription, Task,
    Window, WindowBounds, WindowOptions, div, prelude::*, px, size,
};
use pelage::core::sidebar::SidebarMetrics;
use pelage::system::{
    self, Activation, AppDirs, AppInfo, AppPhase, Attention, AwakeGuard, Capability,
    ClipboardContent, ClipboardOptions, DeviceKind, Instance, LoginItemStatus, Notification,
    NotificationAction, NotificationId, NotificationPermission, Os, Reachability, Secret,
    SecureStore, ShareItem, ShareOutcome, SystemError, SystemInfo, SystemState, TaskbarProgress,
    ThermalState, Tray, TrayEvent, TrayIcon, TrayItem, TrayMenuItem,
};
use pelage::{
    Alert, AlertRole, FormRow, FormSection, Haptic, LabelAlign, Toast, form_button_row, form_row,
    form_section, haptic, install_menus, native_form, native_label, native_root, native_scroll,
    native_stepper, present_alert, show_toast, tokens, window_options,
};
use zeroize::Zeroizing;

const LINK: &str = "https://github.com/slukedev/pelage";
/// The scheme this example opens for, `pelage-services://...`.
const SCHEME: &str = "pelage-services";
const ACCOUNT: &str = "app-services-example";
const BADGE_MAX: u32 = 99;
const ATTENTION_DELAY: Duration = Duration::from_secs(5);
const PROGRESS_STEP: u32 = 10;
/// The tray icon's side in pixels: drawn at twice the 16-point size menu bars and tray areas use.
const TRAY_ICON_SIDE: u32 = 32;

/// The calls that run in the background. A button stays disabled while its call runs, so a
/// second tap does nothing.
#[derive(Copy, Clone, PartialEq, Eq, Hash, Debug)]
enum Op {
    Allow,
    Notify,
    Withdraw,
    WithdrawAll,
    Settings,
    Badge,
    ShareLink,
    ShareFile,
    OpenLink,
    Reveal,
    Login,
    Attention,
    SaveSecret,
    LoadSecret,
    DeleteSecret,
    Copy,
    Paste,
    Drop,
    Tray,
    Progress,
}

impl Op {
    /// What failed, finishing "Couldn’t …".
    fn verb(self) -> &'static str {
        match self {
            Op::Allow => "ask to allow notifications",
            Op::Notify => "send the notification",
            Op::Withdraw => "remove the notification",
            Op::WithdrawAll => "remove the notifications",
            Op::Settings => "open notification settings",
            Op::Badge => "set the badge",
            Op::ShareLink => "share the link",
            Op::ShareFile => "share the file",
            Op::OpenLink => "open the link",
            Op::Reveal => "show the folder",
            Op::Login => "change Open at Login",
            Op::Attention => "request attention",
            Op::SaveSecret => "save the secret",
            Op::LoadSecret => "load the secret",
            Op::DeleteSecret => "delete the secret",
            Op::Copy => "copy",
            Op::Paste => "paste",
            Op::Drop => "take the dropped files",
            Op::Tray => "show the tray item",
            Op::Progress => "show the progress",
        }
    }
}

struct Services {
    app: AppInfo,
    host: SystemInfo,
    dirs: Option<Result<AppDirs, SystemError>>,
    scroll: ScrollHandle,
    pending: HashSet<Op>,
    /// `None` until the system answers; an error when it cannot say.
    permission: Option<Result<NotificationPermission, SystemError>>,
    sent: Option<NotificationId>,
    /// What the stepper shows, and what the system last accepted.
    badge: u32,
    badge_shown: u32,
    login: Option<LoginItemStatus>,
    login_wanted: Option<bool>,
    awake: Option<AwakeGuard>,
    secret: Zeroizing<String>,
    secret_status: Option<SharedString>,
    /// What the last paste or drop held, described without its contents.
    clipboard_status: Option<SharedString>,
    tray: Option<TrayItem>,
    progress: u32,
    progress_shown: u32,
    state: SystemState,
    _state: Option<Subscription>,
    phase: AppPhase,
    _phase: Option<Subscription>,
    _network: Option<Subscription>,
}

impl Services {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        cx.observe_global::<SidebarMetrics>(|_, cx| cx.notify())
            .detach();
        // Permission and login items can change in the system's settings while the app is in
        // the background: read them again whenever the window comes back.
        cx.observe_window_activation(window, |this, window, cx| {
            if window.is_window_active() {
                this.refresh(cx);
            }
        })
        .detach();
        let dirs = cx
            .background_executor()
            .spawn(async move { system::app_dirs() });
        cx.spawn(async move |this, cx| {
            let dirs = dirs.await;
            this.update(cx, |this, cx| {
                this.dirs = Some(dirs);
                cx.notify();
            })
            .ok();
        })
        .detach();

        let mut services = Self {
            app: system::app_info(),
            host: system::system_info(),
            dirs: None,
            scroll: ScrollHandle::new(),
            pending: HashSet::new(),
            permission: None,
            sent: None,
            badge: 0,
            badge_shown: 0,
            login: None,
            login_wanted: None,
            awake: None,
            secret: Zeroizing::new(String::new()),
            secret_status: None,
            clipboard_status: None,
            tray: None,
            progress: 0,
            progress_shown: 0,
            state: SystemState::default(),
            _state: None,
            phase: AppPhase::Active,
            _phase: None,
            _network: None,
        };
        if [Capability::Power, Capability::Network, Capability::Thermal]
            .iter()
            .any(|capability| system::supports(*capability))
        {
            let this = cx.entity().downgrade();
            services._state = Some(system::observe_system_state(cx, move |state, cx| {
                this.update(cx, |this, cx| {
                    this.state = state;
                    cx.notify();
                })
                .ok();
            }));
            services.state = system::system_state(cx);
        }
        if system::supports(Capability::Network) {
            services._network = Some(system::observe_network(cx, |network, _| {
                log::info!("app_services: network: {:?}", network.reachability);
            }));
        }
        if system::supports(Capability::Lifecycle) {
            let this = cx.entity().downgrade();
            services._phase = Some(system::observe_app_phase(cx, move |phase, cx| {
                log::info!("app_services: phase: {phase:?}");
                this.update(cx, |this, cx| {
                    this.phase = phase;
                    cx.notify();
                })
                .ok();
            }));
            services.phase = system::app_phase(cx);
        }
        services.refresh(cx);
        services
    }

    fn busy(&self, op: Op) -> bool {
        self.pending.contains(&op)
    }

    /// Save, load and delete take turns, so a load never races a save.
    fn secret_busy(&self) -> bool {
        [Op::SaveSecret, Op::LoadSecret, Op::DeleteSecret]
            .iter()
            .any(|op| self.busy(*op))
    }

    /// Marks `op` as running; `false` when it already is.
    fn begin(&mut self, op: Op, cx: &mut Context<Self>) -> bool {
        let fresh = self.pending.insert(op);
        cx.notify();
        fresh
    }

    /// Awaits `task` off the UI thread, then hands its value to `done`, or shows why it failed.
    /// If the window closed meanwhile, nothing happens.
    fn finish<T: 'static>(
        &mut self,
        op: Op,
        task: Task<Result<T, SystemError>>,
        window: &mut Window,
        cx: &mut Context<Self>,
        done: impl FnOnce(&mut Self, T, &mut Window, &mut Context<Self>) + 'static,
    ) {
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            this.update_in(cx, |this, window, cx| {
                this.pending.remove(&op);
                match result {
                    Ok(value) => done(this, value, window, cx),
                    Err(error) => this.failed(op, &error, window, cx),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn failed(&mut self, op: Op, error: &SystemError, window: &mut Window, cx: &mut App) {
        if *error == SystemError::Denied && matches!(op, Op::Allow | Op::Notify | Op::Badge) {
            self.permission = Some(Ok(NotificationPermission::Denied));
        }
        haptic(Haptic::Error, window, cx);
        show_toast(Toast::new(self.explain(op, error)), window, cx);
    }

    /// One or two short sentences a person can act on.
    fn explain(&self, op: Op, error: &SystemError) -> String {
        let verb = op.verb();
        match error {
            SystemError::Denied => match op {
                Op::Allow | Op::Notify | Op::Badge => format!(
                    "Notifications are off for {}. Turn them on in {}.",
                    self.app.name,
                    settings_app(self.host.os)
                ),
                Op::Login => format!(
                    "{} can’t open at login. Allow it in {}.",
                    self.app.name,
                    settings_app(self.host.os)
                ),
                Op::SaveSecret | Op::LoadSecret | Op::DeleteSecret => {
                    format!("Access to {} was refused.", store_name(self.host.os))
                }
                _ => format!("Couldn’t {verb}: not allowed."),
            },
            SystemError::Unavailable(what) => unavailable(verb, what),
            SystemError::Failed(what) => format!("Couldn’t {verb}: {what}"),
            SystemError::InvalidInput(rule) => format!("Couldn’t {verb}: {rule}"),
            _ => format!("Couldn’t {verb}."),
        }
    }

    /// Reads what the user can change elsewhere, quietly: an error leaves the row as it was.
    fn refresh(&mut self, cx: &mut Context<Self>) {
        if system::supports(Capability::Notifications) && !self.busy(Op::Allow) {
            let permission = system::notification_permission(cx);
            cx.spawn(async move |this, cx| {
                let permission = permission.await;
                this.update(cx, |this, cx| {
                    if !this.busy(Op::Allow) {
                        this.permission = Some(permission);
                        cx.notify();
                    }
                })
                .ok();
            })
            .detach();
        }
        if system::supports(Capability::LaunchAtLogin) && !self.busy(Op::Login) {
            let status = system::launch_at_login(cx);
            cx.spawn(async move |this, cx| {
                let status = status.await.ok();
                this.update(cx, |this, cx| {
                    if !this.busy(Op::Login) {
                        this.login = status;
                        cx.notify();
                    }
                })
                .ok();
            })
            .detach();
        }
    }

    fn dirs(&self) -> Result<&AppDirs, SystemError> {
        match &self.dirs {
            Some(Ok(dirs)) => Ok(dirs),
            Some(Err(error)) => Err(error.clone()),
            None => Err(SystemError::Unavailable("the app’s folders".into())),
        }
    }

    // Notifications.

    fn allow_notifications(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.begin(Op::Allow, cx) {
            return;
        }
        let asked = system::request_notification_permission(window, cx);
        self.finish(Op::Allow, asked, window, cx, |this, permission, _, _| {
            this.permission = Some(Ok(permission));
        });
    }

    fn send_notification(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.begin(Op::Notify, cx) {
            return;
        }
        let mut notification = Notification::new("Test notification")
            .body(format!("Sent from {}.", self.app.name))
            .thread("test");
        if system::supports(Capability::NotificationActions) {
            notification = notification
                .action(NotificationAction::reply("reply", "Reply").placeholder("Message"))
                .action(NotificationAction::button("open", "Open"))
                .action(NotificationAction::destructive("dismiss", "Dismiss"));
        }
        let posted = system::notify(notification, cx);
        self.finish(Op::Notify, posted, window, cx, |this, id, window, cx| {
            this.sent = Some(id);
            haptic(Haptic::Success, window, cx);
        });
    }

    fn withdraw_notification(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.sent.clone() else {
            return;
        };
        if !self.begin(Op::Withdraw, cx) {
            return;
        }
        let withdrawn = system::withdraw_notification(&id, cx);
        self.finish(
            Op::Withdraw,
            withdrawn,
            window,
            cx,
            move |this, (), _, _| {
                if this.sent.as_ref() == Some(&id) {
                    this.sent = None;
                }
            },
        );
    }

    fn withdraw_all_notifications(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.begin(Op::WithdrawAll, cx) {
            return;
        }
        let withdrawn = system::withdraw_all_notifications(cx);
        self.finish(Op::WithdrawAll, withdrawn, window, cx, |this, (), _, _| {
            this.sent = None;
        });
    }

    fn open_notification_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.begin(Op::Settings, cx) {
            return;
        }
        let opened = system::open_notification_settings(window, cx);
        self.finish(Op::Settings, opened, window, cx, |_, (), _, _| {});
    }

    /// Steps can come faster than the system answers: one call runs at a time, and when it
    /// returns the latest count goes next.
    fn set_badge(&mut self, count: u32, window: &mut Window, cx: &mut Context<Self>) {
        if count != self.badge {
            haptic(Haptic::Selection, window, cx);
        }
        self.badge = count;
        cx.notify();
        if !self.busy(Op::Badge) {
            self.push_badge(window, cx);
        }
    }

    fn push_badge(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.badge == self.badge_shown || !self.begin(Op::Badge, cx) {
            return;
        }
        let count = self.badge;
        let set = system::set_badge(Some(count), window, cx);
        cx.spawn_in(window, async move |this, cx| {
            let result = set.await;
            this.update_in(cx, |this, window, cx| {
                this.pending.remove(&Op::Badge);
                match result {
                    Ok(()) => {
                        this.badge_shown = count;
                        this.push_badge(window, cx);
                    }
                    Err(error) => {
                        this.badge = this.badge_shown;
                        this.failed(Op::Badge, &error, window, cx);
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    // Sharing and files.

    fn share_link(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.begin(Op::ShareLink, cx) {
            return;
        }
        let shared = system::share(vec![ShareItem::Url(LINK.into())], window, cx);
        self.finish(Op::ShareLink, shared, window, cx, shared_toast);
    }

    fn open_link(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.begin(Op::OpenLink, cx) {
            return;
        }
        let opened = system::open_url(LINK, cx);
        self.finish(Op::OpenLink, opened, window, cx, |_, (), _, _| {});
    }

    fn share_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let cache = match self.dirs() {
            Ok(dirs) => dirs.cache.clone(),
            Err(error) => return self.failed(Op::ShareFile, &error, window, cx),
        };
        if !self.begin(Op::ShareFile, cx) {
            return;
        }
        let note = format!("Shared from {}.\n", self.app.name);
        let written = cx.background_executor().spawn(async move {
            let path = cache.join("Note.txt");
            std::fs::write(&path, note)
                .map(|()| path)
                .map_err(|error| SystemError::Failed(error.to_string()))
        });
        cx.spawn_in(window, async move |this, cx| {
            let shared = match written.await {
                Ok(path) => this.update_in(cx, |_, window, cx| share_path(path, window, cx)),
                Err(error) => Ok(Task::ready(Err(error))),
            };
            let Ok(shared) = shared else {
                return;
            };
            let result = shared.await;
            this.update_in(cx, |this, window, cx| {
                this.pending.remove(&Op::ShareFile);
                match result {
                    Ok(outcome) => shared_toast(this, outcome, window, cx),
                    Err(error) => this.failed(Op::ShareFile, &error, window, cx),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn reveal_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let data = match self.dirs() {
            Ok(dirs) => dirs.data.clone(),
            Err(error) => return self.failed(Op::Reveal, &error, window, cx),
        };
        if !self.begin(Op::Reveal, cx) {
            return;
        }
        let revealed = system::reveal_in_file_manager(&data, window, cx);
        self.finish(Op::Reveal, revealed, window, cx, |_, (), _, _| {});
    }

    // General.

    fn set_login(&mut self, on: bool, window: &mut Window, cx: &mut Context<Self>) {
        if !self.begin(Op::Login, cx) {
            return;
        }
        self.login_wanted = Some(on);
        let set = system::set_launch_at_login(on, window, cx);
        cx.spawn_in(window, async move |this, cx| {
            let result = set.await;
            this.update_in(cx, |this, window, cx| {
                this.pending.remove(&Op::Login);
                this.login_wanted = None;
                match result {
                    Ok(status) => this.login = Some(status),
                    Err(error) => this.failed(Op::Login, &error, window, cx),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn set_awake(&mut self, on: bool, window: &mut Window, cx: &mut Context<Self>) {
        if !on {
            self.awake = None;
        } else if self.awake.is_none() {
            let reason = format!("Keep Display Awake is on in {}", self.app.name);
            match system::keep_awake(&reason, window, cx) {
                Ok(guard) => self.awake = Some(guard),
                Err(error) => {
                    let message = match error {
                        SystemError::Unavailable(what) => {
                            unavailable("keep the display awake", &what)
                        }
                        SystemError::Failed(what) => {
                            format!("Couldn’t keep the display awake: {what}")
                        }
                        _ => "Couldn’t keep the display awake.".to_owned(),
                    };
                    show_toast(Toast::new(message), window, cx);
                }
            }
        }
        cx.notify();
    }

    fn request_attention(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.begin(Op::Attention, cx) {
            return;
        }
        cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(ATTENTION_DELAY).await;
            this.update_in(cx, |this, window, cx| {
                this.pending.remove(&Op::Attention);
                system::request_attention(Attention::Informational, window, cx);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    // The clipboard and dropped files. What was pasted or dropped is described by its kind and
    // size, never shown or logged.

    fn copy(&mut self, sensitive: bool, window: &mut Window, cx: &mut Context<Self>) {
        let content = if sensitive {
            if self.secret.is_empty() {
                return;
            }
            ClipboardContent::Text(self.secret.as_str().to_owned())
        } else {
            ClipboardContent::Url(LINK.to_owned())
        };
        if !self.begin(Op::Copy, cx) {
            return;
        }
        let copied =
            system::write_clipboard(content, ClipboardOptions::new().sensitive(sensitive), cx);
        self.finish(Op::Copy, copied, window, cx, move |_, (), window, cx| {
            let message = if sensitive {
                "Secret copied"
            } else {
                "Link copied"
            };
            show_toast(Toast::new(message), window, cx);
        });
    }

    fn paste(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.begin(Op::Paste, cx) {
            return;
        }
        let pasted = system::read_clipboard(cx);
        self.finish(Op::Paste, pasted, window, cx, |this, content, _, _| {
            this.clipboard_status = Some(describe(content.as_ref()).into());
        });
    }

    fn dropped(&mut self, paths: &ExternalPaths, window: &mut Window, cx: &mut Context<Self>) {
        if !self.begin(Op::Drop, cx) {
            return;
        }
        let files = system::dropped_files(paths, cx);
        self.finish(Op::Drop, files, window, cx, |this, files, _, _| {
            this.clipboard_status = Some(format!("Dropped {}", count(files.len(), "file")).into());
        });
    }

    // The tray item and taskbar progress.

    fn set_tray(&mut self, on: bool, window: &mut Window, cx: &mut Context<Self>) {
        if !on {
            self.tray = None;
            cx.notify();
            return;
        }
        if self.tray.is_some() || !self.begin(Op::Tray, cx) {
            return;
        }
        let tray = Tray::new(TrayIcon::png(tray_icon()).template(true))
            .tooltip(self.app.name.clone())
            .menu([
                TrayMenuItem::action("show", format!("Show {}", self.app.name)),
                TrayMenuItem::separator(),
                TrayMenuItem::action("quit", "Quit"),
            ]);
        let shown = system::show_tray(tray, cx, |event, cx| match event {
            TrayEvent::Action(id) if id == "quit" => cx.quit(),
            _ => cx.activate(true),
        });
        self.finish(Op::Tray, shown, window, cx, |this, item, _, _| {
            this.tray = Some(item);
        });
    }

    /// As with the badge, one call runs at a time and the latest value goes next.
    fn set_progress(&mut self, percent: u32, window: &mut Window, cx: &mut Context<Self>) {
        self.progress = percent;
        cx.notify();
        if !self.busy(Op::Progress) {
            self.push_progress(window, cx);
        }
    }

    fn push_progress(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.progress == self.progress_shown || !self.begin(Op::Progress, cx) {
            return;
        }
        let percent = self.progress;
        let progress = if percent == 0 {
            TaskbarProgress::Hidden
        } else {
            TaskbarProgress::Normal(f64::from(percent) / 100.)
        };
        let set = system::set_taskbar_progress(progress, window, cx);
        cx.spawn_in(window, async move |this, cx| {
            let result = set.await;
            this.update_in(cx, |this, window, cx| {
                this.pending.remove(&Op::Progress);
                match result {
                    Ok(()) => {
                        this.progress_shown = percent;
                        this.push_progress(window, cx);
                    }
                    Err(error) => {
                        this.progress = this.progress_shown;
                        this.failed(Op::Progress, &error, window, cx);
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    // Secure storage. The secret is never shown or logged: a load only says whether it
    // matches what is typed, or how long it is.

    fn save_secret(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.secret.is_empty() || self.secret_busy() || !self.begin(Op::SaveSecret, cx) {
            return;
        }
        let secret = Secret::from(String::clone(&self.secret));
        let saved = SecureStore::for_app().save(ACCOUNT, secret, cx);
        self.finish(Op::SaveSecret, saved, window, cx, |this, (), window, cx| {
            this.secret = Zeroizing::new(String::new());
            this.secret_status = Some("Saved".into());
            haptic(Haptic::Success, window, cx);
        });
    }

    fn load_secret(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.secret_busy() || !self.begin(Op::LoadSecret, cx) {
            return;
        }
        // On a thread of the app's own, as a sync engine calls it; `load` does this for the UI.
        let store = SecureStore::for_app();
        let loaded = cx.background_spawn(async move { store.load_blocking(ACCOUNT) });
        self.finish(Op::LoadSecret, loaded, window, cx, |this, secret, _, _| {
            this.secret_status = Some(match secret {
                None => "Nothing saved".into(),
                Some(secret) if this.secret.is_empty() => saved_length(&secret).into(),
                Some(secret) if secret.expose() == this.secret.as_bytes() => {
                    "Matches what you typed".into()
                }
                Some(_) => "Doesn’t match what you typed".into(),
            });
        });
    }

    fn confirm_delete_secret(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.secret_busy() {
            return;
        }
        let alert = Alert::new("Delete Saved Secret?")
            .message(format!(
                "It’s removed from {} on this device.",
                store_name(self.host.os)
            ))
            .button("Cancel", AlertRole::Cancel)
            .button("Delete", AlertRole::Destructive);
        let answer = present_alert(alert, window, cx);
        cx.spawn_in(window, async move |this, cx| {
            if answer.await != Some(1) {
                return;
            }
            this.update_in(cx, |this, window, cx| this.delete_secret(window, cx))
                .ok();
        })
        .detach();
    }

    fn delete_secret(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.secret_busy() || !self.begin(Op::DeleteSecret, cx) {
            return;
        }
        let deleted = SecureStore::for_app().delete(ACCOUNT, cx);
        self.finish(
            Op::DeleteSecret,
            deleted,
            window,
            cx,
            |this, found, _, _| {
                this.secret_status = Some(if found { "Deleted" } else { "Nothing saved" }.into());
            },
        );
    }
}

fn share_path(
    path: PathBuf,
    window: &mut Window,
    cx: &mut App,
) -> Task<Result<ShareOutcome, SystemError>> {
    system::share(vec![ShareItem::File(path)], window, cx)
}

fn shared_toast(
    _: &mut Services,
    outcome: ShareOutcome,
    window: &mut Window,
    cx: &mut Context<Services>,
) {
    if outcome == ShareOutcome::Shared {
        haptic(Haptic::Success, window, cx);
        show_toast(Toast::new("Shared"), window, cx);
    }
}

// The page.

impl Services {
    fn about(&self) -> FormSection {
        let app = &self.app;
        let host = &self.host;
        let version = match &app.build {
            Some(build) => format!("{} ({build})", app.version),
            None => app.version.clone(),
        };
        let system = if host.os_version.is_empty() {
            os_name(host.os).to_owned()
        } else {
            format!("{} {}", os_name(host.os), host.os_version)
        };
        let language = if host.locale == "und" {
            "Unknown".to_owned()
        } else {
            host.locale.clone()
        };
        let device = match &host.device_name {
            Some(name) => name.clone(),
            None => device_name(host.os, host.device).to_owned(),
        };
        form_section().title("About").rows(
            [
                ("name", "Name", app.name.clone()),
                ("id", "Identifier", app.id.clone()),
                ("version", "Version", version),
                ("system", "System", system),
                ("device", "Device", device),
                ("language", "Language", language),
            ]
            .map(|(id, title, value)| info_row(id, title, value, host.os)),
        )
    }

    fn notifications(&self, cx: &mut Context<Self>) -> Option<FormSection> {
        if !system::supports(Capability::Notifications) {
            return None;
        }
        let permission = match &self.permission {
            None => "",
            Some(Ok(NotificationPermission::Granted)) => "Allowed",
            Some(Ok(NotificationPermission::Denied)) => "Not allowed",
            Some(Ok(NotificationPermission::NotDetermined)) => "Not asked yet",
            Some(Ok(NotificationPermission::Provisional)) => "Delivered quietly",
            Some(Ok(_)) => "Unknown",
            Some(Err(_)) => "Unavailable",
        };
        let mut rows = vec![info_row(
            "permission",
            "Permission",
            permission,
            self.host.os,
        )];
        if self.permission == Some(Ok(NotificationPermission::NotDetermined)) {
            rows.push(
                form_button_row(
                    "allow",
                    "Allow Notifications",
                    cx.listener(|this, _: &(), window, cx| this.allow_notifications(window, cx)),
                )
                .enabled(!self.busy(Op::Allow)),
            );
        }
        if system::supports(Capability::Badge) {
            rows.push(self.badge_row(cx));
        }
        rows.push(
            form_button_row(
                "send",
                "Send Test Notification",
                cx.listener(|this, _: &(), window, cx| this.send_notification(window, cx)),
            )
            .enabled(!self.busy(Op::Notify)),
        );
        if self.sent.is_some() {
            rows.push(
                form_button_row(
                    "withdraw",
                    "Remove Test Notification",
                    cx.listener(|this, _: &(), window, cx| this.withdraw_notification(window, cx)),
                )
                .enabled(!self.busy(Op::Withdraw)),
            );
        }
        if self.sent.is_some() {
            rows.push(
                form_button_row(
                    "withdraw-all",
                    "Remove All Notifications",
                    cx.listener(|this, _: &(), window, cx| {
                        this.withdraw_all_notifications(window, cx)
                    }),
                )
                .enabled(!self.busy(Op::WithdrawAll)),
            );
        }
        if system::supports(Capability::NotificationSettings) {
            rows.push(
                form_button_row(
                    "settings",
                    "Notification Settings",
                    cx.listener(|this, _: &(), window, cx| {
                        this.open_notification_settings(window, cx)
                    }),
                )
                .enabled(!self.busy(Op::Settings)),
            );
        }
        let section = form_section().title("Notifications").rows(rows);
        Some(match &self.permission {
            Some(Ok(NotificationPermission::Denied)) => section.description(format!(
                "Turn on notifications for {} in {}.",
                self.app.name,
                settings_app(self.host.os)
            )),
            Some(Err(SystemError::Unavailable(what))) => section.description(needs(what)),
            _ => section,
        })
    }

    fn badge_row(&self, cx: &mut Context<Self>) -> FormRow {
        let count = if self.badge == 0 {
            "None".to_owned()
        } else {
            self.badge.to_string()
        };
        let stepper = native_stepper("badge-stepper", f64::from(self.badge))
            .range(0., f64::from(BADGE_MAX))
            .accessible_label("Badge")
            .on_change(cx.listener(|this, value: &f64, window, cx| {
                let count = value.round().clamp(0., f64::from(BADGE_MAX)) as u32;
                this.set_badge(count, window, cx);
            }));
        let row = form_row("badge", "Badge");
        // Linux's spin button and Windows' NumberBox show the number themselves.
        match self.host.os {
            Os::Linux | Os::Windows => row.control(stepper),
            Os::Android => row.subtitle(count).control(stepper),
            _ => row.control(
                div()
                    .flex()
                    .items_center()
                    .justify_end()
                    .gap(px(12.))
                    .child(value_label("badge-count", &count).tabular(true))
                    .child(stepper),
            ),
        }
    }

    fn share(&self, cx: &mut Context<Self>) -> Option<FormSection> {
        system::supports(Capability::Share).then(|| {
            form_section()
                .title("Share")
                .row(
                    form_button_row(
                        "share-link",
                        "Share Link",
                        cx.listener(|this, _: &(), window, cx| this.share_link(window, cx)),
                    )
                    .enabled(!self.busy(Op::ShareLink)),
                )
                .row(
                    form_button_row(
                        "share-file",
                        "Share This File",
                        cx.listener(|this, _: &(), window, cx| this.share_file(window, cx)),
                    )
                    .enabled(!self.busy(Op::ShareFile)),
                )
        })
    }

    fn files(&self, cx: &mut Context<Self>) -> Option<FormSection> {
        system::supports(Capability::RevealInFileManager).then(|| {
            form_section().title("Files").row(
                form_button_row(
                    "reveal",
                    reveal_label(self.host.os),
                    cx.listener(|this, _: &(), window, cx| this.reveal_folder(window, cx)),
                )
                .enabled(!self.busy(Op::Reveal)),
            )
        })
    }

    fn general(&self, cx: &mut Context<Self>) -> Option<FormSection> {
        let mut rows = Vec::new();
        if system::supports(Capability::LaunchAtLogin) {
            let on = self.login_wanted.unwrap_or(matches!(
                self.login,
                Some(LoginItemStatus::Enabled | LoginItemStatus::RequiresApproval)
            ));
            rows.push(
                form_row("login", "Open at Login")
                    .enabled(!self.busy(Op::Login))
                    .switch(
                        on,
                        cx.listener(|this, on: &bool, window, cx| this.set_login(*on, window, cx)),
                    ),
            );
            if self.login == Some(LoginItemStatus::RequiresApproval) && !self.busy(Op::Login) {
                rows.push(form_row(
                    "login-approval",
                    format!(
                        "Allow {} in {} to finish.",
                        self.app.name,
                        login_settings(self.host.os)
                    ),
                ));
            }
        }
        if system::supports(Capability::KeepAwake) {
            rows.push(form_row("awake", awake_label(self.host.os)).switch(
                self.awake.is_some(),
                cx.listener(|this, on: &bool, window, cx| this.set_awake(*on, window, cx)),
            ));
        }
        if system::supports(Capability::RequestAttention) {
            rows.push(
                form_button_row(
                    "attention",
                    "Request Attention in 5 Seconds",
                    cx.listener(|this, _: &(), window, cx| this.request_attention(window, cx)),
                )
                .enabled(!self.busy(Op::Attention)),
            );
        }
        rows.push(
            form_button_row(
                "open-link",
                "Open the Pelage Repository",
                cx.listener(|this, _: &(), window, cx| this.open_link(window, cx)),
            )
            .enabled(!self.busy(Op::OpenLink)),
        );
        (!rows.is_empty()).then(|| form_section().title("General").rows(rows))
    }

    fn secure_storage(&self, cx: &mut Context<Self>) -> Option<FormSection> {
        if !system::supports(Capability::SecureStorage) {
            return None;
        }
        let idle = !self.secret_busy();
        // The answer goes under the buttons, so they stay where they were when it appears.
        let status = self.secret_status.as_ref().map(|status| {
            info_row(
                "secret-status",
                "Saved Secret",
                status.clone(),
                self.host.os,
            )
        });
        Some(
            form_section()
                .title("Secure Storage")
                .row(form_row("secret", "Secret").secure_entry(
                    SharedString::from(self.secret.as_str().to_owned()),
                    cx.listener(|this, text: &String, _, cx| {
                        this.secret = Zeroizing::new(text.clone());
                        cx.notify();
                    }),
                ))
                .row(
                    form_button_row(
                        "secret-save",
                        "Save Secret",
                        cx.listener(|this, _: &(), window, cx| this.save_secret(window, cx)),
                    )
                    .enabled(idle && !self.secret.is_empty()),
                )
                .row(
                    form_button_row(
                        "secret-load",
                        "Load Secret",
                        cx.listener(|this, _: &(), window, cx| this.load_secret(window, cx)),
                    )
                    .enabled(idle),
                )
                .row(
                    form_button_row(
                        "secret-delete",
                        "Delete Secret…",
                        cx.listener(|this, _: &(), window, cx| {
                            this.confirm_delete_secret(window, cx)
                        }),
                    )
                    .destructive()
                    .enabled(idle),
                )
                .rows(status)
                .description(store_description(self.host.os)),
        )
    }

    fn clipboard(&self, cx: &mut Context<Self>) -> Option<FormSection> {
        if !system::supports(Capability::Clipboard) {
            return None;
        }
        let status = self
            .clipboard_status
            .clone()
            .unwrap_or_else(|| "Drop files on this window".into());
        Some(
            form_section()
                .title("Clipboard")
                .row(
                    form_button_row(
                        "copy-link",
                        "Copy Link",
                        cx.listener(|this, _: &(), window, cx| this.copy(false, window, cx)),
                    )
                    .enabled(!self.busy(Op::Copy)),
                )
                .row(
                    form_button_row(
                        "copy-secret",
                        "Copy Secret Privately",
                        cx.listener(|this, _: &(), window, cx| this.copy(true, window, cx)),
                    )
                    .enabled(!self.busy(Op::Copy) && !self.secret.is_empty()),
                )
                .row(
                    form_button_row(
                        "paste",
                        "Paste",
                        cx.listener(|this, _: &(), window, cx| this.paste(window, cx)),
                    )
                    .enabled(!self.busy(Op::Paste)),
                )
                .row(info_row(
                    "clipboard-status",
                    "Last Paste or Drop",
                    status,
                    self.host.os,
                ))
                .description("Copy Secret Privately copies the secret typed under Secure Storage."),
        )
    }

    fn tray_and_progress(&self, cx: &mut Context<Self>) -> Option<FormSection> {
        let mut rows = Vec::new();
        if system::supports(Capability::Tray) {
            rows.push(
                form_row("tray", tray_label(self.host.os))
                    .enabled(!self.busy(Op::Tray))
                    .switch(
                        self.tray.is_some(),
                        cx.listener(|this, on: &bool, window, cx| this.set_tray(*on, window, cx)),
                    ),
            );
        }
        if system::supports(Capability::TaskbarProgress) {
            let shown = if self.progress == 0 {
                "Hidden".to_owned()
            } else {
                format!("{}%", self.progress)
            };
            let stepper = native_stepper("progress-stepper", f64::from(self.progress))
                .range(0., 100.)
                .increment(f64::from(PROGRESS_STEP))
                .accessible_label(progress_label(self.host.os))
                .on_change(cx.listener(|this, value: &f64, window, cx| {
                    let percent = value.round().clamp(0., 100.) as u32;
                    this.set_progress(percent, window, cx);
                }));
            let row = form_row("progress", progress_label(self.host.os));
            rows.push(match self.host.os {
                Os::Linux | Os::Windows => row.control(stepper),
                _ => row.control(
                    div()
                        .flex()
                        .items_center()
                        .justify_end()
                        .gap(px(12.))
                        .child(value_label("progress-value", &shown).tabular(true))
                        .child(stepper),
                ),
            });
        }
        (!rows.is_empty()).then(|| form_section().title(tray_section(self.host.os)).rows(rows))
    }

    fn system_state(&self) -> Option<FormSection> {
        let os = self.host.os;
        let mut rows = Vec::new();
        if system::supports(Capability::Power) {
            let power = self.state.power;
            rows.push(info_row(
                "low-power",
                "Low Power Mode",
                yes_no(power.low_power_mode),
                os,
            ));
            rows.push(info_row(
                "on-battery",
                "On Battery",
                yes_no(power.on_battery),
                os,
            ));
        }
        if system::supports(Capability::Network) {
            let network = self.state.network;
            let reachability = match network.reachability {
                Reachability::Online => "Online",
                Reachability::Limited => "Limited",
                Reachability::Offline => "Offline",
                _ => "Unknown",
            };
            rows.push(info_row("network", "Network", reachability, os));
            rows.push(info_row(
                "metered",
                "Metered",
                yes_no(network.expensive),
                os,
            ));
        }
        if system::supports(Capability::Lifecycle) {
            let phase = match self.phase {
                AppPhase::Active => "Active",
                AppPhase::Inactive => "Inactive",
                AppPhase::Background => "In the Background",
                _ => "Unknown",
            };
            rows.push(info_row("phase", "App", phase, os));
        }
        if system::supports(Capability::Thermal) {
            let thermal = match self.state.thermal {
                ThermalState::Nominal => "Normal",
                ThermalState::Fair => "Warm",
                ThermalState::Serious => "Hot",
                ThermalState::Critical => "Critical",
                _ => "Unknown",
            };
            rows.push(info_row("thermal", "Temperature", thermal, os));
        }
        (!rows.is_empty()).then(|| form_section().title("System").rows(rows))
    }

    /// One quiet line naming what this platform does not offer, or nothing.
    fn missing(&self) -> Option<FormSection> {
        let names: Vec<&str> = Capability::all()
            .iter()
            .filter(|capability| !system::supports(**capability))
            .filter_map(|capability| capability_name(*capability))
            .collect();
        let list = match names.as_slice() {
            [] => return None,
            [one] => (*one).to_owned(),
            [rest @ .., last] => format!("{} or {last}", rest.join(", ")),
        };
        Some(form_section().description(format!("{} doesn’t offer {list}.", os_name(self.host.os))))
    }
}

impl Render for Services {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let inset = cx
            .try_global::<SidebarMetrics>()
            .copied()
            .unwrap_or_default();
        let form = native_form("services")
            .sections(self.notifications(cx))
            .sections(self.share(cx))
            .sections(self.files(cx))
            .sections(self.general(cx))
            .sections(self.secure_storage(cx))
            .sections(self.clipboard(cx))
            .sections(self.tray_and_progress(cx))
            .sections(self.system_state())
            .section(self.about())
            .sections(self.missing());
        native_root(
            div()
                .size_full()
                .pl(inset.left)
                .pt(inset.top)
                .pr(inset.right)
                .pb(inset.bottom)
                .on_drop(cx.listener(|this, paths: &ExternalPaths, window, cx| {
                    this.dropped(paths, window, cx)
                }))
                .child(native_scroll("page", &self.scroll).child(form)),
        )
        .title(self.app.name.clone())
    }
}

// Rows and words.

/// A read-only value: trailing on most platforms, under the title on Android, as each
/// platform's Settings shows one.
fn info_row(
    id: &'static str,
    title: &'static str,
    value: impl Into<SharedString>,
    os: Os,
) -> FormRow {
    let value = value.into();
    let row = form_row(id, title);
    if os == Os::Android {
        row.subtitle(value)
    } else {
        row.control(value_label(id, &value))
    }
}

fn value_label(id: &'static str, text: &str) -> pelage::NativeLabel {
    native_label(id, text)
        .color(pelage::tokens::SystemColor::SecondaryLabel)
        .align(LabelAlign::Right)
}

fn os_name(os: Os) -> &'static str {
    match os {
        Os::MacOs => "macOS",
        Os::Ios => "iOS",
        Os::Windows => "Windows",
        Os::Linux => "Linux",
        Os::Android => "Android",
        _ => "This system",
    }
}

fn device_name(os: Os, device: DeviceKind) -> &'static str {
    match (os, device) {
        (Os::MacOs, _) => "Mac",
        (Os::Ios, DeviceKind::Tablet) => "iPad",
        (Os::Ios, _) => "iPhone",
        (_, DeviceKind::Phone) => "Phone",
        (_, DeviceKind::Tablet) => "Tablet",
        _ => "Computer",
    }
}

fn settings_app(os: Os) -> &'static str {
    match os {
        Os::MacOs => "System Settings",
        _ => "Settings",
    }
}

fn login_settings(os: Os) -> &'static str {
    match os {
        Os::MacOs => "System Settings > General > Login Items",
        Os::Windows => "Settings > Apps > Startup",
        _ => "Settings",
    }
}

fn reveal_label(os: Os) -> &'static str {
    match os {
        Os::MacOs => "Show App Folder in Finder",
        Os::Windows => "Show App Folder in File Explorer",
        Os::Linux if desktop_is("GNOME") => "Show App Folder in Files",
        Os::Linux if desktop_is("KDE") => "Show App Folder in Dolphin",
        _ => "Show App Folder",
    }
}

fn desktop_is(name: &str) -> bool {
    std::env::var("XDG_CURRENT_DESKTOP")
        .is_ok_and(|desktops| desktops.split(':').any(|desktop| desktop == name))
}

fn awake_label(os: Os) -> &'static str {
    match os {
        Os::Ios | Os::Android => "Keep Screen On",
        _ => "Keep Display Awake",
    }
}

fn store_name(os: Os) -> &'static str {
    match os {
        Os::MacOs | Os::Ios => "the Keychain",
        Os::Windows => "Credential Manager",
        Os::Android => "Android Keystore",
        _ => "your keyring",
    }
}

fn store_description(os: Os) -> &'static str {
    match os {
        Os::MacOs | Os::Ios => "Kept in the Keychain on this device.",
        Os::Windows => "Kept in Credential Manager on this device.",
        Os::Android => "Encrypted with a key in Android Keystore on this device.",
        _ => "Kept in your keyring on this device.",
    }
}

/// What an activation was, for its toast: what the user did, never what they typed.
fn activation_text(activation: &Activation) -> String {
    match activation {
        Activation::Notification(response) => match (&response.action, &response.reply) {
            (Some(_), Some(reply)) => format!("Replied with {} characters", reply.chars().count()),
            (Some(action), None) => format!("Notification action: {action}"),
            (None, _) => "Opened from a notification".to_owned(),
        },
        Activation::OpenUrls(urls) => match urls.as_slice() {
            [url] => format!("Asked to open a {} link", url.scheme()),
            urls => format!("Asked to open {} links", urls.len()),
        },
        Activation::OpenFiles(paths) => match paths.as_slice() {
            [path] => format!(
                "Asked to open {}",
                path.file_name()
                    .map_or_else(String::new, |name| name.to_string_lossy().into_owned())
            ),
            paths => format!("Asked to open {} files", paths.len()),
        },
        Activation::Reopen => "Launched again".to_owned(),
        _ => "Activated".to_owned(),
    }
}

fn capability_name(capability: Capability) -> Option<&'static str> {
    Some(match capability {
        Capability::Notifications => "notifications",
        Capability::Badge => "app badges",
        Capability::Share => "a share sheet",
        Capability::RevealInFileManager => "showing files in a file manager",
        Capability::LaunchAtLogin => "opening at login",
        Capability::KeepAwake => "keeping the screen on",
        Capability::RequestAttention => "attention requests",
        Capability::SecureStorage => "secure storage",
        Capability::Tray => "a tray item",
        Capability::TaskbarProgress => "taskbar progress",
        Capability::BackgroundRefresh => "background refresh",
        _ => return None,
    })
}

/// "Couldn’t share the link without a D-Bus session bus." when the platform names what is
/// missing, else its own words after a colon. Short enough for a toast: a note in brackets is
/// left out.
fn unavailable(verb: &str, what: &str) -> String {
    if names_a_thing(what) {
        let what = what.split(" (").next().unwrap_or(what);
        format!("Couldn’t {verb} without {what}.")
    } else {
        format!("Couldn’t {verb}: {what}.")
    }
}

/// "Needs a D-Bus session bus.", for a state rather than a failed action.
fn needs(what: &str) -> String {
    if names_a_thing(what) {
        format!("Needs {what}.")
    } else {
        let mut chars = what.chars();
        chars.next().map_or_else(String::new, |first| {
            format!("{}{}.", first.to_uppercase(), chars.as_str())
        })
    }
}

/// Whether the platform's text names what is missing ("an unlocked keyring") rather than
/// saying something about it ("the keychain is locked").
fn names_a_thing(what: &str) -> bool {
    ["a ", "an ", "the "]
        .iter()
        .any(|article| what.starts_with(article))
        && !what.contains(" is ")
        && !what.contains(';')
}

fn tray_label(os: Os) -> &'static str {
    match os {
        Os::MacOs => "Show in Menu Bar",
        Os::Windows => "Show in Notification Area",
        _ => "Show in Tray",
    }
}

fn tray_section(os: Os) -> &'static str {
    match os {
        Os::MacOs => "Menu Bar and Dock",
        _ => "Tray and Taskbar",
    }
}

fn progress_label(os: Os) -> &'static str {
    match os {
        Os::MacOs => "Dock Progress",
        Os::Linux => "Launcher Progress",
        _ => "Taskbar Progress",
    }
}

fn yes_no(value: Option<bool>) -> &'static str {
    match value {
        Some(true) => "Yes",
        Some(false) => "No",
        None => "Unknown",
    }
}

fn count(n: usize, unit: &str) -> String {
    if n == 1 {
        format!("1 {unit}")
    } else {
        format!("{n} {unit}s")
    }
}

/// The kind and size of what was pasted, never its contents.
fn describe(content: Option<&ClipboardContent>) -> String {
    match content {
        None => "Nothing to paste".to_owned(),
        Some(ClipboardContent::Text(text)) => {
            format!("Text, {}", count(text.chars().count(), "character"))
        }
        Some(ClipboardContent::Url(_)) => "A link".to_owned(),
        Some(ClipboardContent::Files(files)) => count(files.len(), "file"),
        Some(ClipboardContent::Png(bytes)) => {
            format!("An image, {} KB", bytes.len().div_ceil(1024))
        }
        Some(_) => "Something else".to_owned(),
    }
}

/// A filled circle on transparency, black so macOS can tint it as a template image.
fn tray_icon() -> Vec<u8> {
    let side = TRAY_ICON_SIDE;
    let centre = (side as f32 - 1.) / 2.;
    let radius = side as f32 * 0.4;
    let image = image::RgbaImage::from_fn(side, side, |x, y| {
        let distance = ((x as f32 - centre).powi(2) + (y as f32 - centre).powi(2)).sqrt();
        let alpha = (radius + 0.5 - distance).clamp(0., 1.);
        image::Rgba([0, 0, 0, (alpha * 255.).round() as u8])
    });
    // An encoding failure leaves the bytes empty, which `show_tray` refuses as invalid input.
    let mut png = std::io::Cursor::new(Vec::new());
    let _ = image.write_to(&mut png, image::ImageFormat::Png);
    png.into_inner()
}

fn saved_length(secret: &Secret) -> String {
    let (count, unit) = match secret.expose_str() {
        Some(text) => (text.chars().count(), "character"),
        None => (secret.len(), "byte"),
    };
    if count == 1 {
        format!("1 {unit}")
    } else {
        format!("{count} {unit}s")
    }
}

// Launch.

fn main() {
    init_log();
    configure();
    // A second launch hands its links and files to the first and exits before opening a window.
    match system::single_instance() {
        Ok(Instance::Forwarded) => return,
        Ok(_) => {}
        Err(error) => log::info!("app_services: single instance: {error}"),
    }
    // Before GPUI runs: iOS takes the handler only while the app launches.
    register_refresh();
    let app = gpui_platform::application();
    app.on_open_urls(system::open_urls);
    app.run(launch);
}

pelage::android_main!(launch);

/// The example's own lines at info, everything else at `RUST_LOG`'s level (warn by default),
/// to stderr.
struct Stderr(log::LevelFilter);

impl log::Log for Stderr {
    fn enabled(&self, metadata: &log::Metadata) -> bool {
        metadata.level() <= self.0
            || (metadata.target() == "app_services" && metadata.level() <= log::Level::Info)
    }

    fn log(&self, record: &log::Record) {
        if self.enabled(record.metadata()) {
            eprintln!("{} {}: {}", record.level(), record.target(), record.args());
        }
    }

    fn flush(&self) {}
}

fn init_log() {
    let level = std::env::var("RUST_LOG")
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(log::LevelFilter::Warn);
    if log::set_boxed_logger(Box::new(Stderr(level))).is_ok() {
        log::set_max_level(level.max(log::LevelFilter::Info));
    }
}

/// A real app's NativeApp.toml sets its id and name, and `app_info!()` alone is enough. An
/// example shares its package's, so it names itself here. Called from `main` and again at launch,
/// where Android starts; the same info twice is fine.
fn configure() {
    let mut info = pelage::app_info!();
    info.id = "dev.sluke.pelage.app-services".into();
    info.name = "App Services".into();
    if let Err(error) = system::configure(info) {
        log::warn!("app_services: configure: {error}");
    }
}

/// Each run only logs and finishes; a real app would sync here, off the main thread.
fn register_refresh() {
    if !system::supports(Capability::BackgroundRefresh) {
        return;
    }
    let registered = system::register_background_refresh(|run| {
        log::info!("app_services: background refresh");
        run.finish(true);
    });
    if let Err(error) = registered {
        log::info!("app_services: background refresh: {error}");
    }
}

fn launch(cx: &mut App) {
    configure();
    if cfg!(target_os = "android") {
        register_refresh();
    }
    if system::supports(Capability::BackgroundRefresh) {
        let schedule = system::RefreshSchedule::every(system::REFRESH_INTERVAL_MIN);
        if let Err(error) = system::schedule_background_refresh(schedule) {
            log::info!("app_services: background refresh: {error}");
        }
    }
    let registered = system::register_url_schemes(&[SCHEME], cx);
    cx.background_executor()
        .spawn(async move {
            if let Err(error) = registered.await {
                log::info!("app_services: {SCHEME} links: {error}");
            }
        })
        .detach();
    system::on_activation(cx, |activation, cx| {
        let Some(window) = cx.active_window().or_else(|| cx.windows().first().copied()) else {
            return;
        };
        let text = activation_text(&activation);
        log::info!("app_services: activation: {text}");
        window
            .update(cx, |_, window, cx| show_toast(Toast::new(text), window, cx))
            .ok();
    })
    .detach();
    tokens::init(cx);
    install_menus(cx);

    let info = system::app_info();
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(680.), px(780.)),
            cx,
        ))),
        app_id: Some(info.id.clone()),
        ..window_options()
    };
    let opened = cx.open_window(options, |window, cx| {
        window.set_window_title(&info.name);
        cx.new(|cx| Services::new(window, cx))
    });
    if opened.is_err() {
        log::error!("app_services: the window did not open");
        cx.quit();
        return;
    }
    cx.activate(true);
}
