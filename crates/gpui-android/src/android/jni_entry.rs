//! The JNI boundary: `JNI_OnLoad`'s work, the native methods of
//! `dev.sluke.nativegpui.bridge.NativeBridge` (bound with `RegisterNatives`, never by symbol
//! name), and nothing else. Every entry runs inside [`guard`], checks it is on the UI thread,
//! resolves its handle through the generation-checked table, and turns JNI errors into log
//! lines with any Java exception cleared.

use super::{
    AndroidPlatform, events,
    host::{self, Host, Surface},
    java::ActivityRef,
    platform::{PlatformState, platform_state},
    window::{BatchBuffer, WindowState},
};
use crate::{android::guard, config::HostConfig};
use gpui::{App, AppLifecyclePhase, Application, ApplicationHandle};
use jni::{
    Env, EnvUnowned, JavaVM, NativeMethod,
    errors::Result as JniResult,
    jni_sig, jni_str,
    objects::{JByteBuffer, JClass, JFloatArray, JLongArray, JMethodID, JObject, JString, JValue},
    refs::Global,
    signature::JavaType,
    sys::{jboolean, jint, jlong, jobject},
};
use std::{cell::RefCell, ffi::c_void, rc::Rc, sync::OnceLock};

/// Must equal `NativeBridge.PROTOCOL_VERSION` in Kotlin; `nativeInit` refuses any other.
pub(crate) const PROTOCOL_VERSION: jint = 1;

static LAUNCH: OnceLock<fn(&mut App)> = OnceLock::new();

thread_local! {
    /// The app, alive for the life of the process once the first activity starts it.
    static APP: RefCell<Option<ApplicationHandle>> = const { RefCell::new(None) };
}

/// `JNI_OnLoad` for an app built on this platform; `native_gpui::android_main!` calls it with
/// the app's launch function. Registers the native methods and returns the JNI version, or
/// `JNI_ERR` when the Kotlin library does not match.
///
/// # Safety
///
/// `vm` must be the `JavaVM` pointer Android passed to `JNI_OnLoad`.
pub unsafe fn on_load(vm: *mut jni::sys::JavaVM, launch: fn(&mut App)) -> jint {
    guard(|| {
        android_logger::init_once(
            android_logger::Config::default()
                .with_max_level(log::LevelFilter::Info)
                .with_tag("gpui"),
        );
        // A panic message can quote user text, even a secure field's; release builds log only
        // where it panicked.
        std::panic::set_hook(Box::new(|info| {
            let message = crate::panic_text::logged(info.payload());
            match info.location() {
                Some(at) => log::error!("panicked at {}:{}: {message}", at.file(), at.line()),
                None => log::error!("panicked: {message}"),
            }
        }));
        if vm.is_null() {
            return jni::sys::JNI_ERR;
        }
        // SAFETY: Android passes JNI_OnLoad a valid VM that lives as long as the process.
        let vm = unsafe { JavaVM::from_raw(vm) };
        if LAUNCH.set(launch).is_err() {
            log::warn!("JNI_OnLoad ran twice; keeping the first launch function");
        }
        let registered = vm.attach_current_thread(|env| -> JniResult<()> {
            let class = env.find_class(jni_str!("dev/sluke/nativegpui/bridge/NativeBridge"))?;
            // SAFETY: each function pointer below has exactly the parameters and return type of
            // the JNI signature it is registered with, and all are static methods taking the
            // class as their second parameter.
            unsafe { env.register_native_methods(&class, &natives()) }
        });
        match registered {
            Ok(()) => jni::sys::JNI_VERSION_1_6,
            Err(error) => {
                log::error!("could not register NativeBridge's native methods: {error}");
                jni::sys::JNI_ERR
            }
        }
    })
}

macro_rules! native {
    ($name:literal, $sig:literal, $function:expr) => {
        // SAFETY: see `on_load`; the signature literal and the function's parameters match.
        unsafe {
            NativeMethod::from_raw_parts(jni_str!($name), jni_str!($sig), $function as *mut c_void)
        }
    };
}

fn natives() -> [NativeMethod<'static>; 16] {
    [
        native!(
            "nativeInit",
            "(Ldev/sluke/nativegpui/NativeGpuiActivity;I)J",
            native_init
                as extern "system" fn(
                    EnvUnowned<'static>,
                    JClass<'static>,
                    JObject<'static>,
                    jint,
                ) -> jlong
        ),
        native!(
            "nativeStart",
            "(J)V",
            native_start as extern "system" fn(EnvUnowned<'static>, JClass<'static>, jlong)
        ),
        native!(
            "nativeSurface",
            "(JLandroid/view/Surface;II)V",
            native_surface
                as extern "system" fn(
                    EnvUnowned<'static>,
                    JClass<'static>,
                    jlong,
                    JObject<'static>,
                    jint,
                    jint,
                )
        ),
        native!(
            "nativeConfig",
            "(JLjava/nio/ByteBuffer;)V",
            native_config
                as extern "system" fn(
                    EnvUnowned<'static>,
                    JClass<'static>,
                    jlong,
                    JByteBuffer<'static>,
                )
        ),
        native!(
            "nativeTheme",
            "(Ljava/nio/ByteBuffer;I)V",
            native_theme
                as extern "system" fn(
                    EnvUnowned<'static>,
                    JClass<'static>,
                    JByteBuffer<'static>,
                    jint,
                )
        ),
        native!(
            "nativeFrame",
            "(JJ)Ljava/nio/ByteBuffer;",
            native_frame
                as extern "system" fn(
                    EnvUnowned<'static>,
                    JClass<'static>,
                    jlong,
                    jlong,
                ) -> jobject
        ),
        native!(
            "nativeFollow",
            "(JJ)Ljava/nio/ByteBuffer;",
            native_follow
                as extern "system" fn(
                    EnvUnowned<'static>,
                    JClass<'static>,
                    jlong,
                    jlong,
                ) -> jobject
        ),
        native!(
            "nativeTouch",
            "(J[FI[J)V",
            native_touch
                as extern "system" fn(
                    EnvUnowned<'static>,
                    JClass<'static>,
                    jlong,
                    JFloatArray<'static>,
                    jint,
                    JLongArray<'static>,
                )
        ),
        native!(
            "nativeKey",
            "(JIIIII)Z",
            native_key
                as extern "system" fn(
                    EnvUnowned<'static>,
                    JClass<'static>,
                    jlong,
                    jint,
                    jint,
                    jint,
                    jint,
                    jint,
                ) -> jboolean
        ),
        native!(
            "nativeEvent",
            "(JJIIIJDLjava/lang/String;)V",
            native_event
                as extern "system" fn(
                    EnvUnowned<'static>,
                    JClass<'static>,
                    jlong,
                    jlong,
                    jint,
                    jint,
                    jint,
                    jlong,
                    f64,
                    JString<'static>,
                )
        ),
        native!(
            "nativeEvents",
            "(JLjava/nio/ByteBuffer;I)V",
            native_events
                as extern "system" fn(
                    EnvUnowned<'static>,
                    JClass<'static>,
                    jlong,
                    JByteBuffer<'static>,
                    jint,
                )
        ),
        native!(
            "nativeIme",
            "(JIIILjava/lang/String;)Ljava/lang/String;",
            native_ime
                as extern "system" fn(
                    EnvUnowned<'static>,
                    JClass<'static>,
                    jlong,
                    jint,
                    jint,
                    jint,
                    JString<'static>,
                ) -> jobject
        ),
        native!(
            "nativeBack",
            "(J)V",
            native_back as extern "system" fn(EnvUnowned<'static>, JClass<'static>, jlong)
        ),
        native!(
            "nativeRedraw",
            "(J)V",
            native_redraw as extern "system" fn(EnvUnowned<'static>, JClass<'static>, jlong)
        ),
        native!(
            "nativeLifecycle",
            "(JI)V",
            native_lifecycle
                as extern "system" fn(EnvUnowned<'static>, JClass<'static>, jlong, jint)
        ),
        native!(
            "nativeRelease",
            "(J)V",
            native_release as extern "system" fn(EnvUnowned<'static>, JClass<'static>, jlong)
        ),
    ]
}

/// Android's UI thread is the process's first thread, whose id is the process id.
fn on_ui_thread(entry: &str) -> bool {
    // SAFETY: gettid and getpid have no preconditions.
    let main = unsafe { libc::gettid() == libc::getpid() };
    if !main {
        log::error!("{entry} called off the UI thread; ignored");
    }
    main
}

/// Runs `f` with an `Env` for the native call. An error is logged, any Java exception it left
/// is described and cleared, and `T::default()` is returned to Kotlin.
fn with_env<'local, T: Default>(
    env: &mut EnvUnowned<'local>,
    entry: &str,
    f: impl FnOnce(&mut Env<'local>) -> JniResult<T>,
) -> T {
    let outcome = env.with_env_no_catch(|env| -> JniResult<T> {
        match f(env) {
            Ok(value) => Ok(value),
            Err(error) => {
                if env.exception_check() {
                    env.exception_describe();
                    env.exception_clear();
                }
                log::error!("{entry}: {error}");
                Ok(T::default())
            }
        }
    });
    match outcome.into_outcome() {
        jni::Outcome::Ok(value) => value,
        jni::Outcome::Err(error) => {
            log::error!("{entry}: {error}");
            T::default()
        }
        jni::Outcome::Panic(payload) => std::panic::resume_unwind(payload),
    }
}

/// The front window shown in `host`'s activity, if `host` is the current activity.
fn front_window(state: &PlatformState, host: &Rc<Host>) -> Option<Rc<WindowState>> {
    let current = state.host()?;
    if !Rc::ptr_eq(&current, host) {
        return None;
    }
    state.front_window()
}

extern "system" fn native_init<'local>(
    mut env: EnvUnowned<'local>,
    _class: JClass<'local>,
    activity: JObject<'local>,
    protocol: jint,
) -> jlong {
    guard(|| {
        if !on_ui_thread("nativeInit") {
            return 0;
        }
        if protocol != PROTOCOL_VERSION {
            log::error!(
                "the nativegpui Kotlin library speaks protocol {protocol}, this native library {PROTOCOL_VERSION}; rebuild both from the same commit"
            );
            return 0;
        }
        with_env(&mut env, "nativeInit", |env| {
            let activity = ActivityRef::new(env, &activity)?;
            Ok(host::register(Rc::new(Host::new(activity))))
        })
    })
}

extern "system" fn native_start<'local>(
    _env: EnvUnowned<'local>,
    _class: JClass<'local>,
    handle: jlong,
) {
    guard(|| {
        if !on_ui_thread("nativeStart") {
            return;
        }
        let Some(host) = host::lookup(handle) else {
            return;
        };
        if let Some(state) = platform_state() {
            state.attach_host(host);
            return;
        }
        let Some(launch) = LAUNCH.get().copied() else {
            log::error!("no launch function: the library has no android_main!");
            return;
        };
        let platform = AndroidPlatform::new(false);
        platform.0.attach_host(host);
        let application = Application::with_platform(Rc::new(platform));
        // Back on the task's root finishes the activity and closes its windows while the process
        // lives on; launching the app again runs the launch function again, which opens its
        // window as at first launch. Apps cannot register their own reopen handler on Android.
        application.on_reopen(launch);
        let app = application.run_embedded(launch);
        APP.with(|slot| *slot.borrow_mut() = Some(app));
    })
}

extern "system" fn native_surface<'local>(
    mut env: EnvUnowned<'local>,
    _class: JClass<'local>,
    handle: jlong,
    surface: JObject<'local>,
    width: jint,
    height: jint,
) {
    guard(|| {
        if !on_ui_thread("nativeSurface") {
            return;
        }
        let (Some(host), Some(state)) = (host::lookup(handle), platform_state()) else {
            return;
        };
        let current = host
            .surface
            .borrow()
            .as_ref()
            .map(|current| current.0.ptr().as_ptr() as usize);
        if surface.is_null() {
            log::info!("surface destroyed");
            state.release_surface_of(&host);
            if let Some(current) = current {
                state.surface_lost(current);
            }
            host.surface.borrow_mut().take();
            return;
        }
        let native = with_env(&mut env, "nativeSurface", |env| {
            // SAFETY: `env` is this native call's environment and `surface` a live
            // android.view.Surface; the returned window holds its own reference.
            Ok(unsafe {
                ndk::native_window::NativeWindow::from_surface(
                    env.get_raw().cast(),
                    surface.as_raw().cast(),
                )
            })
        });
        let Some(native) = native else {
            log::error!("the surface has no native window");
            return;
        };
        let same = host
            .surface
            .borrow()
            .as_ref()
            .is_some_and(|current| current.0.ptr() == native.ptr());
        if !same {
            log::info!("surface created, {width} x {height} px");
            state.release_surface_of(&host);
            if let Some(current) = current {
                state.surface_lost(current);
            }
            *host.surface.borrow_mut() = Some(Surface(native));
        }
        host.surface_size.set((width.max(0), height.max(0)));
        let is_current = state
            .host()
            .is_some_and(|current| Rc::ptr_eq(&current, &host));
        if is_current {
            state.surface_ready(&host);
        }
    })
}

extern "system" fn native_config<'local>(
    mut env: EnvUnowned<'local>,
    _class: JClass<'local>,
    handle: jlong,
    buffer: JByteBuffer<'local>,
) {
    guard(|| {
        if !on_ui_thread("nativeConfig") {
            return;
        }
        let Some(host) = host::lookup(handle) else {
            return;
        };
        let config = with_env(&mut env, "nativeConfig", |env| {
            let address = env.get_direct_buffer_address(&buffer)?;
            let capacity = env.get_direct_buffer_capacity(&buffer)?;
            if address.is_null() {
                return Ok(None);
            }
            // SAFETY: a direct buffer's address is valid for `capacity` bytes while the buffer
            // is reachable, which it is for this call; it is only read here.
            let bytes = unsafe { std::slice::from_raw_parts(address, capacity) };
            Ok(Some(HostConfig::decode(bytes)))
        });
        match config {
            Some(Ok(config)) => {
                host.config.set(config);
                host.configured.set(true);
                if let Some(window) = platform_state().and_then(|state| front_window(&state, &host))
                {
                    window.config_changed(&config);
                }
            }
            Some(Err(error)) => log::error!("nativeConfig: {error}"),
            None => log::error!("nativeConfig: not a direct buffer"),
        }
    })
}

/// The system theme record (`ThemeWriter.kt`), sent before `nativeStart` and whenever the
/// system's look changes. It is the app's, not an activity's, so it takes no handle.
extern "system" fn native_theme<'local>(
    mut env: EnvUnowned<'local>,
    _class: JClass<'local>,
    buffer: JByteBuffer<'local>,
    length: jint,
) {
    guard(|| {
        if !on_ui_thread("nativeTheme") {
            return;
        }
        let Ok(length) = usize::try_from(length) else {
            return;
        };
        with_env(&mut env, "nativeTheme", |env| {
            let address = env.get_direct_buffer_address(&buffer)?;
            let capacity = env.get_direct_buffer_capacity(&buffer)?;
            if address.is_null() || length > capacity {
                log::error!("nativeTheme: not a direct buffer, or shorter than {length} bytes");
                return Ok(());
            }
            // SAFETY: a direct buffer's address is valid for `capacity` bytes while the buffer is
            // reachable, which it is for this call, and `length` is within it; Kotlin does not
            // write it until the call returns, and the bytes are copied before then.
            let bytes = unsafe { std::slice::from_raw_parts(address.cast_const(), length) };
            super::theme::deliver(bytes);
            Ok(())
        });
    })
}

/// One Choreographer frame: GPUI lays out and paints and the render thread presents. The control
/// layer's batch comes back to Kotlin once that frame's pixels are drawn, so it is applied on
/// the vsync after them. Returns `null` when no hosted control changed or the batch is held.
extern "system" fn native_frame<'local>(
    mut env: EnvUnowned<'local>,
    _class: JClass<'local>,
    handle: jlong,
    _frame_nanos: jlong,
) -> jobject {
    guard(|| {
        if !on_ui_thread("nativeFrame") {
            return std::ptr::null_mut();
        }
        let Some(host) = host::lookup(handle) else {
            return std::ptr::null_mut();
        };
        host.frame_pending.set(false);
        let Some(window) = platform_state().and_then(|state| front_window(&state, &host)) else {
            host.set_high_frame_rate(false);
            return std::ptr::null_mut();
        };
        if window.frame() {
            host.request_frame();
        } else {
            host.set_high_frame_rate(window.input.is_touching());
        }
        let Some(layer) = window.control_layer() else {
            return std::ptr::null_mut();
        };
        if !window.batch_may_go() {
            return std::ptr::null_mut();
        }
        let mut batch = std::ptr::null_mut();
        layer.take_batch(&mut |bytes, capacity| {
            batch = with_env(&mut env, "nativeFrame", |env| {
                batch_buffer(env, &window, bytes, capacity)
            });
        });
        batch
    })
}

thread_local! {
    /// `java.nio.Buffer.limit(int)`, resolved on the first batch.
    static BUFFER_LIMIT: std::cell::OnceCell<(Global<JClass<'static>>, JMethodID)> =
        const { std::cell::OnceCell::new() };
}

/// The window's direct buffer over `bytes`' storage with its limit at their end, as a new local
/// reference for Kotlin. The buffer object is re-made only when the storage moved.
fn batch_buffer(
    env: &mut Env<'_>,
    window: &WindowState,
    bytes: &[u8],
    capacity: usize,
) -> JniResult<jobject> {
    let storage = (bytes.as_ptr() as usize, capacity);
    let mut cached = window.batch_buffer().borrow_mut();
    if cached
        .as_ref()
        .is_none_or(|cached| cached.storage != storage)
    {
        // SAFETY: the control layer keeps this storage alive and unmoved until it reports a new
        // one, and the cached buffer is replaced then; Kotlin keeps no reference past `apply`,
        // which returns before Rust writes the storage again. Kotlin never reads past the limit,
        // so the spare capacity is never read.
        let buffer = unsafe { env.new_direct_byte_buffer(bytes.as_ptr().cast_mut(), capacity) }?;
        *cached = Some(BatchBuffer {
            storage,
            buffer: env.new_global_ref(&buffer)?,
        });
    }
    let buffer = &cached.as_ref().expect("cached above").buffer;
    let limit = BUFFER_LIMIT.with(|cell| -> JniResult<JMethodID> {
        if let Some((_, limit)) = cell.get() {
            return Ok(*limit);
        }
        let class = env.find_class(jni_str!("java/nio/Buffer"))?;
        let limit =
            env.get_method_id(&class, jni_str!("limit"), jni_sig!("(I)Ljava/nio/Buffer;"))?;
        let _ = cell.set((env.new_global_ref(&class)?, limit));
        Ok(limit)
    })?;
    let length = jint::try_from(bytes.len())
        .map_err(|_| jni::errors::Error::JniCall(jni::errors::JniError::InvalidArguments))?;
    // SAFETY: `limit` is `Buffer.limit(int)` and `buffer` is a ByteBuffer; the returned buffer
    // is the same object, dropped as a local reference.
    unsafe {
        env.call_method_unchecked(
            &**buffer,
            limit,
            JavaType::Object,
            &[JValue::Int(length).as_jni()],
        )
    }?;
    Ok(env.new_local_ref(&**buffer)?.into_raw())
}

/// A follow frame inside a native list's traversal (design 1.5); native lists arrive with M4.
extern "system" fn native_follow<'local>(
    _env: EnvUnowned<'local>,
    _class: JClass<'local>,
    _handle: jlong,
    _frame_nanos: jlong,
) -> jobject {
    std::ptr::null_mut()
}

/// The largest pointer batch read: a MotionEvent with many pointers and a long history.
const MAX_POINTER_ENTRIES: usize = 512;

thread_local! {
    static POINTER_SCRATCH: RefCell<(Vec<f32>, Vec<i64>)> = const { RefCell::new((Vec::new(), Vec::new())) };
}

extern "system" fn native_touch<'local>(
    mut env: EnvUnowned<'local>,
    _class: JClass<'local>,
    handle: jlong,
    samples: JFloatArray<'local>,
    count: jint,
    meta: JLongArray<'local>,
) {
    guard(|| {
        if !on_ui_thread("nativeTouch") {
            return;
        }
        let Ok(count) = usize::try_from(count) else {
            return;
        };
        if count == 0 {
            return;
        }
        if count > MAX_POINTER_ENTRIES {
            log::warn!("dropped a pointer batch of {count} samples (limit {MAX_POINTER_ENTRIES})");
            return;
        }
        let Some(window) = host::lookup(handle)
            .and_then(|host| platform_state().and_then(|state| front_window(&state, &host)))
        else {
            return;
        };
        POINTER_SCRATCH.with(|scratch| {
            let mut scratch = scratch.borrow_mut();
            let (floats, longs) = &mut *scratch;
            floats.resize(count * 4, 0.0);
            longs.resize(2 + count * 3, 0);
            let read = with_env(&mut env, "nativeTouch", |env| {
                samples.get_region(env, 0, floats)?;
                meta.get_region(env, 0, longs)?;
                Ok(true)
            });
            if read {
                events::handle_pointer(&window, floats, longs, count);
            }
        });
    })
}

extern "system" fn native_key<'local>(
    _env: EnvUnowned<'local>,
    _class: JClass<'local>,
    handle: jlong,
    action: jint,
    key_code: jint,
    meta: jint,
    unicode: jint,
    repeat: jint,
) -> jboolean {
    guard(|| {
        if !on_ui_thread("nativeKey") {
            return false;
        }
        let Some(window) = host::lookup(handle)
            .and_then(|host| platform_state().and_then(|state| front_window(&state, &host)))
        else {
            return false;
        };
        events::handle_key(&window, action == 0, key_code, meta, unicode as u32, repeat)
    })
}

/// A hosted control's event (design 5.4); hosted controls arrive with M2.
#[allow(clippy::too_many_arguments)]
extern "system" fn native_event<'local>(
    _env: EnvUnowned<'local>,
    _class: JClass<'local>,
    _handle: jlong,
    _key: jlong,
    _instance: jint,
    _channel: jint,
    _kind: jint,
    _long: jlong,
    _double: f64,
    _string: JString<'local>,
) {
}

/// Hosted controls' events, encoded by Kotlin's `EventWriter`. The control layer decodes them,
/// drops stale ones and schedules their handlers; nothing here re-enters GPUI.
extern "system" fn native_events<'local>(
    mut env: EnvUnowned<'local>,
    _class: JClass<'local>,
    handle: jlong,
    events: JByteBuffer<'local>,
    length: jint,
) {
    guard(|| {
        if !on_ui_thread("nativeEvents") {
            return;
        }
        let Some(window) = host::lookup(handle)
            .and_then(|host| platform_state().and_then(|state| front_window(&state, &host)))
        else {
            return;
        };
        let Some(layer) = window.control_layer() else {
            return;
        };
        let Ok(length) = usize::try_from(length) else {
            return;
        };
        with_env(&mut env, "nativeEvents", |env| {
            let address = env.get_direct_buffer_address(&events)?;
            let capacity = env.get_direct_buffer_capacity(&events)?;
            if address.is_null() || length > capacity {
                log::error!("nativeEvents: not a direct buffer, or shorter than {length} bytes");
                return Ok(());
            }
            // SAFETY: a direct buffer's address is valid for `capacity` bytes while the buffer is
            // reachable, which it is for this call, and `length` is within it; Kotlin does not
            // write it until the call returns.
            let bytes = unsafe { std::slice::from_raw_parts(address.cast_const(), length) };
            layer.deliver(bytes);
            Ok(())
        });
    })
}

/// One `GpuiInputConnection` call on GPUI's focused text input ([`crate::ime`]). Returns the
/// op's string result, or `null` when no input is focused or GPUI is busy drawing.
extern "system" fn native_ime<'local>(
    mut env: EnvUnowned<'local>,
    _class: JClass<'local>,
    handle: jlong,
    op: jint,
    a: jint,
    b: jint,
    text: JString<'local>,
) -> jobject {
    guard(|| {
        if !on_ui_thread("nativeIme") {
            return std::ptr::null_mut();
        }
        let Some(window) = host::lookup(handle)
            .and_then(|host| platform_state().and_then(|state| front_window(&state, &host)))
        else {
            return std::ptr::null_mut();
        };
        with_env(&mut env, "nativeIme", |env| {
            let text = if text.is_null() {
                None
            } else {
                Some(text.try_to_string(env)?)
            };
            let Some(result) = window.ime(op, a, b, text.as_deref()) else {
                return Ok(std::ptr::null_mut());
            };
            Ok(env.new_string(result)?.into_raw())
        })
    })
}

extern "system" fn native_back<'local>(
    _env: EnvUnowned<'local>,
    _class: JClass<'local>,
    handle: jlong,
) {
    guard(|| {
        if !on_ui_thread("nativeBack") {
            return;
        }
        if let Some(window) = host::lookup(handle)
            .and_then(|host| platform_state().and_then(|state| front_window(&state, &host)))
        {
            window.back();
        }
    })
}

/// Debuggable apps only, which the Kotlin side checks: the smoke asks for the front window to be
/// drawn again in full, and for a log line once that frame is presented.
extern "system" fn native_redraw<'local>(
    _env: EnvUnowned<'local>,
    _class: JClass<'local>,
    handle: jlong,
) {
    guard(|| {
        if !on_ui_thread("nativeRedraw") {
            return;
        }
        if let Some(window) = host::lookup(handle)
            .and_then(|host| platform_state().and_then(|state| front_window(&state, &host)))
        {
            window.redraw_on_request();
        }
    })
}

/// Lifecycle phases as `NativeGpuiActivity` numbers them.
const STARTED: jint = 0;
const RESUMED: jint = 1;
const PAUSED: jint = 2;
const STOPPED: jint = 3;
const TRIM_MEMORY: jint = 4;
const FINISHING: jint = 5;

extern "system" fn native_lifecycle<'local>(
    _env: EnvUnowned<'local>,
    _class: JClass<'local>,
    handle: jlong,
    phase: jint,
) {
    guard(|| {
        if !on_ui_thread("nativeLifecycle") {
            return;
        }
        let (Some(host), Some(state)) = (host::lookup(handle), platform_state()) else {
            return;
        };
        match phase {
            STARTED | STOPPED => host.started.set(phase == STARTED),
            RESUMED | PAUSED => host.resumed.set(phase == RESUMED),
            _ => {}
        }
        // An older instance of the activity coming back while a newer one was current (another
        // app launched a second instance): the windows move back to it.
        if phase == STARTED && !state.is_current(&host) {
            state.attach_host(host.clone());
            if host.has_surface() {
                state.surface_ready(&host);
            }
        }
        if !state.is_current(&host) {
            return;
        }
        match phase {
            STARTED => state.lifecycle_changed(AppLifecyclePhase::Foreground),
            RESUMED => state.lifecycle_changed(AppLifecyclePhase::Active),
            PAUSED => state.lifecycle_changed(AppLifecyclePhase::Inactive),
            STOPPED => {
                host.set_high_frame_rate(false);
                state.lifecycle_changed(AppLifecyclePhase::Background);
            }
            TRIM_MEMORY => state.memory_warning(),
            // Windows close with the last activity only; another one takes them on release.
            FINISHING if host::all().len() <= 1 => {
                for window in state.live_windows() {
                    window.activity_finished();
                }
            }
            FINISHING => {}
            other => log::warn!("unknown lifecycle phase {other}"),
        }
    })
}

extern "system" fn native_release<'local>(
    _env: EnvUnowned<'local>,
    _class: JClass<'local>,
    handle: jlong,
) {
    guard(|| {
        if !on_ui_thread("nativeRelease") {
            return;
        }
        let Some(host) = host::release(handle) else {
            return;
        };
        if let Some(state) = platform_state() {
            if let Some(surface) = host.surface.borrow().as_ref() {
                state.surface_lost(surface.0.ptr().as_ptr() as usize);
            }
            state.detach_host(&host);
        }
        host.surface.borrow_mut().take();
    })
}
