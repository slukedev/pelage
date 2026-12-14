package dev.sluke.pelage.services

import java.io.File
import java.nio.file.Files
import java.nio.file.Path
import org.junit.jupiter.api.Assertions.assertEquals
import org.junit.jupiter.api.Assertions.assertFalse
import org.junit.jupiter.api.Assertions.assertTrue
import org.junit.jupiter.api.Test
import org.junit.jupiter.api.io.TempDir

class AppServicesTest {
    @Test
    fun theScreenFlagFollowsTheFirstAndLastGuard() {
        val count = AwakeCount()
        assertFalse(count.held)
        assertTrue(count.acquire())
        assertFalse(count.acquire())
        assertTrue(count.held)
        assertFalse(count.release())
        assertTrue(count.release())
        assertFalse(count.held)
    }

    @Test
    fun anExtraReleaseChangesNothing() {
        val count = AwakeCount()
        assertFalse(count.release())
        assertTrue(count.acquire(), "the count did not go below zero")
    }

    @Test
    fun statusCodesMatchRust() {
        // app_services_plan.rs `code`.
        assertEquals(
            listOf(0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, -1),
            listOf(
                AppServices.OK, AppServices.DENIED, AppServices.NOT_DETERMINED, AppServices.NO_ACTIVITY,
                AppServices.BUSY, AppServices.NOT_DECLARED, AppServices.FAILED, AppServices.NOT_FOUND,
                AppServices.NO_KEYSTORE, AppServices.NOT_ATTACHED, AppServices.NO_APP, AppServices.LOCKED,
                AppServices.PENDING,
            ),
        )
    }

    @Test
    fun sharedTypesNarrowToWhatTheFilesHaveInCommon() {
        assertEquals("image/png", ShareSheet.commonType(listOf("image/png", "IMAGE/PNG")))
        assertEquals("image/*", ShareSheet.commonType(listOf("image/png", "image/jpeg")))
        assertEquals("*/*", ShareSheet.commonType(listOf("image/png", "application/pdf")))
        assertEquals("*/*", ShareSheet.commonType(emptyList()))
    }

    @Test
    fun onlyFilesBelowTheShareFolderAreServed() {
        val root = File("/data/user/0/app/cache/pelage-share")
        assertTrue(ShareSheet.inside(root, File(root, "n/0/a.txt")))
        assertFalse(ShareSheet.inside(root, root))
        assertFalse(ShareSheet.inside(root, File("/data/user/0/app/cache/pelage-share-evil/a")))
        assertFalse(ShareSheet.inside(root, File("/data/user/0/app/files/secret")))
    }

    @Test
    fun aSummaryGoesWhenItsThreadHasNoNotificationLeft() {
        val posted = listOf(
            Notifications.Posted("a", summary = false, group = "chat"),
            Notifications.Posted("chat", summary = true, group = "chat"),
            Notifications.Posted("mail", summary = true, group = "mail"),
            Notifications.Posted("b", summary = false, group = null),
        )
        assertEquals(listOf("mail"), Notifications.orphanSummaries(posted))
        assertEquals(listOf("chat", "mail"), Notifications.orphanSummaries(posted.drop(1)))
        assertEquals(emptyList<String>(), Notifications.orphanSummaries(emptyList()))
    }

    @TempDir
    lateinit var temp: Path

    @Test
    fun theStartupSweepRemovesStaleSharesAndFollowsNoLinks() {
        val root = temp.resolve("pelage-share").toFile()
        val now = 10L * ShareSheet.KEEP_MILLIS
        val fresh = File(root, "fresh/0").apply { mkdirs() }
        File(fresh, "a.txt").writeText("a")
        val stale = File(root, "stale/0").apply { mkdirs() }
        File(stale, "a.txt").writeText("a")
        val outside = temp.resolve("outside").toFile().apply { mkdirs() }
        File(outside, "keep.txt").writeText("keep")
        val link = File(root, "link")
        Files.createSymbolicLink(link.toPath(), outside.toPath())
        val future = File(root, "future").apply { mkdirs() }

        File(root, "fresh").setLastModified(now - ShareSheet.KEEP_MILLIS / 2)
        File(root, "stale").setLastModified(now - ShareSheet.KEEP_MILLIS)
        future.setLastModified(now + 2 * ShareSheet.KEEP_MILLIS)
        ShareSheet.sweep(root, now)

        assertTrue(File(fresh, "a.txt").exists())
        assertFalse(File(root, "stale").exists())
        assertFalse(future.exists())
        assertFalse(Files.exists(link.toPath(), java.nio.file.LinkOption.NOFOLLOW_LINKS))
        assertTrue(File(outside, "keep.txt").exists(), "a link is removed, not followed")
    }
}
