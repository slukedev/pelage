package dev.sluke.pelage.services

import android.app.Application
import android.content.ClipData
import android.content.ClipboardManager
import android.content.pm.PackageInfo
import android.content.pm.PackageManager
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.os.PersistableBundle
import android.os.UserManager
import android.provider.Settings
import android.util.Log
import android.view.WindowManager
import androidx.activity.ComponentActivity
import androidx.activity.result.ActivityResultLauncher
import androidx.activity.result.contract.ActivityResultContracts
import androidx.annotation.Keep
import androidx.annotation.MainThread
import androidx.lifecycle.DefaultLifecycleObserver
import androidx.lifecycle.LifecycleOwner
import java.io.File
import java.util.Locale

/**
 * What `pelage::system` asks of Android (`app_services.rs`). Rust calls the `@Keep`
 * methods by name, the UI ones on the UI thread and the blocking ones (Keystore, files, the
 * notification service) on its background threads. Each answers a status code; the codes are
 * the numbers `app_services_plan.rs` declares.
 *
 * [PelageActivity][dev.sluke.pelage.PelageActivity] attaches each activity in its
 * `onCreate`, before it starts, so its permission launcher is registered in time. This object
 * holds the application context and the attached activities; Rust holds neither.
 */
@Keep
object AppServices {
    const val OK = 0
    const val DENIED = 1
    const val NOT_DETERMINED = 2
    const val NO_ACTIVITY = 3
    const val BUSY = 4
    const val NOT_DECLARED = 5
    const val FAILED = 6
    const val NOT_FOUND = 7
    const val NO_KEYSTORE = 8
    const val NOT_ATTACHED = 9
    const val NO_APP = 10
    const val LOCKED = 11
    const val PENDING = -1

    private const val TAG = "pelage"

    // ClipDescription.EXTRA_IS_SENSITIVE, which needs API 33 to name.
    private const val EXTRA_IS_SENSITIVE = "android.content.extra.IS_SENSITIVE"

    /** Joins the fields of a text answer; none of them holds it. */
    private const val SEPARATOR = '\u001f'

    private class Attached(val activity: ComponentActivity, val permission: ActivityResultLauncher<String>)

    /** The application, which lives as long as the process. */
    @Volatile private var context: Application? = null

    /** The most recently resumed activity. Read from any thread, written on the UI thread. */
    @Volatile private var current: Attached? = null

    // UI thread only.
    private val attached = mutableListOf<Attached>()
    private val awake = AwakeCount()
    private val pending = PendingPermission<Attached>()

    private val main by lazy { Handler(Looper.getMainLooper()) }

    /** Registers [activity]'s permission launcher and follows its lifecycle. Call in `onCreate`. */
    @MainThread
    fun attach(activity: ComponentActivity) {
        if (context == null) sweepShares(activity.application)
        context = activity.application
        val launcher = activity.registerForActivityResult(ActivityResultContracts.RequestPermission()) { granted ->
            permissionAnswered(granted)
        }
        val entry = Attached(activity, launcher)
        attached += entry
        current = entry
        pending.attached(entry)
        if (awake.held) keepScreenOn(activity, true)
        activity.lifecycle.addObserver(object : DefaultLifecycleObserver {
            override fun onResume(owner: LifecycleOwner) {
                current = entry
                if (awake.held) keepScreenOn(activity, true)
            }

            override fun onDestroy(owner: LifecycleOwner) {
                attached -= entry
                if (current === entry) current = attached.lastOrNull()
                answer(pending.destroyed(entry, activity.isChangingConfigurations), NO_ACTIVITY)
            }
        })
    }

    /** Removes shares left from an earlier run, off the UI thread. */
    private fun sweepShares(app: Application) {
        val root = File(app.cacheDir, ShareSheet.FOLDER)
        Thread({ ShareSheet.sweep(root, System.currentTimeMillis()) }, "pelage-share-sweep").start()
    }

    /** Package name, label, version name and long version code. Any thread. */
    @JvmStatic
    @Keep
    fun appInfo(): String? {
        val ctx = context ?: return null
        return try {
            val manager = ctx.packageManager
            val info = packageInfo(manager, ctx.packageName)
            val label = ctx.applicationInfo.loadLabel(manager).toString()
            fields(ctx.packageName, label, info.versionName.orEmpty(), info.longVersionCode.toString())
        } catch (error: Exception) {
            Log.w(TAG, "appInfo: ${error.javaClass.simpleName}")
            null
        }
    }

    private fun packageInfo(manager: PackageManager, name: String): PackageInfo =
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            manager.getPackageInfo(name, PackageManager.PackageInfoFlags.of(0))
        } else {
            @Suppress("DEPRECATION")
            manager.getPackageInfo(name, 0)
        }

    /**
     * `Build.VERSION.RELEASE`, the default locale, `1` on a tablet, and the device's name: the
     * one the user set in Settings ▸ About phone, else the model. Any thread.
     */
    @JvmStatic
    @Keep
    fun systemInfo(): String {
        val resources = current?.activity?.resources ?: context?.resources
        val smallest = resources?.configuration?.smallestScreenWidthDp ?: 0
        val tablet = if (smallest >= TABLET_DP) "1" else "0"
        val named = context?.contentResolver?.let {
            Settings.Global.getString(it, Settings.Global.DEVICE_NAME)
        }
        val name = named?.takeIf { it.isNotBlank() } ?: Build.MODEL.orEmpty()
        return fields(Build.VERSION.RELEASE.orEmpty(), Locale.getDefault().toLanguageTag(), tablet, name)
    }

    /** `getFilesDir`, `getCacheDir` and `getNoBackupFilesDir`. Any thread. */
    @JvmStatic
    @Keep
    fun directories(): String? {
        val ctx = context ?: return null
        return fields(ctx.filesDir.absolutePath, ctx.cacheDir.absolutePath, ctx.noBackupFilesDir.absolutePath)
    }

    /** Whether notifications may be posted, without asking. Off the UI thread. */
    @JvmStatic
    @Keep
    fun notificationPermission(): Int {
        val ctx = context ?: return NOT_ATTACHED
        return Notifications.state(ctx, current?.activity)
    }

    /**
     * Asks for `POST_NOTIFICATIONS` on Android 13 and later and answers [PENDING]; the answer
     * then comes through [nativeAnswer] with [request]. When there is nothing to ask, answers
     * the state at once. UI thread.
     */
    @JvmStatic
    @Keep
    fun requestNotificationPermission(request: Long): Int {
        val ctx = context ?: return NOT_ATTACHED
        if (!onMain()) return FAILED
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.TIRAMISU) return Notifications.state(ctx, current?.activity)
        val granted = Notifications.granted(ctx)
        val step = NotificationRules.request(
            granted = granted,
            declared = granted || Notifications.declared(ctx),
            hasActivity = current != null,
            busy = pending.waiting,
        )
        val entry = current
        return when (step) {
            NotificationRules.Request.ANSWER_STATE -> Notifications.state(ctx, entry?.activity)
            NotificationRules.Request.NOT_DECLARED -> NOT_DECLARED
            NotificationRules.Request.NO_ACTIVITY -> NO_ACTIVITY
            NotificationRules.Request.BUSY -> BUSY
            NotificationRules.Request.LAUNCH -> try {
                Notifications.markAsked(ctx)
                checkNotNull(entry).permission.launch(android.Manifest.permission.POST_NOTIFICATIONS)
                pending.start(request, entry)
                PENDING
            } catch (error: Exception) {
                Log.w(TAG, "requestNotificationPermission: ${error.javaClass.simpleName}")
                FAILED
            }
        }
    }

    private fun permissionAnswered(granted: Boolean) {
        val ctx = context
        answer(pending.answered(), if (granted && ctx != null) Notifications.state(ctx, current?.activity) else DENIED)
    }

    /** Answers [request] in Rust; 0 is no request. */
    private fun answer(request: Long, status: Int) {
        if (request == 0L) return
        try {
            nativeAnswer(request, status)
        } catch (error: UnsatisfiedLinkError) {
            Log.e(TAG, "nativeAnswer is not registered", error)
        }
    }

    /** Posts a notification tagged [tag], with [actions] as [Notifications.actions] reads them. Off the UI thread. */
    @JvmStatic
    @Keep
    fun notify(
        tag: String,
        title: String,
        body: String,
        subtitle: String?,
        thread: String?,
        sound: Boolean,
        actions: String?,
    ): Int {
        val ctx = context ?: return NOT_ATTACHED
        val content = Notifications.Content(tag, title, body, subtitle, thread, sound, Notifications.actions(actions))
        return Notifications.post(ctx, content)
    }

    /** Removes every notification the app has posted. Off the UI thread. */
    @JvmStatic
    @Keep
    fun withdrawAll(): Int {
        val ctx = context ?: return NOT_ATTACHED
        return Notifications.cancelAll(ctx)
    }

    /** Opens the app's notification settings. UI thread. */
    @JvmStatic
    @Keep
    fun openNotificationSettings(): Int {
        if (context == null) return NOT_ATTACHED
        if (!onMain()) return FAILED
        val activity = current?.activity ?: return NO_ACTIVITY
        return Notifications.openSettings(activity)
    }

    /**
     * What opened the app before Rust listened, in groups of four (kind, then three fields),
     * and from now on each through [nativeActivation]. UI thread.
     */
    @JvmStatic
    @Keep
    fun listenActivations(): Array<String?> = Activations.listen()

    /** Removes the notification tagged [tag], if it is there. Off the UI thread. */
    @JvmStatic
    @Keep
    fun withdraw(tag: String): Int {
        val ctx = context ?: return NOT_ATTACHED
        return Notifications.cancel(ctx, tag)
    }

    /**
     * The system's share sheet for [text] and [files], one path per line, each staged by Rust
     * in the folder [ShareFileProvider] serves. UI thread.
     */
    @JvmStatic
    @Keep
    fun share(text: String?, files: String?): Int {
        if (context == null) return NOT_ATTACHED
        if (!onMain()) return FAILED
        val activity = current?.activity ?: return NO_ACTIVITY
        return ShareSheet.share(activity, text, files?.split('\n')?.filter { it.isNotEmpty() }.orEmpty())
    }

    /**
     * Copies [text] as plain text. A sensitive copy carries `ClipDescription.EXTRA_IS_SENSITIVE`,
     * so Android 13 and later hide it in the copy confirmation and the keyboard's suggestions;
     * earlier releases ignore the key. Any thread.
     */
    @JvmStatic
    @Keep
    fun writeClipboard(text: String, sensitive: Boolean): Int {
        val ctx = context ?: return NOT_ATTACHED
        val clipboard = ctx.getSystemService(ClipboardManager::class.java) ?: return FAILED
        val clip = ClipData.newPlainText("", text)
        if (sensitive) {
            clip.description.extras = PersistableBundle().apply {
                putBoolean(EXTRA_IS_SENSITIVE, true)
            }
        }
        return try {
            clipboard.setPrimaryClip(clip)
            OK
        } catch (error: RuntimeException) {
            // Not described: the message could quote the clip.
            Log.w(TAG, "writeClipboard failed")
            FAILED
        }
    }

    /** One more keep-awake guard: the screen stays on while any is held. UI thread. */
    @JvmStatic
    @Keep
    fun acquireAwake(): Int {
        if (!onMain()) return FAILED
        if (awake.acquire()) attached.forEach { keepScreenOn(it.activity, true) }
        return OK
    }

    /** One guard fewer; the last lets the screen sleep. Posted to the UI thread when called off it. */
    @JvmStatic
    @Keep
    fun releaseAwake(): Int {
        if (!onMain()) {
            main.post { releaseAwake() }
            return OK
        }
        if (awake.release()) attached.forEach { keepScreenOn(it.activity, false) }
        return OK
    }

    private fun keepScreenOn(activity: ComponentActivity, on: Boolean) {
        val flag = WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON
        if (on) activity.window.addFlags(flag) else activity.window.clearFlags(flag)
    }

    /** Encrypts [secret] into the store and zeroes it. Off the UI thread. */
    @JvmStatic
    @Keep
    fun secureSave(service: String, account: String, secret: ByteArray): Int {
        try {
            if (onMain()) return FAILED
            if (!userUnlocked()) return LOCKED
            val store = secureStore() ?: return NOT_ATTACHED
            return store.save(service, account, secret)
        } finally {
            secret.fill(0)
        }
    }

    /** A status byte, then the secret when the status is [OK]. Off the UI thread. */
    @JvmStatic
    @Keep
    fun secureLoad(service: String, account: String): ByteArray {
        if (onMain()) return byteArrayOf(FAILED.toByte())
        if (!userUnlocked()) return byteArrayOf(LOCKED.toByte())
        val store = secureStore() ?: return byteArrayOf(NOT_ATTACHED.toByte())
        return store.load(service, account)
    }

    /** [OK] when an item was deleted, [NOT_FOUND] when there was none. Off the UI thread. */
    @JvmStatic
    @Keep
    fun secureDelete(service: String, account: String): Int {
        if (onMain()) return FAILED
        if (!userUnlocked()) return LOCKED
        val store = secureStore() ?: return NOT_ATTACHED
        return store.delete(service, account)
    }

    /**
     * Whether credential-encrypted storage is open: false from boot until the user first
     * unlocks, when the store's folder and Keystore key cannot be reached.
     */
    private fun userUnlocked(): Boolean {
        val ctx = context ?: return true
        return ctx.getSystemService(UserManager::class.java)?.isUserUnlocked ?: true
    }

    private fun secureStore(): SecureStore? {
        val ctx = context ?: return null
        return SecureStore(File(ctx.noBackupFilesDir, SecureStore.FOLDER), KeystoreKeys)
    }

    private var network: NetworkWatch? = null

    /** Reports the default network through [nativeNetwork] until [unwatchNetwork]. UI thread. */
    @JvmStatic
    @Keep
    fun watchNetwork(): Int {
        val ctx = context ?: return NOT_ATTACHED
        if (!onMain()) return FAILED
        if (network != null) return OK
        val watch = NetworkWatch(ctx) { reachability, expensive, constrained ->
            try {
                nativeNetwork(reachability, expensive, constrained)
            } catch (error: UnsatisfiedLinkError) {
                Log.e(TAG, "nativeNetwork is not registered", error)
            }
        }
        if (!watch.start()) return FAILED
        network = watch
        return OK
    }

    /** UI thread. */
    @JvmStatic
    @Keep
    fun unwatchNetwork(): Int {
        if (!onMain()) return FAILED
        network?.stop()
        network = null
        return OK
    }

    /** Rust's refresh handler is set: runs reach it from now on. Any thread. */
    @JvmStatic
    @Keep
    fun refreshReady(): Int {
        BackgroundRefresh.ready = true
        return OK
    }

    /** Periodic work named [name] about every [minutes]. Off the UI thread. */
    @JvmStatic
    @Keep
    fun scheduleRefresh(name: String, minutes: Long, needsNetwork: Boolean): Int {
        val ctx = context ?: return NOT_ATTACHED
        return try {
            BackgroundRefresh.schedule(ctx, name, minutes, needsNetwork)
            OK
        } catch (error: Exception) {
            Log.w(TAG, "scheduleRefresh: ${error.javaClass.simpleName}")
            FAILED
        }
    }

    /** Off the UI thread. */
    @JvmStatic
    @Keep
    fun cancelRefresh(name: String): Int {
        val ctx = context ?: return NOT_ATTACHED
        return try {
            BackgroundRefresh.cancel(ctx, name)
            OK
        } catch (error: Exception) {
            Log.w(TAG, "cancelRefresh: ${error.javaClass.simpleName}")
            FAILED
        }
    }

    /** Rust finished run [run]. Any thread. */
    @JvmStatic
    @Keep
    fun finishRefresh(run: Long, success: Boolean): Int {
        BackgroundRefresh.finished(run, success)
        return OK
    }

    /** The default network changed; registered by Rust when it loads this class. */
    @JvmStatic
    external fun nativeNetwork(reachability: Int, expensive: Boolean, constrained: Boolean)

    /** Starts background run [run] in Rust, on the UI thread; registered by Rust. */
    @JvmStatic
    external fun nativeBackgroundRefresh(run: Long)

    /** Android stopped run [run] early; registered by Rust. */
    @JvmStatic
    external fun nativeBackgroundExpired(run: Long)

    /** Completes request [request] in Rust; registered by Rust when it loads this class. */
    @JvmStatic
    external fun nativeAnswer(request: Long, status: Int)

    /**
     * Hands Rust one activation: a notification's tag, action and reply, or a link in [first].
     * Registered by Rust when it loads this class.
     */
    @JvmStatic
    external fun nativeActivation(kind: Int, first: String?, second: String?, third: String?)

    private fun onMain(): Boolean = Looper.myLooper() == Looper.getMainLooper()

    private fun fields(vararg values: String): String =
        values.joinToString(SEPARATOR.toString()) { it.replace(SEPARATOR, ' ') }

    private const val TABLET_DP = 600
}

/** Keep-awake guards: the screen flag goes on with the first and off with the last. */
internal class AwakeCount {
    private var count = 0

    val held: Boolean get() = count > 0

    /** Whether this was the first guard. */
    fun acquire(): Boolean {
        count += 1
        return count == 1
    }

    /** Whether this was the last guard. A release with none held changes nothing. */
    fun release(): Boolean {
        if (count == 0) return false
        count -= 1
        return count == 0
    }
}
