package dev.sluke.nativegpui.services

/** What Android says about posting notifications, read before deciding an answer. */
internal class NotificationFacts(
    /** The app holds `POST_NOTIFICATIONS`, or Android is older than 13 and has none. */
    val granted: Boolean,
    /** The merged manifest still asks for `POST_NOTIFICATIONS`. */
    val declared: Boolean,
    /** The app has shown the prompt before. */
    val asked: Boolean,
    /** Android would show the prompt again (`shouldShowRequestPermissionRationale`). */
    val wouldAskAgain: Boolean,
    /** Notifications are on for the app in Settings. */
    val appEnabled: Boolean,
    /** The library's channel is not turned off in Settings. */
    val channelEnabled: Boolean,
)

internal object NotificationRules {
    /**
     * The permission as `native_gpui` names it. Removed from the manifest: [AppServices.NOT_DECLARED].
     * Not held and never asked, or asked and Android would ask again:
     * [AppServices.NOT_DETERMINED]. Held, but notifications or the channel turned off:
     * [AppServices.DENIED].
     */
    fun state(facts: NotificationFacts): Int = when {
        !facts.granted && !facts.declared -> AppServices.NOT_DECLARED
        !facts.granted -> if (!facts.asked || facts.wouldAskAgain) AppServices.NOT_DETERMINED else AppServices.DENIED
        !facts.appEnabled || !facts.channelEnabled -> AppServices.DENIED
        else -> AppServices.OK
    }

    /** Whether a notification may be posted: [state], except that one never asks. */
    fun post(facts: NotificationFacts): Int = when (val state = state(facts)) {
        AppServices.NOT_DETERMINED -> AppServices.DENIED
        else -> state
    }

    /** What a permission request does. */
    enum class Request { ANSWER_STATE, NOT_DECLARED, NO_ACTIVITY, BUSY, LAUNCH }

    /**
     * On Android 13 and later: with the permission held there is nothing to ask and the answer
     * is the state. Otherwise the prompt shows in the current activity, one at a time.
     */
    fun request(granted: Boolean, declared: Boolean, hasActivity: Boolean, busy: Boolean): Request =
        when {
            granted -> Request.ANSWER_STATE
            !declared -> Request.NOT_DECLARED
            !hasActivity -> Request.NO_ACTIVITY
            busy -> Request.BUSY
            else -> Request.LAUNCH
        }
}

/**
 * The one permission request that may be showing, and the activity it shows in. A request whose
 * activity is recreated moves to the new one, whose launcher the result is delivered to; one
 * whose activity finishes for good is answered with [AppServices.NO_ACTIVITY], so no Rust task
 * waits forever. UI thread only.
 */
internal class PendingPermission<Owner : Any> {
    private var request = 0L
    private var owner: Owner? = null

    val waiting: Boolean get() = request != 0L

    /** Request [request] (never 0) now shows in [owner]'s activity. */
    fun start(request: Long, owner: Owner) {
        check(request != 0L && !waiting)
        this.request = request
        this.owner = owner
    }

    /** [owner]'s activity was created; it takes a request whose activity is being recreated. */
    fun attached(owner: Owner) {
        if (waiting && this.owner == null) this.owner = owner
    }

    /**
     * [owner]'s activity was destroyed. The request to answer with [AppServices.NO_ACTIVITY],
     * or 0: none, another activity's, or this one is only [changingConfigurations].
     */
    fun destroyed(owner: Owner, changingConfigurations: Boolean): Long {
        if (this.owner !== owner) return 0L
        this.owner = null
        return if (changingConfigurations) 0L else take()
    }

    /** The prompt answered: the request it answers, or 0 when none is waiting. */
    fun answered(): Long = take()

    private fun take(): Long {
        val taken = request
        request = 0L
        owner = null
        return taken
    }
}
