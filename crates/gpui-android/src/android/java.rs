//! Calls from Rust into Kotlin. Every callee is a `@Keep` method on `NativeGpuiActivity`,
//! resolved once to a `JMethodID` when the activity registers and called only on the UI thread.
//! A Java exception is described, cleared and logged; it never stays pending into the next call.

use jni::{
    Env, JavaVM,
    errors::Result as JniResult,
    jni_sig, jni_str,
    objects::{JClass, JMethodID, JObject, JString, JValue},
    refs::Global,
    signature::{JavaType, Primitive},
    sys::jvalue,
};

/// The activity, held as a global reference until `nativeRelease` (its `onDestroy`).
pub(crate) struct ActivityRef {
    activity: Global<JObject<'static>>,
    // Keeps the class, and so the method IDs below, alive.
    _class: Global<JClass<'static>>,
    request_frame: JMethodID,
    set_high_frame_rate: JMethodID,
    set_back_enabled: JMethodID,
    read_clipboard: JMethodID,
    write_clipboard: JMethodID,
    open_url: JMethodID,
    finish_task: JMethodID,
    measure_control: JMethodID,
    text_input: JMethodID,
    perform_haptic: JMethodID,
    announce: JMethodID,
}

const VOID: JavaType = JavaType::Primitive(Primitive::Void);
const BOOLEAN: JavaType = JavaType::Primitive(Primitive::Boolean);
const LONG: JavaType = JavaType::Primitive(Primitive::Long);

impl ActivityRef {
    pub(crate) fn new(env: &mut Env<'_>, activity: &JObject<'_>) -> JniResult<Self> {
        let class = env.get_object_class(activity)?;
        let mut method = |name, sig| env.get_method_id(&class, name, sig);
        let request_frame = method(jni_str!("requestFrame"), jni_sig!("()V"))?;
        let set_high_frame_rate = method(jni_str!("setHighFrameRate"), jni_sig!("(Z)V"))?;
        let set_back_enabled = method(jni_str!("setBackEnabled"), jni_sig!("(Z)V"))?;
        let read_clipboard = method(jni_str!("readClipboard"), jni_sig!("()Ljava/lang/String;"))?;
        let write_clipboard = method(
            jni_str!("writeClipboard"),
            jni_sig!("(Ljava/lang/String;Z)V"),
        )?;
        let open_url = method(
            jni_str!("openUrl"),
            jni_sig!("(Ljava/lang/String;Ljava/lang/String;)Z"),
        )?;
        let finish_task = method(jni_str!("finishTask"), jni_sig!("()V"))?;
        let measure_control = method(
            jni_str!("measureControl"),
            jni_sig!("(ILjava/nio/ByteBuffer;)J"),
        )?;
        let text_input = method(jni_str!("textInput"), jni_sig!("(I)V"))?;
        let perform_haptic = method(jni_str!("performHaptic"), jni_sig!("(I)Z"))?;
        let announce = method(jni_str!("announce"), jni_sig!("(Ljava/lang/String;)V"))?;
        Ok(Self {
            text_input,
            _class: env.new_global_ref(&class)?,
            activity: env.new_global_ref(activity)?,
            request_frame,
            set_high_frame_rate,
            set_back_enabled,
            read_clipboard,
            write_clipboard,
            open_url,
            finish_task,
            measure_control,
            perform_haptic,
            announce,
        })
    }

    pub(crate) fn request_frame(&self) {
        self.call_void(self.request_frame, &[]);
    }

    pub(crate) fn set_high_frame_rate(&self, high: bool) {
        self.call_void(self.set_high_frame_rate, &[JValue::Bool(high).as_jni()]);
    }

    pub(crate) fn set_back_enabled(&self, enabled: bool) {
        self.call_void(self.set_back_enabled, &[JValue::Bool(enabled).as_jni()]);
    }

    /// The soft keyboard and GPUI's focused text input; Kotlin acts after this call returns.
    pub(crate) fn text_input(&self, op: i32) {
        self.call_void(self.text_input, &[JValue::Int(op).as_jni()]);
    }

    /// `View.performHapticFeedback(constant)` on the decor view; whether it played.
    pub(crate) fn perform_haptic(&self, constant: i32) -> bool {
        with_env("performHaptic", |env| {
            // SAFETY: the method ID matches `(I)Z`, and the one argument is an int.
            let played = unsafe {
                env.call_method_unchecked(
                    &*self.activity,
                    self.perform_haptic,
                    BOOLEAN,
                    &[JValue::Int(constant).as_jni()],
                )
            }?;
            played.z()
        })
        .unwrap_or(false)
    }

    pub(crate) fn announce(&self, text: &str) {
        with_env("announce", |env| {
            let text = env.new_string(text)?;
            // SAFETY: the method ID matches `(Ljava/lang/String;)V`, and the one argument is a
            // string.
            unsafe {
                env.call_method_unchecked(
                    &*self.activity,
                    self.announce,
                    VOID,
                    &[JValue::Object(&text).as_jni()],
                )
            }?;
            Ok(())
        });
    }

    pub(crate) fn finish_task(&self) {
        self.call_void(self.finish_task, &[]);
    }

    pub(crate) fn read_clipboard(&self) -> Option<String> {
        with_env("readClipboard", |env| {
            // SAFETY: the method ID was resolved from this activity's class with the signature
            // `()Ljava/lang/String;`, and no arguments are passed.
            let value = unsafe {
                env.call_method_unchecked(
                    &*self.activity,
                    self.read_clipboard,
                    JavaType::Object,
                    &[],
                )
            }?;
            let object = value.l()?;
            if object.is_null() {
                return Ok(None);
            }
            let string = env.cast_local::<JString>(object)?;
            Ok(Some(string.try_to_string(env)?))
        })
        .flatten()
    }

    pub(crate) fn write_clipboard(&self, text: &str, sensitive: bool) {
        with_env("writeClipboard", |env| {
            let text = env.new_string(text)?;
            let args = [
                JValue::Object(&text).as_jni(),
                JValue::Bool(sensitive).as_jni(),
            ];
            // SAFETY: the method ID matches `(Ljava/lang/String;Z)V`, and `args` are a string and
            // a boolean.
            unsafe {
                env.call_method_unchecked(&*self.activity, self.write_clipboard, VOID, &args)
            }?;
            Ok(())
        });
    }

    /// Asks Kotlin to open `url`, whose scheme Rust has already allowed as `scheme`; Kotlin
    /// parses it again and refuses it if its parse disagrees. Returns whether an app took it.
    pub(crate) fn open_url(&self, url: &str, scheme: &str) -> bool {
        with_env("openUrl", |env| {
            let url = env.new_string(url)?;
            let scheme = env.new_string(scheme)?;
            let args = [
                JValue::Object(&url).as_jni(),
                JValue::Object(&scheme).as_jni(),
            ];
            // SAFETY: the method ID matches `(Ljava/lang/String;Ljava/lang/String;)Z`.
            let opened = unsafe {
                env.call_method_unchecked(&*self.activity, self.open_url, BOOLEAN, &args)
            }?;
            opened.z()
        })
        .unwrap_or(false)
    }

    /// Kotlin's `Metrics` answer for a control: its fitting size in dp, packed as two 1/64 dp
    /// integers (width high, height low). Kotlin only reads `props`, during the call.
    pub(crate) fn measure(&self, kind: u16, props: &[u8]) -> Option<(f32, f32)> {
        with_env("measureControl", |env| {
            let buffer = if props.is_empty() {
                None
            } else {
                // SAFETY: `props` outlives the call, and the Kotlin callee only reads the buffer
                // within it and keeps no reference to it.
                Some(unsafe { env.new_direct_byte_buffer(props.as_ptr().cast_mut(), props.len()) }?)
            };
            let null = JObject::null();
            let buffer: &JObject<'_> = buffer.as_deref().unwrap_or(&null);
            let args = [
                JValue::Int(i32::from(kind)).as_jni(),
                JValue::Object(buffer).as_jni(),
            ];
            // SAFETY: the method ID matches `(ILjava/nio/ByteBuffer;)J`, and `args` are an int
            // and a (possibly null) ByteBuffer.
            let packed = unsafe {
                env.call_method_unchecked(&*self.activity, self.measure_control, LONG, &args)
            }?
            .j()?;
            Ok(unpack_size(packed))
        })
        .flatten()
    }

    fn call_void(&self, method: JMethodID, args: &[jvalue]) {
        with_env("activity callback", |env| {
            // SAFETY: every caller passes a method ID resolved from this activity's class whose
            // signature returns void and takes exactly `args`.
            unsafe { env.call_method_unchecked(&*self.activity, method, VOID, args) }?;
            Ok(())
        });
    }
}

/// Runs `f` with the UI thread's JNI environment in a fresh local frame. A failure (a Java
/// exception included) is logged and cleared, and yields `None`.
pub(crate) fn with_env<T>(what: &str, f: impl FnOnce(&mut Env<'_>) -> JniResult<T>) -> Option<T> {
    let vm = match JavaVM::singleton() {
        Ok(vm) => vm,
        Err(error) => {
            log::error!("{what}: no Java VM: {error}");
            return None;
        }
    };
    let result = vm.attach_current_thread(|env| -> JniResult<Option<T>> {
        match f(env) {
            Ok(value) => Ok(Some(value)),
            Err(error) => {
                if env.exception_check() {
                    env.exception_describe();
                    env.exception_clear();
                }
                log::error!("{what} failed: {error}");
                Ok(None)
            }
        }
    });
    match result {
        Ok(value) => value,
        Err(error) => {
            log::error!("{what}: {error}");
            None
        }
    }
}

/// Two 1/64 dp integers, width in the high word; a negative word means Kotlin could not measure.
fn unpack_size(packed: i64) -> Option<(f32, f32)> {
    let width = (packed >> 32) as i32;
    let height = packed as i32;
    (width >= 0 && height >= 0).then(|| (width as f32 / 64., height as f32 / 64.))
}
