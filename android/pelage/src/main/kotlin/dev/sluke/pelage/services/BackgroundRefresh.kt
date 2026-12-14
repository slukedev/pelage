package dev.sluke.pelage.services

import android.content.Context
import androidx.work.Constraints
import androidx.work.CoroutineWorker
import androidx.work.ExistingPeriodicWorkPolicy
import androidx.work.NetworkType
import androidx.work.PeriodicWorkRequestBuilder
import androidx.work.WorkManager
import androidx.work.WorkerParameters
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.withContext
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicLong

/**
 * The app's background refresh as WorkManager periodic work, one unique name per app. Each run
 * hands Rust a run number on the UI thread and waits for [finished] with it. When Android
 * started the process for the work alone, Rust is not loaded and the run is done at once.
 */
internal object BackgroundRefresh {
    /** Set once Rust has registered its handler in this process. */
    @Volatile var ready = false

    private val next = AtomicLong(1)
    private val runs = ConcurrentHashMap<Long, CompletableDeferred<Boolean>>()

    fun schedule(context: Context, name: String, minutes: Long, needsNetwork: Boolean) {
        val network = if (needsNetwork) NetworkType.CONNECTED else NetworkType.NOT_REQUIRED
        val request = PeriodicWorkRequestBuilder<RefreshWorker>(minutes, TimeUnit.MINUTES)
            .setConstraints(Constraints.Builder().setRequiredNetworkType(network).build())
            .build()
        WorkManager.getInstance(context).enqueueUniquePeriodicWork(name, ExistingPeriodicWorkPolicy.UPDATE, request)
    }

    fun cancel(context: Context, name: String) {
        WorkManager.getInstance(context).cancelUniqueWork(name)
    }

    /** Whether the run succeeded. Cancelled (stopped by Android), Rust hears the run expired. */
    suspend fun run(): Boolean {
        if (!ready) return true
        val run = next.getAndIncrement()
        val done = CompletableDeferred<Boolean>()
        runs[run] = done
        try {
            withContext(Dispatchers.Main) { AppServices.nativeBackgroundRefresh(run) }
            return done.await()
        } catch (error: kotlinx.coroutines.CancellationException) {
            withContext(NonCancellable + Dispatchers.Main) { AppServices.nativeBackgroundExpired(run) }
            throw error
        } finally {
            runs.remove(run)
        }
    }

    /** Rust finished [run]. Any thread. */
    fun finished(run: Long, success: Boolean) {
        runs[run]?.complete(success)
    }
}

/** One background refresh; WorkManager makes it by name. */
class RefreshWorker(context: Context, parameters: WorkerParameters) : CoroutineWorker(context, parameters) {
    override suspend fun doWork(): Result =
        if (BackgroundRefresh.run()) Result.success() else Result.failure()
}
