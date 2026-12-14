package dev.sluke.pelage.services

import org.junit.jupiter.api.Assertions.assertEquals
import org.junit.jupiter.api.Assertions.assertFalse
import org.junit.jupiter.api.Assertions.assertTrue
import org.junit.jupiter.api.Test

class NetworkRulesTest {
    @Test
    fun codesMatchRust() {
        // app_services_plan.rs `network`.
        assertEquals(listOf(0, 1, 2), listOf(NetworkRules.OFFLINE, NetworkRules.LIMITED, NetworkRules.ONLINE))
    }

    @Test
    fun onlyAValidatedInternetNetworkIsOnline() {
        assertEquals(NetworkRules.ONLINE, NetworkRules.reachability(internet = true, validated = true))
        assertEquals(NetworkRules.LIMITED, NetworkRules.reachability(internet = true, validated = false))
        assertEquals(NetworkRules.LIMITED, NetworkRules.reachability(internet = false, validated = false))
    }

    @Test
    fun meteredOrRoamingIsExpensive() {
        assertFalse(NetworkRules.expensive(notMetered = true, notRoaming = true))
        assertTrue(NetworkRules.expensive(notMetered = false, notRoaming = true))
        assertTrue(NetworkRules.expensive(notMetered = true, notRoaming = false))
    }
}
