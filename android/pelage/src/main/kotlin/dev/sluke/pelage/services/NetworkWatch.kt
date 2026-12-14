package dev.sluke.pelage.services

import android.app.Application
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.net.ConnectivityManager
import android.net.Network
import android.net.NetworkCapabilities
import android.os.Handler
import android.os.Looper
import androidx.annotation.MainThread
import androidx.core.content.ContextCompat

/** How the default network reads, as the numbers `app_services_plan.rs` declares. */
internal object NetworkRules {
    const val OFFLINE = 0
    const val LIMITED = 1
    const val ONLINE = 2

    /** Online once Android has checked the network reaches the internet; a captive portal is not. */
    fun reachability(internet: Boolean, validated: Boolean): Int =
        if (internet && validated) ONLINE else LIMITED

    /** Data costs money on a metered network, and while roaming. */
    fun expensive(notMetered: Boolean, notRoaming: Boolean): Boolean = !notMetered || !notRoaming
}

/**
 * The default network through `ConnectivityManager`, and Data Saver through its broadcast,
 * reported on the UI thread to [report]: reachability, expensive, constrained.
 */
internal class NetworkWatch(private val context: Application, private val report: (Int, Boolean, Boolean) -> Unit) {
    private val manager = context.getSystemService(ConnectivityManager::class.java)
    private var capabilities: NetworkCapabilities? = null

    private val callback = object : ConnectivityManager.NetworkCallback() {
        override fun onCapabilitiesChanged(network: Network, capabilities: NetworkCapabilities) {
            this@NetworkWatch.capabilities = capabilities
            send()
        }

        override fun onLost(network: Network) {
            capabilities = null
            send()
        }
    }

    private val dataSaver = object : BroadcastReceiver() {
        override fun onReceive(context: Context, intent: Intent) = send()
    }

    /** Whether the watch started; the first report follows on the UI thread. */
    @MainThread
    fun start(): Boolean {
        val manager = manager ?: return false
        val main = Handler(Looper.getMainLooper())
        manager.registerDefaultNetworkCallback(callback, main)
        ContextCompat.registerReceiver(
            context,
            dataSaver,
            IntentFilter(ConnectivityManager.ACTION_RESTRICT_BACKGROUND_CHANGED),
            ContextCompat.RECEIVER_NOT_EXPORTED,
        )
        // No default network means no callback at all, so offline is said here.
        if (manager.activeNetwork == null) main.post { send() }
        return true
    }

    @MainThread
    fun stop() {
        val manager = manager ?: return
        runCatching { manager.unregisterNetworkCallback(callback) }
        runCatching { context.unregisterReceiver(dataSaver) }
    }

    private fun send() {
        val constrained = manager?.restrictBackgroundStatus == ConnectivityManager.RESTRICT_BACKGROUND_STATUS_ENABLED
        val current = capabilities
        if (current == null) {
            report(NetworkRules.OFFLINE, false, constrained)
            return
        }
        report(
            NetworkRules.reachability(
                current.hasCapability(NetworkCapabilities.NET_CAPABILITY_INTERNET),
                current.hasCapability(NetworkCapabilities.NET_CAPABILITY_VALIDATED),
            ),
            NetworkRules.expensive(
                current.hasCapability(NetworkCapabilities.NET_CAPABILITY_NOT_METERED),
                current.hasCapability(NetworkCapabilities.NET_CAPABILITY_NOT_ROAMING),
            ),
            constrained,
        )
    }
}
