//! `pelage::system` on Android, through the Kotlin library's `AppServices`
//! (`dev.sluke.pelage.services`), which `PelageActivity` attaches in `onCreate`.
//!
//! Rust calls its static `@Keep` methods by name. The class is loaded once through the main
//! thread's context class loader, so the lookup works from GPUI's background threads too, which
//! the JVM attaches for good on their first call. Kotlin holds the activity and the application
//! context; Rust holds no pointer to either. Work that can block (Keystore, files, binder calls
//! to the notification service) runs on the background executor; what shows UI (the permission
//! prompt, the share sheet) and the screen flag run on the UI thread.
//!
//! The permission prompt answers later, through `AppServices.nativeAnswer`, which Rust registers
//! when it loads the class. Kotlin answers every request it took: with the user's choice, or
//! with "no activity" when the activity that asked is destroyed for good, so no task waits
//! forever.

use std::collections::BTreeMap;
use std::ffi::c_void;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::SystemTime;

use futures_channel::oneshot;
use gpui::{App, AppLifecyclePhase, Task, Window};
use jni::{
    Env, EnvUnowned, JavaVM, NativeMethod,
    errors::Result as JniResult,
    jni_sig, jni_str,
    objects::{JByteArray, JClass, JClassLoader, JObject, JString, JValue},
    refs::{Global, LoaderContext},
    sys::{jboolean, jint, jlong},
};
use zeroize::Zeroizing;

use crate::core::system::{
    AppDirs, AppInfo, AppPhase, Attention, BackgroundRun, Capability, LoginItemStatus,
    NotificationId, NotificationPermission, PreparedNotification, RefreshSchedule, RevealRequest,
    Secret, ShareOutcome, ShareRequest, StateUpdate, SystemError, SystemInfo, android_dirs,
    deliver_activation, refresh_identifier, start_run,
};
use crate::core::system::{ClipboardContent, ClipboardWrite, TaskbarProgress, Tray};
use crate::platform::android::app_services_plan::{
    self as plan, ContextDirs, code, deleted, done, error, loaded, permission,
};
use crate::system::{
    AwakeToken, Instance, PhaseUpdates, PlatformTray, StateUpdates, StateWatch, TrayEvents,
};

pub(crate) fn supports(capability: Capability) -> bool {
    match capability {
        Capability::Notifications
        | Capability::Share
        | Capability::KeepAwake
        | Capability::SecureStorage
        | Capability::Clipboard
        | Capability::NotificationActions
        | Capability::NotificationReplies
        | Capability::NotificationSettings
        | Capability::Network
        | Capability::Lifecycle
        | Capability::BackgroundRefresh => true,
        // Launchers draw badges from the app's notifications; there is no count to set.
        Capability::Badge
        | Capability::RevealInFileManager
        | Capability::LaunchAtLogin
        | Capability::RequestAttention
        | Capability::ClipboardImages
        | Capability::ClipboardFiles
        | Capability::ClipboardChanges
        | Capability::Tray
        | Capability::TaskbarProgress
        | Capability::Power
        | Capability::Thermal => false,
    }
}

pub(crate) fn os_app_info() -> Option<AppInfo> {
    static INFO: OnceLock<AppInfo> = OnceLock::new();
    if let Some(info) = INFO.get() {
        return Some(info.clone());
    }
    let text = call_string("appInfo", |env, class| {
        env.call_static_method(
            class,
            jni_str!("appInfo"),
            jni_sig!("()Ljava/lang/String;"),
            &[],
        )
    })
    .ok()
    .flatten()?;
    let info = plan::app_info(&text)?;
    Some(INFO.get_or_init(|| info).clone())
}

pub(crate) fn system_info() -> SystemInfo {
    let text = call_string("systemInfo", |env, class| {
        env.call_static_method(
            class,
            jni_str!("systemInfo"),
            jni_sig!("()Ljava/lang/String;"),
            &[],
        )
    })
    .ok()
    .flatten();
    plan::system_info(text.as_deref())
}

pub(crate) fn app_dirs(_: &str) -> Result<AppDirs, SystemError> {
    let dirs = context_dirs()?;
    android_dirs(&dirs.files, &dirs.cache, &dirs.no_backup)
}

/// The context's folders, asked once: they do not change while the app runs.
fn context_dirs() -> Result<&'static ContextDirs, SystemError> {
    static DIRS: OnceLock<ContextDirs> = OnceLock::new();
    if let Some(dirs) = DIRS.get() {
        return Ok(dirs);
    }
    let text = call_string("directories", |env, class| {
        env.call_static_method(
            class,
            jni_str!("directories"),
            jni_sig!("()Ljava/lang/String;"),
            &[],
        )
    })?
    .ok_or_else(|| error(code::NOT_ATTACHED))?;
    let dirs = plan::context_dirs(&text)
        .ok_or_else(|| SystemError::Failed("Android named a folder that is not absolute".into()))?;
    Ok(DIRS.get_or_init(|| dirs))
}

pub(crate) fn notification_permission(
    cx: &App,
) -> Task<Result<NotificationPermission, SystemError>> {
    cx.background_executor().spawn(async move {
        call_int("notificationPermission", |env, class| {
            env.call_static_method(
                class,
                jni_str!("notificationPermission"),
                jni_sig!("()I"),
                &[],
            )
        })
        .and_then(permission)
    })
}

/// Android 13 and later show the system's prompt through the activity's result registry; on
/// Android 12 there is no prompt and the answer is the current state.
pub(crate) fn request_notification_permission(
    _: &Window,
    cx: &App,
) -> Task<Result<NotificationPermission, SystemError>> {
    static NEXT: AtomicI64 = AtomicI64::new(1);
    let request = NEXT.fetch_add(1, Ordering::Relaxed);
    let (sender, receiver) = oneshot::channel();
    waiting().insert(request, sender);
    let status = call_int("requestNotificationPermission", |env, class| {
        env.call_static_method(
            class,
            jni_str!("requestNotificationPermission"),
            jni_sig!("(J)I"),
            &[JValue::Long(request)],
        )
    });
    if status == Ok(code::PENDING) {
        return cx.foreground_executor().spawn(async move {
            receiver
                .await
                .map_err(|_| error(code::NO_ACTIVITY))
                .and_then(permission)
        });
    }
    waiting().remove(&request);
    Task::ready(status.and_then(permission))
}

/// Posts with the id as the notification's tag, so a repost replaces it and a withdraw finds
/// it. The subtitle is the notification's sub text, shown in its header.
pub(crate) fn notify(
    notification: PreparedNotification,
    cx: &App,
) -> Task<Result<(), SystemError>> {
    let tag = notification.id().as_str().to_owned();
    let title = notification.title().to_owned();
    let body = notification.body().to_owned();
    let subtitle = notification.subtitle().map(str::to_owned);
    let thread = notification.thread().map(str::to_owned);
    let sound = notification.sound();
    let actions = plan::action_list(notification.actions());
    cx.background_executor().spawn(async move {
        call_int("notify", |env, class| {
            let tag = env.new_string(&tag)?;
            let title = env.new_string(&title)?;
            let body = env.new_string(&body)?;
            let subtitle = optional_string(env, subtitle.as_deref())?;
            let thread = optional_string(env, thread.as_deref())?;
            let actions = optional_string(env, actions.as_deref())?;
            env.call_static_method(
                class,
                jni_str!("notify"),
                jni_sig!(
                    "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;ZLjava/lang/String;)I"
                ),
                &[
                    JValue::Object(&tag),
                    JValue::Object(&title),
                    JValue::Object(&body),
                    JValue::Object(&subtitle),
                    JValue::Object(&thread),
                    JValue::Bool(sound),
                    JValue::Object(&actions),
                ],
            )
        })
        .and_then(done)
    })
}

pub(crate) fn withdraw_notification(id: NotificationId, cx: &App) -> Task<Result<(), SystemError>> {
    cx.background_executor().spawn(async move {
        call_int("withdraw", |env, class| {
            let tag = env.new_string(id.as_str())?;
            env.call_static_method(
                class,
                jni_str!("withdraw"),
                jni_sig!("(Ljava/lang/String;)I"),
                &[JValue::Object(&tag)],
            )
        })
        .and_then(done)
    })
}

pub(crate) fn withdraw_all_notifications(cx: &App) -> Task<Result<(), SystemError>> {
    cx.background_executor().spawn(async move {
        call_int("withdrawAll", |env, class| {
            env.call_static_method(class, jni_str!("withdrawAll"), jni_sig!("()I"), &[])
        })
        .and_then(done)
    })
}

/// The app's page in the system's notification settings, opened from the current activity.
pub(crate) fn open_notification_settings(_: &Window, _: &App) -> Task<Result<(), SystemError>> {
    let status = call_int("openNotificationSettings", |env, class| {
        env.call_static_method(
            class,
            jni_str!("openNotificationSettings"),
            jni_sig!("()I"),
            &[],
        )
    });
    Task::ready(status.and_then(done))
}

/// Takes what opened the app before now, then has Kotlin hand each later one to
/// `nativeActivation`. Called on the UI thread, where Kotlin's queue is read.
pub(crate) fn listen_for_activations(_: &App) {
    let waiting = call("listenActivations", |env, class| {
        let value = env
            .call_static_method(
                class,
                jni_str!("listenActivations"),
                jni_sig!("()[Ljava/lang/String;"),
                &[],
            )?
            .l()?;
        if value.is_null() {
            return Ok(Vec::new());
        }
        let array = env.cast_local::<jni::objects::JObjectArray<JString>>(value)?;
        let length = array.len(env)?;
        let mut flat = Vec::with_capacity(length);
        for index in 0..length {
            let item = array.get_element(env, index)?;
            flat.push(if item.is_null() {
                None
            } else {
                Some(item.try_to_string(env)?)
            });
        }
        Ok(flat)
    });
    match waiting {
        Ok(flat) => {
            for activation in plan::activations(&flat) {
                deliver_activation(activation, false);
            }
        }
        Err(failure) => log::debug!("no activations from Android: {failure}"),
    }
}

/// One activity per task, which the system starts or brings forward: there is no second
/// instance to forward from.
pub(crate) fn single_instance(_: &str) -> Result<Instance, SystemError> {
    Ok(Instance::Primary)
}

pub(crate) fn set_badge(_: Option<u32>, _: &Window, _: &App) -> Task<Result<(), SystemError>> {
    Task::ready(Err(SystemError::Unsupported))
}

/// The system's share sheet. Files are copied into the cache folder the library's
/// `FileProvider` serves and shared as `content://` URIs with a read grant; shares older than
/// [`plan::SHARE_KEEP`] are removed. Android does not report a dismissed sheet, so the answer
/// is [`ShareOutcome::Shared`] once the sheet is up.
pub(crate) fn share(
    request: ShareRequest,
    _: &Window,
    cx: &App,
) -> Task<Result<ShareOutcome, SystemError>> {
    let staging = cx.background_executor().spawn(async move {
        let parts = plan::share_parts(request.resolve()?);
        let files = if parts.files.is_empty() {
            Vec::new()
        } else {
            let root = context_dirs()?.cache.join(plan::SHARE_FOLDER);
            plan::stage_files(&root, &plan::share_nonce(), &parts.files, SystemTime::now())?
        };
        Ok::<_, SystemError>((parts.text, plan::file_list(&files)))
    });
    cx.foreground_executor().spawn(async move {
        let (text, files) = staging.await?;
        call_int("share", |env, class| {
            let text = optional_string(env, text.as_deref())?;
            let files = optional_string(env, files.as_deref())?;
            env.call_static_method(
                class,
                jni_str!("share"),
                jni_sig!("(Ljava/lang/String;Ljava/lang/String;)I"),
                &[JValue::Object(&text), JValue::Object(&files)],
            )
        })
        .and_then(done)?;
        Ok(ShareOutcome::Shared)
    })
}

pub(crate) fn reveal_in_file_manager(
    _: RevealRequest,
    _: &Window,
    _: &App,
) -> Task<Result<(), SystemError>> {
    Task::ready(Err(SystemError::Unsupported))
}

pub(crate) fn launch_at_login(_: &App) -> Task<Result<LoginItemStatus, SystemError>> {
    Task::ready(Err(SystemError::Unsupported))
}

pub(crate) fn set_launch_at_login(
    _: bool,
    _: &Window,
    _: &App,
) -> Task<Result<LoginItemStatus, SystemError>> {
    Task::ready(Err(SystemError::Unsupported))
}

/// `FLAG_KEEP_SCREEN_ON` on the activity's window while any guard lives. Kotlin counts the
/// guards and sets the flag again on each activity that resumes, so it outlives recreation.
pub(crate) fn keep_awake(_: &str, _: &Window, _: &App) -> Result<AwakeToken, SystemError> {
    let status = call_int("acquireAwake", |env, class| {
        env.call_static_method(class, jni_str!("acquireAwake"), jni_sig!("()I"), &[])
    })?;
    done(status)?;
    Ok(Box::new(ScreenOn))
}

/// One count of `AppServices`' keep-awake guards, given back on drop.
struct ScreenOn;

impl Drop for ScreenOn {
    fn drop(&mut self) {
        let _ = call_int("releaseAwake", |env, class| {
            env.call_static_method(class, jni_str!("releaseAwake"), jni_sig!("()I"), &[])
        });
    }
}

/// Android has no attention request for a running app; a no-op, as documented.
pub(crate) fn request_attention(_: Attention, _: &Window, _: &App) {}

/// An AES-256-GCM key in Android Keystore encrypts each secret into the app's no-backup
/// folder; see `SecureStore.kt`.
pub(crate) fn secure_save(
    service: String,
    account: String,
    secret: Secret,
    cx: &App,
) -> Task<Result<(), SystemError>> {
    cx.background_executor()
        .spawn(async move { secure_save_blocking(&service, &account, &secret) })
}

pub(crate) fn secure_load(
    service: String,
    account: String,
    cx: &App,
) -> Task<Result<Option<Secret>, SystemError>> {
    cx.background_executor()
        .spawn(async move { secure_load_blocking(&service, &account) })
}

pub(crate) fn secure_delete(
    service: String,
    account: String,
    cx: &App,
) -> Task<Result<bool, SystemError>> {
    cx.background_executor()
        .spawn(async move { secure_delete_blocking(&service, &account) })
}

/// Attaches the calling thread to the Java VM for the call, so any thread may block on it; the
/// Kotlin side refuses the main thread.
pub(crate) fn secure_save_blocking(
    service: &str,
    account: &str,
    secret: &Secret,
) -> Result<(), SystemError> {
    call_int("secureSave", |env, class| {
        let service = env.new_string(service)?;
        let account = env.new_string(account)?;
        let bytes = env.byte_array_from_slice(secret.expose())?;
        let status = env.call_static_method(
            class,
            jni_str!("secureSave"),
            jni_sig!("(Ljava/lang/String;Ljava/lang/String;[B)I"),
            &[
                JValue::Object(&service),
                JValue::Object(&account),
                JValue::Object(&bytes),
            ],
        );
        wipe(env, &bytes);
        status
    })
    .and_then(done)
}

/// An item whose key was lost or whose file no longer decrypts (a Keystore reset, a damaged or
/// swapped file) is deleted and reads as missing.
pub(crate) fn secure_load_blocking(
    service: &str,
    account: &str,
) -> Result<Option<Secret>, SystemError> {
    let answer = call("secureLoad", |env, class| {
        let service = env.new_string(service)?;
        let account = env.new_string(account)?;
        let value = env
            .call_static_method(
                class,
                jni_str!("secureLoad"),
                jni_sig!("(Ljava/lang/String;Ljava/lang/String;)[B"),
                &[JValue::Object(&service), JValue::Object(&account)],
            )?
            .l()?;
        if value.is_null() {
            return Ok(None);
        }
        let array = env.cast_local::<JByteArray>(value)?;
        let bytes = Zeroizing::new(env.convert_byte_array(&array)?);
        wipe(env, &array);
        Ok(Some(bytes))
    })?
    .ok_or_else(|| error(code::FAILED))?;
    Ok(loaded(&answer)?.map(|secret| Secret::from(secret.to_vec())))
}

pub(crate) fn secure_delete_blocking(service: &str, account: &str) -> Result<bool, SystemError> {
    call_int("secureDelete", |env, class| {
        let service = env.new_string(service)?;
        let account = env.new_string(account)?;
        env.call_static_method(
            class,
            jni_str!("secureDelete"),
            jni_sig!("(Ljava/lang/String;Ljava/lang/String;)I"),
            &[JValue::Object(&service), JValue::Object(&account)],
        )
    })
    .and_then(deleted)
}

/// Zeroes a Java byte array that held a secret. Best effort: the array is unreachable after
/// this call either way.
fn wipe(env: &Env<'_>, array: &JByteArray<'_>) {
    let Ok(length) = array.len(env) else {
        return;
    };
    let _ = array.set_region(env, 0, &vec![0; length]);
}

/// The binary name of the Kotlin object Rust calls.
const SERVICES: &jni::strings::JNIStr = jni_str!("dev.sluke.pelage.services.AppServices");

/// Text and links through `AppServices.writeClipboard`, which marks a sensitive copy with
/// `EXTRA_IS_SENSITIVE`; GPUI's own write never does. Images and files are not offered.
pub(crate) fn write_clipboard(write: ClipboardWrite, _: &App) -> Result<(), SystemError> {
    let sensitive = write.options().is_sensitive();
    let text = match write.into_content() {
        ClipboardContent::Text(text) | ClipboardContent::Url(text) => text,
        _ => return Err(SystemError::Unsupported),
    };
    let status = call_int("writeClipboard", |env, class| {
        let text = env.new_string(&text)?;
        env.call_static_method(
            class,
            jni_str!("writeClipboard"),
            jni_sig!("(Ljava/lang/String;Z)I"),
            &[JValue::Object(&text), JValue::Bool(sensitive)],
        )
    })?;
    done(status)
}

pub(crate) fn clipboard_change_count() -> Result<u64, SystemError> {
    Err(SystemError::Unsupported)
}

pub(crate) fn show_tray(
    _: Tray,
    _: TrayEvents,
    _: &App,
) -> Task<Result<Box<dyn PlatformTray>, SystemError>> {
    Task::ready(Err(SystemError::Unsupported))
}

pub(crate) fn set_taskbar_progress(
    _: TaskbarProgress,
    _: &Window,
    _: &App,
) -> Task<Result<(), SystemError>> {
    Task::ready(Err(SystemError::Unsupported))
}

/// The network only: `ConnectivityManager`'s default network callback and Data Saver, which
/// Kotlin reports through `nativeNetwork` on the UI thread. Android reports no power or thermal
/// state that `PowerState` or `ThermalState` could hold without polling.
pub(crate) fn watch_system_state(
    updates: StateUpdates,
    _: &App,
) -> Result<StateWatch, SystemError> {
    *network_updates() = Some(updates);
    let status = call_int("watchNetwork", |env, class| {
        env.call_static_method(class, jni_str!("watchNetwork"), jni_sig!("()I"), &[])
    })
    .and_then(done);
    if let Err(error) = status {
        network_updates().take();
        return Err(error);
    }
    Ok(Box::new(NetworkWatch))
}

fn network_updates() -> MutexGuard<'static, Option<StateUpdates>> {
    static UPDATES: Mutex<Option<StateUpdates>> = Mutex::new(None);
    UPDATES.lock().unwrap_or_else(PoisonError::into_inner)
}

struct NetworkWatch;

impl Drop for NetworkWatch {
    fn drop(&mut self) {
        network_updates().take();
        let _ = call_int("unwatchNetwork", |env, class| {
            env.call_static_method(class, jni_str!("unwatchNetwork"), jni_sig!("()I"), &[])
        });
    }
}

/// The current activity's `onResume`, `onPause` and `onStop`, through `gpui_android`.
pub(crate) fn watch_app_phase(
    updates: PhaseUpdates,
    _: &mut App,
) -> Result<StateWatch, SystemError> {
    let _ = updates.unbounded_send(app_phase(gpui_android::lifecycle_phase()));
    gpui_android::observe_lifecycle(Some(Box::new(move |reported| {
        let _ = updates.unbounded_send(app_phase(Some(reported)));
    })));
    Ok(Box::new(PhaseWatch))
}

fn app_phase(phase: Option<AppLifecyclePhase>) -> AppPhase {
    match phase {
        Some(AppLifecyclePhase::Active) => AppPhase::Active,
        // Started is visible, not yet resumed.
        Some(AppLifecyclePhase::Inactive | AppLifecyclePhase::Foreground) => AppPhase::Inactive,
        // No activity yet: the process runs for something else, such as background work.
        Some(AppLifecyclePhase::Background) | None => AppPhase::Background,
    }
}

struct PhaseWatch;

impl Drop for PhaseWatch {
    fn drop(&mut self) {
        gpui_android::observe_lifecycle(None);
    }
}

/// `url` is checked; Kotlin opens web links in a Custom Tab and the rest with `ACTION_VIEW`.
pub(crate) fn open_url(url: String, _: &App) -> Task<Result<(), SystemError>> {
    let scheme = url.split(':').next().unwrap_or_default();
    if gpui_android::open_url_allowing(&url, &[scheme]) {
        Task::ready(Ok(()))
    } else {
        Task::ready(Err(SystemError::Failed("no app opened the link".into())))
    }
}

/// The manifest's intent filters, which `pelage-app` writes, claim the schemes at install;
/// Android has no run-time registration.
pub(crate) fn register_url_schemes(_: Vec<String>, _: &App) -> Task<Result<(), SystemError>> {
    Task::ready(Ok(()))
}

pub(crate) fn register_background_refresh(_: &str) -> Result<(), SystemError> {
    call_int("refreshReady", |env, class| {
        env.call_static_method(class, jni_str!("refreshReady"), jni_sig!("()I"), &[])
    })
    .and_then(done)
}

/// WorkManager's unique periodic work, `<app id>.refresh`, replaced in place when the interval
/// changes. A binder call, but a quick one, so it runs where it is called.
pub(crate) fn schedule_background_refresh(
    app_id: &str,
    schedule: RefreshSchedule,
) -> Result<(), SystemError> {
    let name = refresh_identifier(app_id);
    let minutes = jlong::try_from(schedule.interval().as_secs() / 60).unwrap_or(jlong::MAX);
    call_int("scheduleRefresh", |env, class| {
        let name = env.new_string(&name)?;
        env.call_static_method(
            class,
            jni_str!("scheduleRefresh"),
            jni_sig!("(Ljava/lang/String;JZ)I"),
            &[
                JValue::Object(&name),
                JValue::Long(minutes),
                JValue::Bool(schedule.network_required()),
            ],
        )
    })
    .and_then(done)
}

pub(crate) fn cancel_background_refresh(app_id: &str) -> Result<(), SystemError> {
    let name = refresh_identifier(app_id);
    call_int("cancelRefresh", |env, class| {
        let name = env.new_string(&name)?;
        env.call_static_method(
            class,
            jni_str!("cancelRefresh"),
            jni_sig!("(Ljava/lang/String;)I"),
            &[JValue::Object(&name)],
        )
    })
    .and_then(done)
}

/// The expired flags of the runs WorkManager has going, by Kotlin's run number.
fn runs() -> MutexGuard<'static, BTreeMap<i64, Arc<AtomicBool>>> {
    static RUNS: Mutex<BTreeMap<i64, Arc<AtomicBool>>> = Mutex::new(BTreeMap::new());
    RUNS.lock().unwrap_or_else(PoisonError::into_inner)
}

static SERVICES_CLASS: OnceLock<Global<JClass<'static>>> = OnceLock::new();

/// `AppServices`, loaded through the main thread's context class loader (the app's), and its
/// native method registered. `FindClass` alone would search the system loader on threads the
/// JVM did not start.
fn services_class(env: &mut Env<'_>) -> JniResult<&'static Global<JClass<'static>>> {
    if let Some(class) = SERVICES_CLASS.get() {
        return Ok(class);
    }
    let looper = env
        .call_static_method(
            jni_str!("android/os/Looper"),
            jni_str!("getMainLooper"),
            jni_sig!("()Landroid/os/Looper;"),
            &[],
        )?
        .l()?;
    let thread = env
        .call_method(
            &looper,
            jni_str!("getThread"),
            jni_sig!("()Ljava/lang/Thread;"),
            &[],
        )?
        .l()?;
    let loader = env
        .call_method(
            &thread,
            jni_str!("getContextClassLoader"),
            jni_sig!("()Ljava/lang/ClassLoader;"),
            &[],
        )?
        .l()?;
    let class = if loader.is_null() {
        LoaderContext::None.load_class(env, SERVICES, true)?
    } else {
        let loader = env.cast_local::<JClassLoader>(loader)?;
        LoaderContext::Loader(&loader).load_class(env, SERVICES, true)?
    };
    // SAFETY: `native_answer` takes exactly the JNI parameters of a static `(JI)V` method:
    // the environment, the class, a long and an int; `native_activation` those of a static
    // `(ILjava/lang/String;Ljava/lang/String;Ljava/lang/String;)V` method: the environment,
    // the class, an int and three string references; `native_network` those of `(IZZ)V`: an
    // int and two booleans; the two background methods those of `(J)V`: a long.
    let methods = unsafe {
        [
            NativeMethod::from_raw_parts(
                jni_str!("nativeAnswer"),
                jni_str!("(JI)V"),
                native_answer
                    as extern "system" fn(EnvUnowned<'static>, JClass<'static>, jlong, jint)
                    as *mut c_void,
            ),
            NativeMethod::from_raw_parts(
                jni_str!("nativeActivation"),
                jni_str!("(ILjava/lang/String;Ljava/lang/String;Ljava/lang/String;)V"),
                native_activation
                    as extern "system" fn(
                        EnvUnowned<'static>,
                        JClass<'static>,
                        jint,
                        JString<'static>,
                        JString<'static>,
                        JString<'static>,
                    ) as *mut c_void,
            ),
            NativeMethod::from_raw_parts(
                jni_str!("nativeNetwork"),
                jni_str!("(IZZ)V"),
                native_network
                    as extern "system" fn(
                        EnvUnowned<'static>,
                        JClass<'static>,
                        jint,
                        jboolean,
                        jboolean,
                    ) as *mut c_void,
            ),
            NativeMethod::from_raw_parts(
                jni_str!("nativeBackgroundRefresh"),
                jni_str!("(J)V"),
                native_background_refresh
                    as extern "system" fn(EnvUnowned<'static>, JClass<'static>, jlong)
                    as *mut c_void,
            ),
            NativeMethod::from_raw_parts(
                jni_str!("nativeBackgroundExpired"),
                jni_str!("(J)V"),
                native_background_expired
                    as extern "system" fn(EnvUnowned<'static>, JClass<'static>, jlong)
                    as *mut c_void,
            ),
        ]
    };
    // SAFETY: each method above matches the signature it is registered with.
    unsafe { env.register_native_methods(&class, &methods) }?;
    let global = env.new_global_ref(&class)?;
    Ok(SERVICES_CLASS.get_or_init(|| global))
}

/// Runs `f` with this thread's JNI environment and the `AppServices` class. A failure is logged
/// by `what` alone (never an argument), and any Java exception is cleared.
fn call<T>(
    what: &str,
    f: impl FnOnce(&mut Env<'_>, &JClass<'_>) -> JniResult<T>,
) -> Result<T, SystemError> {
    let Ok(vm) = JavaVM::singleton() else {
        return Err(SystemError::Unavailable("the Java VM".into()));
    };
    let outcome = vm.attach_current_thread(|env| -> JniResult<Result<T, SystemError>> {
        let class = match services_class(env) {
            Ok(class) => class,
            Err(failure) => {
                clear_exception(env);
                log::error!("{what}: the pelage library's AppServices: {failure}");
                return Ok(Err(SystemError::Unavailable(
                    "the pelage library's AppServices class".into(),
                )));
            }
        };
        match f(env, class) {
            Ok(value) => Ok(Ok(value)),
            Err(failure) => {
                clear_exception(env);
                log::warn!("{what} failed: {failure}");
                Ok(Err(SystemError::Failed(format!(
                    "AppServices.{what} failed"
                ))))
            }
        }
    });
    outcome.unwrap_or_else(|failure| {
        log::error!("{what}: no JNI environment: {failure}");
        Err(SystemError::Unavailable("a JNI environment".into()))
    })
}

fn call_int(
    what: &str,
    f: impl for<'local> FnOnce(
        &mut Env<'local>,
        &JClass<'_>,
    ) -> JniResult<jni::objects::JValueOwned<'local>>,
) -> Result<i32, SystemError> {
    call(what, |env, class| f(env, class)?.i())
}

fn call_string(
    what: &str,
    f: impl for<'local> FnOnce(
        &mut Env<'local>,
        &JClass<'_>,
    ) -> JniResult<jni::objects::JValueOwned<'local>>,
) -> Result<Option<String>, SystemError> {
    call(what, |env, class| {
        let value = f(env, class)?.l()?;
        if value.is_null() {
            return Ok(None);
        }
        let text = env.cast_local::<JString>(value)?;
        Ok(Some(text.try_to_string(env)?))
    })
}

fn optional_string<'local>(
    env: &mut Env<'local>,
    text: Option<&str>,
) -> JniResult<JObject<'local>> {
    Ok(match text {
        Some(text) => env.new_string(text)?.into(),
        None => JObject::null(),
    })
}

fn clear_exception(env: &mut Env<'_>) {
    // Not described: an exception's message could quote what was being stored.
    if env.exception_check() {
        env.exception_clear();
    }
}

/// Permission requests waiting for `nativeAnswer`, by request number.
fn waiting() -> MutexGuard<'static, BTreeMap<i64, oneshot::Sender<i32>>> {
    static WAITING: Mutex<BTreeMap<i64, oneshot::Sender<i32>>> = Mutex::new(BTreeMap::new());
    WAITING.lock().unwrap_or_else(PoisonError::into_inner)
}

/// `AppServices.nativeAnswer(request, status)`: the answer to a request that returned
/// [`code::PENDING`]. It only completes a channel, so any thread may call it; Kotlin calls it on
/// the UI thread. An unknown request is ignored.
extern "system" fn native_answer<'local>(
    _env: EnvUnowned<'local>,
    _class: JClass<'local>,
    request: jlong,
    status: jint,
) {
    guard(|| {
        if let Some(sender) = waiting().remove(&request) {
            let _ = sender.send(status);
        }
    });
}

/// `AppServices.nativeActivation(kind, first, second, third)`: one tap or link, checked as
/// untrusted and queued for the app's handler. Kotlin calls it on the UI thread; it only queues,
/// so the handler runs in a later turn of GPUI's executor.
extern "system" fn native_activation<'local>(
    mut env: EnvUnowned<'local>,
    _class: JClass<'local>,
    kind: jint,
    first: JString<'local>,
    second: JString<'local>,
    third: JString<'local>,
) {
    guard(|| {
        let fields = env.with_env(|env| -> JniResult<[Option<String>; 3]> {
            let read = |text: &JString<'_>| -> JniResult<Option<String>> {
                if text.is_null() {
                    Ok(None)
                } else {
                    text.try_to_string(env).map(Some)
                }
            };
            Ok([read(&first)?, read(&second)?, read(&third)?])
        });
        let jni::Outcome::Ok([first, second, third]) = fields.into_outcome() else {
            return;
        };
        if let Some(activation) =
            plan::activation(kind, first.as_deref(), second.as_deref(), third.as_deref())
        {
            deliver_activation(activation, false);
        }
    });
}

/// `AppServices.nativeNetwork(reachability, expensive, constrained)`: the default network
/// changed. It only sends on a channel, so GPUI hears it in a later turn.
extern "system" fn native_network<'local>(
    _env: EnvUnowned<'local>,
    _class: JClass<'local>,
    reachability: jint,
    expensive: jboolean,
    constrained: jboolean,
) {
    guard(|| {
        if let Some(updates) = network_updates().as_ref() {
            let state = plan::network_state(reachability, expensive, constrained);
            let _ = updates.unbounded_send(StateUpdate::Network(state));
        }
    });
}

/// `AppServices.nativeBackgroundRefresh(run)`: WorkManager started run `run`. Kotlin calls it on
/// the UI thread, where the app's handler runs; finishing tells Kotlin from any thread.
extern "system" fn native_background_refresh<'local>(
    _env: EnvUnowned<'local>,
    _class: JClass<'local>,
    run: jlong,
) {
    guard(|| {
        let expired = Arc::new(AtomicBool::new(false));
        runs().insert(run, expired.clone());
        let finish = Box::new(move |success: bool| {
            runs().remove(&run);
            let _ = call_int("finishRefresh", |env, class| {
                env.call_static_method(
                    class,
                    jni_str!("finishRefresh"),
                    jni_sig!("(JZ)I"),
                    &[JValue::Long(run), JValue::Bool(success)],
                )
            });
        });
        start_run(BackgroundRun::new(expired, finish));
    });
}

/// `AppServices.nativeBackgroundExpired(run)`: Android stopped the run before it finished.
extern "system" fn native_background_expired<'local>(
    _env: EnvUnowned<'local>,
    _class: JClass<'local>,
    run: jlong,
) {
    guard(|| {
        if let Some(expired) = runs().get(&run) {
            expired.store(true, Ordering::Release);
        }
    });
}

/// Runs `body`, aborting the process if it panics: unwinding into ART frames is undefined.
fn guard(body: impl FnOnce()) {
    if catch_unwind(AssertUnwindSafe(body)).is_err() {
        log::error!("panic in a native AppServices method; aborting");
        std::process::abort();
    }
}
