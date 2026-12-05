package dev.sluke.nativegpui.services

import android.Manifest
import android.app.Activity
import android.app.Notification
import android.app.NotificationManager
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
 * withdraw finds it. Notifications of one thread form a group with a silent summary, tagged
 * with the thread under its own int id, as Android asks of a group; a withdraw that leaves a
 * summary alone removes it too. The small icon is the drawable `ic_stat_notify`: the library's plain one
 * unless the app declares its own of that name (a white, transparent-background glyph, as
 * Android draws status bar icons as masks).
 */
internal object Notifications {
    const val CHANNEL = "nativegpui.default"
    private const val ID = 0x4e47
    private const val SUMMARY_ID = ID + 1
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

    /** The permission as `native_gpui` names it; see [NotificationRules.state]. */
    fun state(ctx: Context, activity: Activity?): Int = NotificationRules.state(facts(ctx, activity))

    private fun facts(ctx: Context, activity: Activity?): NotificationFacts {
        val granted = granted(ctx)
        val manager = NotificationManagerCompat.from(ctx)
        return NotificationFacts(
            granted = granted,
            declared = granted || declared(ctx),
            asked = asked(ctx),
            wouldAskAgain = Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU &&
                activity?.shouldShowRequestPermissionRationale(Manifest.permission.POST_NOTIFICATIONS) == true,
            appEnabled = manager.areNotificationsEnabled(),
            channelEnabled =
                manager.getNotificationChannelCompat(CHANNEL)?.importance != NotificationManagerCompat.IMPORTANCE_NONE,
        )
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
        val manager = NotificationManagerCompat.from(ctx)
        ensureChannel(ctx, manager)
        val status = NotificationRules.post(facts(ctx, null))
        if (status != AppServices.OK) return status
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
            content.thread?.let { manager.notify(it, SUMMARY_ID, summary(ctx, it)) }
            AppServices.OK
        } catch (_: SecurityException) {
            AppServices.DENIED
        } catch (error: RuntimeException) {
            Log.w(TAG, "notify: ${error.javaClass.simpleName}")
            AppServices.FAILED
        }
    }

    fun cancel(ctx: Context, tag: String): Int {
        val manager = NotificationManagerCompat.from(ctx)
        manager.cancel(tag, ID)
        val active = ctx.getSystemService(NotificationManager::class.java)?.activeNotifications.orEmpty()
            .map { Posted(it.tag, it.id == SUMMARY_ID, it.notification.group) }
        // The cancel is still queued, so the withdrawn notification may yet be listed.
        orphanSummaries(active.filterNot { !it.summary && it.tag == tag }).forEach { manager.cancel(it, SUMMARY_ID) }
        return AppServices.OK
    }

    /** One of the app's posted notifications: a thread's summary, or one in [group]. */
    class Posted(val tag: String?, val summary: Boolean, val group: String?)

    /** The tags of the summaries in [posted] whose thread has no notification left. */
    fun orphanSummaries(posted: List<Posted>): List<String> {
        val threads = posted.filter { !it.summary }.mapNotNull { it.group }.toSet()
        return posted.filter { it.summary }.mapNotNull { it.tag }.filter { it !in threads }
    }

    /** A thread's summary: silent, so only its notifications alert. */
    private fun summary(ctx: Context, thread: String): Notification {
        val builder = NotificationCompat.Builder(ctx, CHANNEL)
            .setSmallIcon(R.drawable.ic_stat_notify)
            .setGroup(thread)
            .setGroupSummary(true)
            .setGroupAlertBehavior(NotificationCompat.GROUP_ALERT_CHILDREN)
            .setSilent(true)
            .setAutoCancel(true)
        launchIntent(ctx)?.let { builder.setContentIntent(it) }
        return builder.build()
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
