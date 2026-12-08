package dev.sluke.nativegpui.services

import android.app.Activity
import android.content.ActivityNotFoundException
import android.content.ClipData
import android.content.ClipDescription
import android.content.Intent
import android.net.Uri
import android.util.Log
import androidx.core.content.FileProvider
import dev.sluke.nativegpui.R
import java.io.File
import java.io.IOException
import java.nio.file.FileVisitResult
import java.nio.file.Files
import java.nio.file.LinkOption
import java.nio.file.Path
import java.nio.file.SimpleFileVisitor
import java.nio.file.attribute.BasicFileAttributes
import kotlin.math.abs

/**
 * Serves the files `system::share` stages in `cache/native-gpui-share/`, and nothing else, as
 * `content://` URIs that a share grants read access to. Not exported. A subclass, so an app's
 * own `FileProvider` declaration does not clash with this one in the merged manifest.
 */
class ShareFileProvider : FileProvider(R.xml.nativegpui_share_paths)

/**
 * The system's share sheet. Text and links go in `EXTRA_TEXT`; files as `content://` URIs from
 * [ShareFileProvider], with a read grant through the intent's `ClipData`, which the chooser
 * passes to the app the user picks. Android does not say when the sheet is dismissed, so
 * showing it is the success.
 */
internal object ShareSheet {
    const val FOLDER = "native-gpui-share"
    private const val TAG = "nativegpui"

    /** How long a share's files stay: `SHARE_KEEP` in `app_services_plan.rs`. */
    const val KEEP_MILLIS = 60L * 60 * 1000

    fun authority(activity: Activity): String = "${activity.packageName}.nativegpui.share"

    fun share(activity: Activity, text: String?, files: List<String>): Int {
        if (text == null && files.isEmpty()) return AppServices.FAILED
        val root = File(activity.cacheDir, FOLDER).canonicalFile
        val uris = ArrayList<Uri>()
        for (path in files) {
            val file = File(path).canonicalFile
            if (!inside(root, file)) return AppServices.FAILED
            try {
                uris += FileProvider.getUriForFile(activity, authority(activity), file)
            } catch (error: IllegalArgumentException) {
                Log.w(TAG, "share: a staged file is outside the provider's folder", error)
                return AppServices.FAILED
            }
        }
        val type = if (uris.isEmpty()) {
            "text/plain"
        } else {
            commonType(uris.map { activity.contentResolver.getType(it) ?: "application/octet-stream" })
        }
        val intent = Intent(if (uris.size > 1) Intent.ACTION_SEND_MULTIPLE else Intent.ACTION_SEND).setType(type)
        text?.let { intent.putExtra(Intent.EXTRA_TEXT, it) }
        when (uris.size) {
            0 -> {}
            1 -> intent.putExtra(Intent.EXTRA_STREAM, uris[0])
            else -> intent.putParcelableArrayListExtra(Intent.EXTRA_STREAM, uris)
        }
        if (uris.isNotEmpty()) {
            val clip = ClipData(ClipDescription("", arrayOf(type)), ClipData.Item(uris[0]))
            uris.drop(1).forEach { clip.addItem(ClipData.Item(it)) }
            intent.clipData = clip
            intent.addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
        }
        return try {
            activity.startActivity(Intent.createChooser(intent, null))
            AppServices.OK
        } catch (_: ActivityNotFoundException) {
            AppServices.NO_APP
        }
    }

    /**
     * Removes each share in [root] last changed [KEEP_MILLIS] or more from [now], either way.
     * Rust sweeps on every share; this runs once at startup, so a share does not outlive the
     * app's next launch by more than that. Links are removed, never followed. Blocking.
     */
    fun sweep(root: File, now: Long) {
        val entries = root.listFiles() ?: return
        for (entry in entries) {
            val path = entry.toPath()
            try {
                val changed = Files.getLastModifiedTime(path, LinkOption.NOFOLLOW_LINKS).toMillis()
                if (abs(now - changed) >= KEEP_MILLIS) removeTree(path)
            } catch (_: IOException) {
            }
        }
    }

    private fun removeTree(path: Path) {
        Files.walkFileTree(
            path,
            object : SimpleFileVisitor<Path>() {
                override fun visitFile(file: Path, attributes: BasicFileAttributes): FileVisitResult {
                    Files.deleteIfExists(file)
                    return FileVisitResult.CONTINUE
                }

                override fun postVisitDirectory(dir: Path, error: IOException?): FileVisitResult {
                    Files.deleteIfExists(dir)
                    return FileVisitResult.CONTINUE
                }
            },
        )
    }

    /** Whether [file] is below [root]; both canonical. */
    fun inside(root: File, file: File): Boolean = file.path.startsWith(root.path + File.separator)

    /**
     * One MIME type for the share: the files' own when they agree, `image/\*` for images of
     * different kinds, else `*\/\*`.
     */
    fun commonType(types: List<String>): String {
        val cleaned = types.map { it.lowercase() }.distinct()
        if (cleaned.isEmpty()) return "*/*"
        if (cleaned.size == 1) return cleaned[0]
        val kinds = cleaned.map { it.substringBefore('/') }.distinct()
        return if (kinds.size == 1 && kinds[0].isNotEmpty() && kinds[0] != "*") "${kinds[0]}/*" else "*/*"
    }
}
