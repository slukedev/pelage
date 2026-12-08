package dev.sluke.pelage.services

import java.security.SecureRandom
import org.junit.jupiter.api.Assertions.assertArrayEquals
import org.junit.jupiter.api.Assertions.assertEquals
import org.junit.jupiter.api.Assertions.assertFalse
import org.junit.jupiter.api.Assertions.assertNull
import org.junit.jupiter.api.Assertions.assertTrue
import org.junit.jupiter.api.Test

class ActivationsTest {
    @Test
    fun activationsWaitUntilRustListensThenGoAtOnce() {
        val queue = ActivationQueue()
        assertFalse(queue.offer(arrayOf("1", "n1", null, null)))
        assertFalse(queue.offer(arrayOf("2", "https://example.com", null, null)))
        assertArrayEquals(arrayOf("1", "n1", null, null, "2", "https://example.com", null, null), queue.listen())
        assertTrue(queue.offer(arrayOf("1", "n2", "reply", "Hi")))
        assertEquals(0, queue.listen().size)
    }

    @Test
    fun onlyTheLatestActivationsWait() {
        val queue = ActivationQueue()
        repeat(ActivationQueue.LIMIT + 2) { queue.offer(arrayOf("1", "n$it", null, null)) }
        val flat = queue.listen()
        assertEquals(ActivationQueue.LIMIT * 4, flat.size)
        assertEquals("n2", flat[1])
    }

    @Test
    fun linksThatReachIntoFilesOrOtherAppsAreRefused() {
        assertTrue(ActivationRules.linkScheme("https"))
        assertTrue(ActivationRules.linkScheme("fieldnotes"))
        for (scheme in listOf("content", "FILE", "intent", "android-app", "javascript", "data", "", null)) {
            assertFalse(ActivationRules.linkScheme(scheme), "$scheme")
        }
    }

    @Test
    fun keysAreRandomHexAndComparedWhole() {
        val key = ActivationRules.newKey(SecureRandom())
        assertTrue(ActivationRules.validKey(key))
        assertFalse(ActivationRules.validKey("g".repeat(32)))
        assertFalse(ActivationRules.validKey(key.dropLast(1)))
        assertTrue(ActivationRules.sameKey(key, key))
        assertFalse(ActivationRules.sameKey(key.dropLast(1), key))
    }

    @Test
    fun actionsAreReadAsRustWritesThem() {
        // app_services_plan.rs `action_list`.
        val actions = Notifications.actions("reply\u001fReply\u001fr\u001fMessage\u001edelete\u001fDelete\u001fb\u001f")
        assertEquals(listOf("reply", "delete"), actions.map { it.id })
        assertTrue(actions[0].reply)
        assertEquals("Message", actions[0].placeholder)
        assertFalse(actions[1].reply)
        assertNull(actions[1].placeholder)
        assertEquals(0, Notifications.actions(null).size)
        assertEquals(0, Notifications.actions("broken").size)
    }
}
