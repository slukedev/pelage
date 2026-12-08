package dev.sluke.nativegpui.services

import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyPermanentlyInvalidatedException
import android.security.keystore.KeyProperties
import android.security.keystore.StrongBoxUnavailableException
import java.io.File
import java.io.FileOutputStream
import java.io.IOException
import java.nio.file.Files
import java.nio.file.StandardCopyOption
import java.security.GeneralSecurityException
import java.security.KeyStore
import java.security.MessageDigest
import java.security.ProviderException
import javax.crypto.AEADBadTagException
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

/**
 * Secrets encrypted with AES-256-GCM under one Android Keystore key, one file per item in
 * [dir] (the app's no-backup folder, so they never leave the device). A file is named by a
 * SHA-256 of its service and account, so neither shows on disk, and both are bound in as
 * associated data, so a file renamed onto another item fails to decrypt. Files are written to
 * a temporary file and renamed into place.
 *
 * An item that no longer decrypts (the key is gone or permanently invalidated, or the file is
 * damaged or swapped) is deleted and reads as missing. Any other Keystore failure may pass, so
 * it answers [AppServices.NO_KEYSTORE] and keeps the key and every item; see [KeyFailure].
 * Calls block on Keystore and the disk: never on the
 * UI thread. Plaintext copies made here are zeroed after use.
 */
internal class SecureStore(private val dir: File, private val keys: Keys) {
    /** Where the key comes from: Android Keystore, or a software key in tests. */
    interface Keys {
        /** The key, made first when [create]; `null` when there is none and [create] is false. */
        fun key(create: Boolean): SecretKey?

        /** Deletes the key; every item it encrypted becomes unreadable. */
        fun reset()
    }

    fun save(service: String, account: String, secret: ByteArray): Int = synchronized(LOCK) { saveLocked(service, account, secret) }

    /** A status byte, then the secret when the status is [AppServices.OK]. */
    fun load(service: String, account: String): ByteArray = synchronized(LOCK) { loadLocked(service, account) }

    /** [AppServices.OK] when an item was deleted, [AppServices.NOT_FOUND] when there was none. */
    fun delete(service: String, account: String): Int = synchronized(LOCK) {
        val file = File(dir, fileName(service, account))
        when {
            !file.exists() -> AppServices.NOT_FOUND
            file.delete() -> AppServices.OK
            else -> AppServices.FAILED
        }
    }

    private fun saveLocked(service: String, account: String, secret: ByteArray): Int {
        val sealed = try {
            sealWithKey(aad(service, account), secret) ?: return AppServices.NO_KEYSTORE
        } catch (error: GeneralSecurityException) {
            return saveFailed(error)
        } catch (error: ProviderException) {
            return saveFailed(error)
        } catch (error: IOException) {
            return saveFailed(error)
        }
        return try {
            write(File(dir, fileName(service, account)), sealed)
            AppServices.OK
        } catch (_: IOException) {
            AppServices.FAILED
        }
    }

    /** Seals under the key, made first if needed, or a fresh one if it was invalidated. */
    private fun sealWithKey(aad: ByteArray, secret: ByteArray): ByteArray? {
        val key = keys.key(create = true) ?: return null
        return try {
            seal(key, aad, secret)
        } catch (_: KeyPermanentlyInvalidatedException) {
            keys.reset()
            keys.key(create = true)?.let { seal(it, aad, secret) }
        }
    }

    private fun saveFailed(error: Exception): Int {
        if (KeyFailure.of(error) == KeyFailure.INVALIDATED) keys.reset()
        return AppServices.NO_KEYSTORE
    }

    private fun loadLocked(service: String, account: String): ByteArray {
        val file = File(dir, fileName(service, account))
        val sealed = try {
            if (!file.isFile) return status(AppServices.NOT_FOUND)
            if (file.length() > MAX_FILE_BYTES) return discard(file)
            file.readBytes()
        } catch (_: IOException) {
            return status(AppServices.FAILED)
        }
        val plain = try {
            val key = keys.key(create = false) ?: return discard(file)
            open(key, aad(service, account), sealed) ?: return discard(file)
        } catch (error: GeneralSecurityException) {
            return loadFailed(file, error)
        } catch (error: ProviderException) {
            return loadFailed(file, error)
        } catch (error: IOException) {
            return loadFailed(file, error)
        }
        val answer = ByteArray(plain.size + 1)
        answer[0] = AppServices.OK.toByte()
        plain.copyInto(answer, 1)
        plain.fill(0)
        return answer
    }

    private fun loadFailed(file: File, error: Exception): ByteArray = when (KeyFailure.of(error)) {
        KeyFailure.INVALIDATED -> {
            keys.reset()
            discard(file)
        }
        KeyFailure.UNREADABLE -> discard(file)
        KeyFailure.UNAVAILABLE -> status(AppServices.NO_KEYSTORE)
    }

    private fun discard(file: File): ByteArray {
        file.delete()
        return status(AppServices.NOT_FOUND)
    }

    private fun write(target: File, bytes: ByteArray) {
        if (!dir.isDirectory && !dir.mkdirs()) throw IOException("cannot create the secure store folder")
        val pending = File.createTempFile("pending", ".tmp", dir)
        try {
            FileOutputStream(pending).use { out ->
                out.write(bytes)
                out.fd.sync()
            }
            Files.move(pending.toPath(), target.toPath(), StandardCopyOption.ATOMIC_MOVE)
        } finally {
            if (pending.exists()) pending.delete()
        }
    }

    companion object {
        const val FOLDER = "native-gpui-secure"
        const val ALIAS = "nativegpui.secure.v1"
        private const val FORMAT: Byte = 1
        private const val TAG_BITS = 128
        private const val TAG_BYTES = TAG_BITS / 8
        private const val TRANSFORMATION = "AES/GCM/NoPadding"
        private const val MAX_FILE_BYTES = 128L * 1024
        private val LOCK = Any()

        /** The item's file: hex SHA-256 of the service, U+001F and the account, in UTF-8. */
        fun fileName(service: String, account: String): String {
            val digest = MessageDigest.getInstance("SHA-256")
            digest.update(service.toByteArray(Charsets.UTF_8))
            digest.update(0x1f)
            digest.update(account.toByteArray(Charsets.UTF_8))
            return digest.digest().joinToString("") { "%02x".format(it) } + ".bin"
        }

        /** The associated data an item is sealed with: the format, service and account. */
        fun aad(service: String, account: String): ByteArray =
            "$ALIAS\u0000$service\u001f$account".toByteArray(Charsets.UTF_8)

        /** Format byte, IV length, IV, then ciphertext and tag. */
        fun seal(key: SecretKey, aad: ByteArray, plain: ByteArray): ByteArray {
            val cipher = Cipher.getInstance(TRANSFORMATION)
            cipher.init(Cipher.ENCRYPT_MODE, key)
            cipher.updateAAD(aad)
            val sealed = cipher.doFinal(plain)
            val iv = cipher.iv
            return byteArrayOf(FORMAT, iv.size.toByte()) + iv + sealed
        }

        /** The plaintext, or `null` when [sealed] is not in this format. */
        fun open(key: SecretKey, aad: ByteArray, sealed: ByteArray): ByteArray? {
            if (sealed.size < 2 || sealed[0] != FORMAT) return null
            val ivLength = sealed[1].toInt()
            if (ivLength !in 12..16 || sealed.size < 2 + ivLength + TAG_BYTES) return null
            val cipher = Cipher.getInstance(TRANSFORMATION)
            cipher.init(Cipher.DECRYPT_MODE, key, GCMParameterSpec(TAG_BITS, sealed, 2, ivLength))
            cipher.updateAAD(aad)
            return cipher.doFinal(sealed, 2 + ivLength, sealed.size - 2 - ivLength)
        }

        private fun status(code: Int) = byteArrayOf(code.toByte())
    }
}

/** What a failure of the key or the cipher means for the store. */
internal enum class KeyFailure {
    /** The key is gone for good: make a new one; what the old one sealed cannot be read. */
    INVALIDATED,

    /** This item does not decrypt under the key: its file is damaged or swapped. */
    UNREADABLE,

    /**
     * Keystore cannot be used now. This may pass (`UnrecoverableKeyException` is reported as a
     * transient Keystore daemon failure on some devices), so the key and every item stay.
     */
    UNAVAILABLE,
    ;

    companion object {
        fun of(error: Exception): KeyFailure = when (error) {
            is KeyPermanentlyInvalidatedException -> INVALIDATED
            is AEADBadTagException -> UNREADABLE
            else -> UNAVAILABLE
        }
    }
}

/**
 * The store's key in Android Keystore: AES-256 for GCM, usable without the user present, with
 * a fresh IV the Keystore picks for every encryption. In StrongBox where the device has it.
 */
internal object KeystoreKeys : SecureStore.Keys {
    private const val PROVIDER = "AndroidKeyStore"

    override fun key(create: Boolean): SecretKey? {
        val store = KeyStore.getInstance(PROVIDER).apply { load(null) }
        (store.getKey(SecureStore.ALIAS, null) as? SecretKey)?.let { return it }
        if (!create) return null
        return try {
            generate(strongBox = true)
        } catch (_: StrongBoxUnavailableException) {
            generate(strongBox = false)
        } catch (_: ProviderException) {
            generate(strongBox = false)
        }
    }

    override fun reset() {
        try {
            KeyStore.getInstance(PROVIDER).apply { load(null) }.deleteEntry(SecureStore.ALIAS)
        } catch (_: GeneralSecurityException) {
        } catch (_: IOException) {
        }
    }

    private fun generate(strongBox: Boolean): SecretKey {
        val spec = KeyGenParameterSpec.Builder(
            SecureStore.ALIAS,
            KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT,
        )
            .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
            .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
            .setKeySize(256)
            .setUserAuthenticationRequired(false)
            .setRandomizedEncryptionRequired(true)
            .setIsStrongBoxBacked(strongBox)
            .build()
        val generator = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, PROVIDER)
        generator.init(spec)
        return generator.generateKey()
    }
}
