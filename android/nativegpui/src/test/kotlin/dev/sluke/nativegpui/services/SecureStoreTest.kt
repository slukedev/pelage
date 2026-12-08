package dev.sluke.nativegpui.services

import android.security.keystore.KeyPermanentlyInvalidatedException
import java.io.File
import java.io.IOException
import java.nio.file.Path
import java.security.GeneralSecurityException
import java.security.InvalidKeyException
import java.security.ProviderException
import java.security.UnrecoverableKeyException
import javax.crypto.AEADBadTagException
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

    /** Software keys whose next calls fail with [failure] while it is set. */
    private class FailingKeys : SecureStore.Keys {
        val inner = SoftwareKeys()
        var failure: Exception? = null
        var resets = 0

        override fun key(create: Boolean): SecretKey? {
            failure?.let { throw it }
            return inner.key(create)
        }

        override fun reset() {
            resets += 1
            inner.reset()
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

    @Test
    fun onlyAnInvalidatedKeyOrABadTagLosesData() {
        assertEquals(KeyFailure.INVALIDATED, KeyFailure.of(KeyPermanentlyInvalidatedException()))
        assertEquals(KeyFailure.UNREADABLE, KeyFailure.of(AEADBadTagException()))
        assertEquals(KeyFailure.UNAVAILABLE, KeyFailure.of(UnrecoverableKeyException()))
        assertEquals(KeyFailure.UNAVAILABLE, KeyFailure.of(InvalidKeyException()))
        assertEquals(KeyFailure.UNAVAILABLE, KeyFailure.of(GeneralSecurityException()))
        assertEquals(KeyFailure.UNAVAILABLE, KeyFailure.of(ProviderException()))
        assertEquals(KeyFailure.UNAVAILABLE, KeyFailure.of(IOException()))
    }

    @Test
    fun aPassingKeystoreFailureKeepsTheKeyAndTheItem() {
        for (failure in listOf(UnrecoverableKeyException(), ProviderException(), IOException(), InvalidKeyException())) {
            val keys = FailingKeys()
            val store = store(keys)
            assertEquals(AppServices.OK, store.save("com.example.app", "alice", "secret".toByteArray()))
            keys.failure = failure
            assertArrayEquals(byteArrayOf(AppServices.NO_KEYSTORE.toByte()), store.load("com.example.app", "alice"))
            assertEquals(AppServices.NO_KEYSTORE, store.save("com.example.app", "bob", "x".toByteArray()))
            assertEquals(0, keys.resets, "${failure.javaClass.simpleName} must not delete the key")
            keys.failure = null
            assertArrayEquals("secret".toByteArray(), secretOf(store.load("com.example.app", "alice")))
        }
    }

    @Test
    fun anInvalidatedKeyIsResetAndItsItemsReadAsMissing() {
        val keys = FailingKeys()
        val store = store(keys)
        store.save("com.example.app", "alice", "secret".toByteArray())
        keys.failure = KeyPermanentlyInvalidatedException()
        assertArrayEquals(byteArrayOf(AppServices.NOT_FOUND.toByte()), store.load("com.example.app", "alice"))
        assertEquals(1, keys.resets)
        assertFalse(File(temp.resolve("secure").toFile(), SecureStore.fileName("com.example.app", "alice")).exists())
        keys.failure = null
        assertEquals(AppServices.OK, store.save("com.example.app", "alice", "new".toByteArray()))
        assertArrayEquals("new".toByteArray(), secretOf(store.load("com.example.app", "alice")))
    }
}
