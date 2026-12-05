package dev.sluke.nativegpui.services

import java.io.File
import java.nio.file.Path
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import org.junit.jupiter.api.Assertions.assertArrayEquals
import org.junit.jupiter.api.Assertions.assertEquals
import org.junit.jupiter.api.Assertions.assertFalse
import org.junit.jupiter.api.Assertions.assertNotEquals
import org.junit.jupiter.api.Assertions.assertTrue
import org.junit.jupiter.api.Test
import org.junit.jupiter.api.io.TempDir

class SecureStoreTest {
    /** A software AES key standing in for Android Keystore. */
    private class SoftwareKeys : SecureStore.Keys {
        var key: SecretKey? = null

        override fun key(create: Boolean): SecretKey? {
            if (key == null && create) key = KeyGenerator.getInstance("AES").apply { init(256) }.generateKey()
            return key
        }

        override fun reset() {
            key = null
        }
    }

    @TempDir
    lateinit var temp: Path

    private fun store(keys: SecureStore.Keys = SoftwareKeys()) = SecureStore(temp.resolve("secure").toFile(), keys)

    private fun secretOf(answer: ByteArray): ByteArray {
        assertEquals(AppServices.OK.toByte(), answer[0])
        return answer.copyOfRange(1, answer.size)
    }

    @Test
    fun fileNamesHideTheServiceAndAccountAndKeepThemApart() {
        val name = SecureStore.fileName("com.example.app", "alice@example.com")
        assertTrue(Regex("[0-9a-f]{64}\\.bin").matches(name))
        assertFalse(name.contains("alice"))
        assertEquals(name, SecureStore.fileName("com.example.app", "alice@example.com"))
        assertNotEquals(name, SecureStore.fileName("com.example.ap", "palice@example.com"))
        assertNotEquals(name, SecureStore.fileName("com.example.app", "bob"))
    }

    @Test
    fun associatedDataNamesTheFormatServiceAndAccount() {
        assertArrayEquals(
            "nativegpui.secure.v1\u0000com.example.app\u001falice".toByteArray(Charsets.UTF_8),
            SecureStore.aad("com.example.app", "alice"),
        )
    }

    @Test
    fun aSavedSecretLoadsBackAndIsNotStoredInTheClear() {
        val store = store()
        val secret = "hunter2-token".toByteArray()
        assertEquals(AppServices.OK, store.save("com.example.app", "alice", secret.copyOf()))
        assertArrayEquals(secret, secretOf(store.load("com.example.app", "alice")))
        val file = File(temp.resolve("secure").toFile(), SecureStore.fileName("com.example.app", "alice"))
        assertFalse(String(file.readBytes(), Charsets.ISO_8859_1).contains("hunter2"))
    }

    @Test
    fun anEmptySecretRoundTrips() {
        val store = store()
        assertEquals(AppServices.OK, store.save("com.example.app", "empty", ByteArray(0)))
        assertArrayEquals(ByteArray(0), secretOf(store.load("com.example.app", "empty")))
    }

    @Test
    fun savingAgainReplacesAndLeavesNoTemporaryFiles() {
        val store = store()
        store.save("com.example.app", "alice", "one".toByteArray())
        store.save("com.example.app", "alice", "two".toByteArray())
        assertArrayEquals("two".toByteArray(), secretOf(store.load("com.example.app", "alice")))
        val names = temp.resolve("secure").toFile().list()!!.toList()
        assertEquals(listOf(SecureStore.fileName("com.example.app", "alice")), names)
    }

    @Test
    fun aMissingItemIsNotFoundAndDeleteSaysWhetherOneWasThere() {
        val store = store()
        assertArrayEquals(byteArrayOf(AppServices.NOT_FOUND.toByte()), store.load("com.example.app", "nobody"))
        assertEquals(AppServices.NOT_FOUND, store.delete("com.example.app", "nobody"))
        store.save("com.example.app", "alice", "x".toByteArray())
        assertEquals(AppServices.OK, store.delete("com.example.app", "alice"))
        assertArrayEquals(byteArrayOf(AppServices.NOT_FOUND.toByte()), store.load("com.example.app", "alice"))
    }

    @Test
    fun aFileMovedOntoAnotherItemFailsItsTagAndIsDiscarded() {
        val store = store()
        store.save("com.example.app", "alice", "alice's".toByteArray())
        store.save("com.example.app", "bob", "bob's".toByteArray())
        val dir = temp.resolve("secure").toFile()
        val alice = File(dir, SecureStore.fileName("com.example.app", "alice"))
        val bob = File(dir, SecureStore.fileName("com.example.app", "bob"))
        alice.copyTo(bob, overwrite = true)
        assertArrayEquals(byteArrayOf(AppServices.NOT_FOUND.toByte()), store.load("com.example.app", "bob"))
        assertFalse(bob.exists())
        assertArrayEquals("alice's".toByteArray(), secretOf(store.load("com.example.app", "alice")))
    }

    @Test
    fun aDamagedFileReadsAsMissingAndIsDeleted() {
        val store = store()
        store.save("com.example.app", "alice", "secret".toByteArray())
        val file = File(temp.resolve("secure").toFile(), SecureStore.fileName("com.example.app", "alice"))
        val bytes = file.readBytes()
        bytes[bytes.size - 1] = (bytes[bytes.size - 1].toInt() xor 1).toByte()
        file.writeBytes(bytes)
        assertArrayEquals(byteArrayOf(AppServices.NOT_FOUND.toByte()), store.load("com.example.app", "alice"))
        assertFalse(file.exists())

        file.writeBytes(byteArrayOf(9, 9, 9))
        assertArrayEquals(byteArrayOf(AppServices.NOT_FOUND.toByte()), store.load("com.example.app", "alice"))
        assertFalse(file.exists())
    }

    @Test
    fun itemsFromALostKeyReadAsMissing() {
        val keys = SoftwareKeys()
        val store = store(keys)
        store.save("com.example.app", "alice", "secret".toByteArray())
        keys.reset()
        assertArrayEquals(byteArrayOf(AppServices.NOT_FOUND.toByte()), store.load("com.example.app", "alice"))
        keys.key(create = true)
        assertArrayEquals(byteArrayOf(AppServices.NOT_FOUND.toByte()), store.load("com.example.app", "alice"))
    }

    @Test
    fun noKeystoreIsReportedAsSuch() {
        val none = object : SecureStore.Keys {
            override fun key(create: Boolean): SecretKey? = null

            override fun reset() {}
        }
        assertEquals(AppServices.NO_KEYSTORE, store(none).save("com.example.app", "alice", "x".toByteArray()))
    }
}
