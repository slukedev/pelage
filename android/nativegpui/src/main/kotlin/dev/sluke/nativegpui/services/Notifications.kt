package dev.sluke.nativegpui.services

import android.Manifest
import android.app.Activity
import android.app.PendingIntent
import android.content.Context
import android.content.pm.PackageManager
import android.os.Build
import android.util.Log
import androidx.core.app.NotificationChannelCompat
import androidx.core.app.NotificationCompat
import androidx.core.app.NotificationManagerCompat
import androidx.core.content.ContextCompat
import dev.sluke.nativegpui.R
import java.io.File
import java.io.IOException

/**
 * Notifications in one default channel, named after the app and created on first use. Each
 * notification is tagged with its id and shares one int id, so a repost replaces it and a
 * withdraw finds it. The small icon is the drawable `ic_stat_notify`: the library's plain one
 * unless the app declares its own of that name (a white, transparent-background glyph, as
 * Android draws status bar icons as masks).
 */
internal object Notifications {
    const val CHANNEL = "nativegpui.default"
    private const val ID = 0x4e47
    private const val ASKED = "native-gpui-notifications-asked"
    private const val TAG = "nativegpui"

    @Volatile private var channelReady = false

    class Content(
        val tag: String,
        val title: String,
        val body: String,
        val subtitle: String?,
        val thread: String?,
        val sound: Boolean,
    )

    /** Whether the app holds `POST_NOTIFICATIONS`; before Android 13 there is none to hold. */
    fun granted(ctx: Context): Boolean =
        Build.VERSION.SDK_INT < Build.VERSION_CODES.TIRAMISU ||
            ContextCompat.checkSelfPermission(ctx, Manifest.permission.POST_NOTIFICATIONS) ==
            PackageManager.PERMISSION_GRANTED

    @Volatile private var declaredCache: Boolean? = null

    /**
     * Whether the merged manifest still asks for `POST_NOTIFICATIONS` (an app may remove it).
     * Asked once: the manifest does not change while the app runs.
     */
    fun declared(ctx: Context): Boolean {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.TIRAMISU) return true
        declaredCache?.let { return it }
        val declared = try {
            val info = ctx.packageManager.getPackageInfo(
                ctx.packageName,
                PackageManager.PackageInfoFlags.of(PackageManager.GET_PERMISSIONS.toLong()),
            )
            info.requestedPermissions?.contains(Manifest.permission.POST_NOTIFICATIONS) == true
        } catch (_: PackageManager.NameNotFoundException) {
            false
        }
        declaredCache = declared
        return declared
    }

    /**
     * The permission as `native_gpui` names it. Not held and never asked, or asked once and
     * Android would ask again: [AppServices.NOT_DETERMINED]. Held, but notifications or the
     * channel turned off in Settings: [AppServices.DENIED].
     */
    fun state(ctx: Context, activity: Activity?): Int {
        if (!granted(ctx)) {
            if (!declared(ctx)) return AppServices.NOT_DECLARED
            val again = activity?.shouldShowRequestPermissionRationale(Manifest.permission.POST_NOTIFICATIONS) == true
            return if (!asked(ctx) || again) AppServices.NOT_DETERMINED else AppServices.DENIED
        }
        val manager = NotificationManagerCompat.from(ctx)
        if (!manager.areNotificationsEnabled()) return AppServices.DENIED
        val channel = manager.getNotificationChannelCompat(CHANNEL)
        if (channel != null && channel.importance == NotificationManagerCompat.IMPORTANCE_NONE) return AppServices.DENIED
        return AppServices.OK
    }

    /** Remembers, outside backups, that the app has asked. */
    fun markAsked(ctx: Context) {
        try {
            File(ctx.noBackupFilesDir, ASKED).createNewFile()
        } catch (_: IOException) {
        }
    }

    private fun asked(ctx: Context): Boolean = File(ctx.noBackupFilesDir, ASKED).exists()

    fun post(ctx: Context, content: Content): Int {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU &&
            ContextCompat.checkSelfPermission(ctx, Manifest.permission.POST_NOTIFICATIONS) !=
            PackageManager.PERMISSION_GRANTED
        ) {
            return AppServices.DENIED
        }
        val manager = NotificationManagerCompat.from(ctx)
        if (!manager.areNotificationsEnabled()) return AppServices.DENIED
        ensureChannel(ctx, manager)
        if (manager.getNotificationChannelCompat(CHANNEL)?.importance == NotificationManagerCompat.IMPORTANCE_NONE) {
            return AppServices.DENIED
        }
        val builder = NotificationCompat.Builder(ctx, CHANNEL)
            .setSmallIcon(R.drawable.ic_stat_notify)
            .setContentTitle(content.title)
            .setAutoCancel(true)
        if (content.body.isNotEmpty()) {
            builder.setContentText(content.body).setStyle(NotificationCompat.BigTextStyle().bigText(content.body))
        }
        content.subtitle?.let { builder.setSubText(it) }
        content.thread?.let { builder.setGroup(it) }
        if (!content.sound) builder.setSilent(true)
        launchIntent(ctx)?.let { builder.setContentIntent(it) }
        return try {
            manager.notify(content.tag, ID, builder.build())
            AppServices.OK
        } catch (_: SecurityException) {
            AppServices.DENIED
        } catch (error: RuntimeException) {
            Log.w(TAG, "notify: ${error.javaClass.simpleName}")
            AppServices.FAILED
        }
    }

    fun cancel(ctx: Context, tag: String): Int {
        NotificationManagerCompat.from(ctx).cancel(tag, ID)
        return AppServices.OK
    }

    private fun ensureChannel(ctx: Context, manager: NotificationManagerCompat) {
        if (channelReady) return
        val name = ctx.applicationInfo.loadLabel(ctx.packageManager).toString().ifBlank { ctx.packageName }
        manager.createNotificationChannel(
            NotificationChannelCompat.Builder(CHANNEL, NotificationManagerCompat.IMPORTANCE_DEFAULT)
                .setName(name)
                .build(),
        )
        channelReady = true
    }

    /** Opens the app's launcher activity, which brings its task forward. */
    private fun launchIntent(ctx: Context): PendingIntent? {
        val intent = ctx.packageManager.getLaunchIntentForPackage(ctx.packageName) ?: return null
        return PendingIntent.getActivity(
            ctx,
            0,
            intent,
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
        )
    }
}
