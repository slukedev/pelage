package dev.sluke.pelage.services

import android.content.Context
import android.content.Intent
import android.util.Log
import androidx.core.app.RemoteInput
import java.io.File
import java.io.IOException
import java.security.MessageDigest
import java.security.SecureRandom

/**
 * What opened the app: a tap on one of its notifications or their buttons, or a link from
 * another app (`ACTION_VIEW`). [PelageActivity][dev.sluke.pelage.PelageActivity]
 * hands each intent here, in `onCreate` and `onNewIntent`. Until Rust listens they wait in a
 * queue; after that each goes to Rust as it comes, through `nativeActivation`, which Rust
 * registers when it loads [AppServices].
 *
 * The activity is exported, so any app can start it with any extras: a notification's intent
 * counts only when it carries this install's key, a random value kept outside backups that
 * only the app's own pending intents hold. Rust checks every field again.
 */
internal object Activations {
    const val NOTIFICATION = 1
    const val LINK = 2

    /** The extras of a notification's intent. */
    const val EXTRA_TAG = "dev.sluke.pelage.notification.tag"
    const val EXTRA_ACTION = "dev.sluke.pelage.notification.action"
    const val EXTRA_KEY = "dev.sluke.pelage.notification.key"
    const val REPLY = "dev.sluke.pelage.notification.reply"

    private const val KEY_FILE = "pelage-activation-key"
    private const val TAG = "pelage"

    private val queue = ActivationQueue()
    @Volatile private var key: String? = null

    /** Reads what [intent] reports, if it is one of the app's notifications or a link. UI thread. */
    fun route(ctx: Context, intent: Intent?) {
        intent ?: return
        val activation = notification(ctx, intent) ?: link(intent) ?: return
        if (queue.offer(activation)) deliver(activation)
    }

    private fun notification(ctx: Context, intent: Intent): Array<String?>? {
        val tag = intent.getStringExtra(EXTRA_TAG) ?: return null
        val given = intent.getStringExtra(EXTRA_KEY) ?: return null
        if (!ActivationRules.sameKey(given, key(ctx))) {
            Log.w(TAG, "a notification intent without the app's key was ignored")
            return null
        }
        val action = intent.getStringExtra(EXTRA_ACTION)
        val reply = if (action == null) {
            null
        } else {
            RemoteInput.getResultsFromIntent(intent)?.getCharSequence(REPLY)?.toString()
        }
        // A reply leaves the notification's spinner turning until it is updated or removed.
        if (reply != null) Notifications.cancel(ctx, tag)
        return arrayOf(NOTIFICATION.toString(), tag, action, reply)
    }

    private fun link(intent: Intent): Array<String?>? {
        if (intent.action != Intent.ACTION_VIEW) return null
        val url = intent.dataString ?: return null
        if (!ActivationRules.linkScheme(intent.data?.scheme)) return null
        return arrayOf(LINK.toString(), url, null, null)
    }

    /** Starts delivery: what waited, flattened in groups of four, and from now on each at once. */
    fun listen(): Array<String?> = queue.listen()

    private fun deliver(activation: Array<String?>) {
        try {
            AppServices.nativeActivation(activation[0]!!.toInt(), activation[1], activation[2], activation[3])
        } catch (error: UnsatisfiedLinkError) {
            Log.e(TAG, "nativeActivation is not registered", error)
        }
    }

    /** This install's key, made on first use. Any thread. */
    fun key(ctx: Context): String {
        key?.let { return it }
        synchronized(this) {
            key?.let { return it }
            val file = File(ctx.noBackupFilesDir, KEY_FILE)
            val made = try {
                file.readText().trim().takeIf { ActivationRules.validKey(it) }
            } catch (_: IOException) {
                null
            } ?: ActivationRules.newKey(SecureRandom()).also {
                try {
                    file.writeText(it)
                } catch (_: IOException) {
                    // Kept for this run: taps on notifications from earlier runs are ignored.
                }
            }
            key = made
            return made
        }
    }
}

/**
 * Activations until Rust listens, then none: once it listens, each goes to Rust as it comes.
 * Holds the [LIMIT] latest.
 */
internal class ActivationQueue {
    private val waiting = ArrayDeque<Array<String?>>()
    private var listening = false

    /** Queues [activation] and answers false, or answers true when it should go to Rust now. */
    @Synchronized
    fun offer(activation: Array<String?>): Boolean {
        if (listening) return true
        if (waiting.size == LIMIT) waiting.removeFirst()
        waiting.addLast(activation)
        return false
    }

    @Synchronized
    fun listen(): Array<String?> {
        listening = true
        val all = waiting.flatMap { it.asList() }.toTypedArray()
        waiting.clear()
        return all
    }

    companion object {
        const val LIMIT = 64
    }
}

/** The decisions [Activations] makes, without Android, so tests run on the JVM. */
internal object ActivationRules {
    /** Schemes never taken from another app: they reach into files or other apps' components. */
    private val REFUSED = setOf("content", "file", "intent", "android-app", "javascript", "data")

    fun linkScheme(scheme: String?): Boolean = scheme != null && scheme.isNotEmpty() && scheme.lowercase() !in REFUSED

    fun sameKey(given: String, key: String): Boolean =
        MessageDigest.isEqual(given.toByteArray(), key.toByteArray())

    fun validKey(text: String): Boolean = text.length == 32 && text.all { it in '0'..'9' || it in 'a'..'f' }

    fun newKey(random: SecureRandom): String {
        val bytes = ByteArray(16)
        random.nextBytes(bytes)
        return bytes.joinToString("") { "%02x".format(it) }
    }
}
