package dev.sluke.nativegpui.links

import android.content.ActivityNotFoundException
import android.content.Context
import android.content.Intent
import android.util.Log
import androidx.browser.customtabs.CustomTabsIntent
import androidx.core.net.toUri

/**
 * Opens links Rust has already allowed. The link is parsed again here and opened only if this
 * parse agrees on the scheme; schemes that reach into other apps' components or files are
 * refused whatever the app allows. No component is ever set from the link.
 */
object Links {
    private val REFUSED = setOf("intent", "android-app", "file", "content", "javascript")

    fun open(context: Context, url: String, allowedScheme: String): Boolean {
        val uri = url.toUri()
        val scheme = uri.scheme?.lowercase() ?: return false
        if (scheme != allowedScheme.lowercase() || scheme in REFUSED) return false
        val intent = when (scheme) {
            "http", "https" -> {
                if (!uri.isHierarchical || uri.host.isNullOrEmpty()) return false
                // A Custom Tab, as Google's own apps open the web; a browser without Custom Tabs
                // opens the plain intent the tab is built on.
                CustomTabsIntent.Builder()
                    .setShowTitle(true)
                    .setColorScheme(CustomTabsIntent.COLOR_SCHEME_SYSTEM)
                    .setShareState(CustomTabsIntent.SHARE_STATE_ON)
                    .build()
                    .intent
                    .setData(uri)
                    .addCategory(Intent.CATEGORY_BROWSABLE)
            }
            "mailto" -> Intent(Intent.ACTION_SENDTO, uri)
            else -> Intent(Intent.ACTION_VIEW, uri).addCategory(Intent.CATEGORY_BROWSABLE)
        }
        return try {
            context.startActivity(intent)
            true
        } catch (_: ActivityNotFoundException) {
            Log.i(TAG, "no app opens $scheme links")
            false
        } catch (_: SecurityException) {
            false
        }
    }

    private const val TAG = "nativegpui"
}
