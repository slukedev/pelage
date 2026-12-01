package dev.sluke.nativegpui.dialogs

import android.content.ActivityNotFoundException
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.provider.OpenableColumns
import android.system.ErrnoException
import android.system.Os
import android.system.OsConstants
import android.util.Log
import android.webkit.MimeTypeMap
import androidx.activity.ComponentActivity
import androidx.activity.result.contract.ActivityResultContract
import androidx.activity.result.contract.ActivityResultContracts
import androidx.lifecycle.lifecycleScope
import java.io.File
import java.io.FileInputStream
import java.util.UUID
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/**
 * The Storage Access Framework pickers, registered with the activity's result registry. Each
 * picked document is opened through `ContentResolver` and its descriptor detached for Rust
 * (`fd:<n>`); a document with no seekable descriptor is copied into `cache/picked/` first
 * (`file:<path>`). No path another app chose ever reaches Rust, and no storage permission is
 * needed. Opening and copying run off the UI thread.
 */
class Pickers(private val activity: ComponentActivity) {
    private var waiting: ((List<String>) -> Unit)? = null

    private val openOne = activity.registerForActivityResult(ActivityResultContracts.OpenDocument()) { uri ->
        deliver(listOfNotNull(uri), "r")
    }

    private val openMany =
        activity.registerForActivityResult(ActivityResultContracts.OpenMultipleDocuments()) { uris ->
            deliver(uris, "r")
        }

    private val create = activity.registerForActivityResult(CreateTyped()) { uri ->
        deliver(listOfNotNull(uri), "rwt")
    }

    init {
        // Copies from an earlier run are no one's any more.
        activity.lifecycleScope.launch(Dispatchers.IO) { File(activity.cacheDir, PICKED).deleteRecursively() }
    }

    /** Opens one or many documents of [types] (MIME types and `ext:` extensions). */
    fun open(multiple: Boolean, types: List<String>, done: (List<String>) -> Unit) {
        val mimes = mimeTypes(types).toTypedArray()
        launch(done) { if (multiple) openMany.launch(mimes) else openOne.launch(mimes) }
    }

    /** Creates a document named [name] (already sanitized by Rust) of the first of [types]. */
    fun save(name: String, types: List<String>, done: (List<String>) -> Unit) {
        val mime = mimeTypes(types).firstOrNull { !it.contains('*') }
            ?: mimeOf(name.substringAfterLast('.', ""))
            ?: "application/octet-stream"
        launch(done) { create.launch(mime to name) }
    }

    private fun launch(done: (List<String>) -> Unit, start: () -> Unit) {
        // A newer request wins; the older one ends empty, as a cancel.
        waiting?.invoke(emptyList())
        waiting = done
        try {
            start()
        } catch (_: ActivityNotFoundException) {
            waiting = null
            done(listOf("unavailable:no documents app"))
        }
    }

    private fun deliver(uris: List<Uri>, mode: String) {
        val done = waiting ?: return
        waiting = null
        if (uris.isEmpty()) {
            done(emptyList())
            return
        }
        activity.lifecycleScope.launch {
            val picks = withContext(Dispatchers.IO) { uris.mapNotNull { open(it, mode) } }
            done(picks)
        }
    }

    /** The document as a descriptor Rust can take over, or a private copy when it cannot seek. */
    private fun open(uri: Uri, mode: String): String? {
        if (uri.scheme != "content") return null
        val resolver = activity.contentResolver
        return try {
            val descriptor = resolver.openFileDescriptor(uri, mode) ?: return null
            if (seekable(descriptor.fileDescriptor) || mode != "r") {
                "fd:${descriptor.detachFd()}"
            } else {
                descriptor.use { copy(uri, FileInputStream(it.fileDescriptor)) }
            }
        } catch (error: Exception) {
            Log.w(TAG, "a picked document could not be opened: ${error.javaClass.simpleName}")
            null
        }
    }

    private fun seekable(descriptor: java.io.FileDescriptor): Boolean =
        try {
            Os.lseek(descriptor, 0, OsConstants.SEEK_CUR)
            true
        } catch (_: ErrnoException) {
            false
        }

    private fun copy(uri: Uri, input: FileInputStream): String? {
        val dir = File(File(activity.cacheDir, PICKED), UUID.randomUUID().toString())
        if (!dir.mkdirs()) return null
        val file = File(dir, safeName(displayName(activity, uri)))
        file.outputStream().use { output -> input.copyTo(output) }
        return "file:${file.absolutePath}"
    }

    /** `CreateDocument` with the MIME type chosen per request. */
    private class CreateTyped : ActivityResultContract<Pair<String, String>, Uri?>() {
        override fun createIntent(context: Context, input: Pair<String, String>): Intent =
            Intent(Intent.ACTION_CREATE_DOCUMENT)
                .addCategory(Intent.CATEGORY_OPENABLE)
                .setType(input.first)
                .putExtra(Intent.EXTRA_TITLE, input.second)

        override fun parseResult(resultCode: Int, intent: Intent?): Uri? =
            if (resultCode == android.app.Activity.RESULT_OK) intent?.data else null
    }

    companion object {
        private const val TAG = "nativegpui"
        private const val PICKED = "picked"

        /** MIME types, with `ext:` extensions mapped through Android's table; any type if none. */
        fun mimeTypes(types: List<String>): List<String> {
            val mimes = types.mapNotNull { type ->
                if (type.startsWith("ext:")) mimeOf(type.removePrefix("ext:")) else type
            }.distinct()
            return mimes.ifEmpty { listOf("*/*") }
        }

        private fun mimeOf(extension: String): String? =
            if (extension.isEmpty()) null else MimeTypeMap.getSingleton().getMimeTypeFromExtension(extension.lowercase())

        /** No separators, control characters or leading dots, at most 128 characters. */
        fun safeName(name: String?): String {
            val cleaned = name.orEmpty()
                .filter { !it.isISOControl() && it != '/' && it != '\\' && it != ':' }
                .take(128)
                .trim()
                .trimStart('.')
            return cleaned.ifEmpty { "document" }
        }

        private fun displayName(context: Context, uri: Uri): String? =
            context.contentResolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)?.use { cursor ->
                if (cursor.moveToFirst()) cursor.getString(0) else null
            }
    }
}
