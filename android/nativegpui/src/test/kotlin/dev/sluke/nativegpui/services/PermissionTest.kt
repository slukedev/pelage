package dev.sluke.nativegpui.services

import org.junit.jupiter.api.Assertions.assertEquals
import org.junit.jupiter.api.Assertions.assertFalse
import org.junit.jupiter.api.Assertions.assertTrue
import org.junit.jupiter.api.Test

class PermissionTest {
    private fun facts(
        granted: Boolean = false,
        declared: Boolean = true,
        asked: Boolean = false,
        wouldAskAgain: Boolean = false,
        appEnabled: Boolean = true,
        channelEnabled: Boolean = true,
    ) = NotificationFacts(granted, declared, asked, wouldAskAgain, appEnabled, channelEnabled)

    @Test
    fun neverAskedIsNotDetermined() {
        assertEquals(AppServices.NOT_DETERMINED, NotificationRules.state(facts()))
        assertEquals(AppServices.NOT_DETERMINED, NotificationRules.state(facts(appEnabled = false)))
    }

    @Test
    fun askedAndDeniedIsDeniedUnlessAndroidWouldAskAgain() {
        assertEquals(AppServices.DENIED, NotificationRules.state(facts(asked = true)))
        assertEquals(AppServices.NOT_DETERMINED, NotificationRules.state(facts(asked = true, wouldAskAgain = true)))
    }

    @Test
    fun grantedIsOkUntilTheAppOrChannelIsTurnedOff() {
        assertEquals(AppServices.OK, NotificationRules.state(facts(granted = true, asked = true)))
        assertEquals(AppServices.DENIED, NotificationRules.state(facts(granted = true, appEnabled = false)))
        assertEquals(AppServices.DENIED, NotificationRules.state(facts(granted = true, channelEnabled = false)))
    }

    @Test
    fun aPermissionRemovedFromTheManifestIsNotDeclared() {
        assertEquals(AppServices.NOT_DECLARED, NotificationRules.state(facts(declared = false)))
        assertEquals(AppServices.NOT_DECLARED, NotificationRules.state(facts(declared = false, asked = true)))
        assertEquals(AppServices.NOT_DECLARED, NotificationRules.post(facts(declared = false)))
    }

    @Test
    fun postingNeverAsks() {
        assertEquals(AppServices.DENIED, NotificationRules.post(facts()))
        assertEquals(AppServices.DENIED, NotificationRules.post(facts(asked = true)))
        assertEquals(AppServices.OK, NotificationRules.post(facts(granted = true)))
        assertEquals(AppServices.DENIED, NotificationRules.post(facts(granted = true, channelEnabled = false)))
    }

    @Test
    fun aRequestLaunchesOnlyWhenThereIsSomethingToAskAndSomewhereToAsk() {
        val r = NotificationRules::request
        assertEquals(NotificationRules.Request.ANSWER_STATE, r(true, true, false, true))
        assertEquals(NotificationRules.Request.NOT_DECLARED, r(false, false, false, true))
        assertEquals(NotificationRules.Request.NO_ACTIVITY, r(false, true, false, true))
        assertEquals(NotificationRules.Request.BUSY, r(false, true, true, true))
        assertEquals(NotificationRules.Request.LAUNCH, r(false, true, true, false))
    }

    private class Activity

    @Test
    fun anAnsweredRequestIsAnsweredOnce() {
        val pending = PendingPermission<Activity>()
        assertFalse(pending.waiting)
        assertEquals(0L, pending.answered())
        pending.start(7, Activity())
        assertTrue(pending.waiting, "a second request is busy")
        assertEquals(7L, pending.answered())
        assertFalse(pending.waiting)
        assertEquals(0L, pending.answered())
    }

    @Test
    fun aRecreatedActivityTakesTheRequestOver() {
        val pending = PendingPermission<Activity>()
        val first = Activity()
        val second = Activity()
        pending.start(7, first)
        assertEquals(0L, pending.destroyed(first, changingConfigurations = true))
        assertTrue(pending.waiting)
        pending.attached(second)
        assertEquals(7L, pending.destroyed(second, changingConfigurations = false))
        assertFalse(pending.waiting)
    }

    @Test
    fun aRecreatedActivityStillGetsTheAnswer() {
        val pending = PendingPermission<Activity>()
        val first = Activity()
        pending.start(7, first)
        pending.destroyed(first, changingConfigurations = true)
        pending.attached(Activity())
        assertEquals(7L, pending.answered())
    }

    @Test
    fun aFinishedActivityAnswersItsRequestAndNoOther() {
        val pending = PendingPermission<Activity>()
        val asking = Activity()
        val other = Activity()
        pending.start(7, asking)
        pending.attached(other)
        assertEquals(0L, pending.destroyed(other, changingConfigurations = false))
        assertTrue(pending.waiting, "another activity attaching does not take a request that has its own")
        assertEquals(7L, pending.destroyed(asking, changingConfigurations = false))
        assertEquals(0L, pending.answered())
    }

    @Test
    fun withoutARequestActivitiesComeAndGo() {
        val pending = PendingPermission<Activity>()
        val activity = Activity()
        pending.attached(activity)
        assertEquals(0L, pending.destroyed(activity, changingConfigurations = false))
        assertFalse(pending.waiting)
    }
}
