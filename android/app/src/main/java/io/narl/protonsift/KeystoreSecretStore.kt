package io.narl.protonsift

import android.app.KeyguardManager
import android.content.Context
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyPermanentlyInvalidatedException
import android.security.keystore.KeyProperties
import android.security.keystore.UserNotAuthenticatedException
import android.util.Base64
import java.security.KeyStore
import java.security.UnrecoverableKeyException
import javax.crypto.AEADBadTagException
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec
import uniffi.sift_bridge.SecretStore
import uniffi.sift_bridge.SiftException

/**
 * Secrets, encrypted with keys that never leave the Android Keystore.
 *
 * Protected secrets use a key that works only for a few seconds after a
 * fingerprint, a face or the device's PIN. A phone without a screen lock has
 * no such key. There they use the ordinary one, and only after the person
 * agreed to it on the sign-in screen.
 *
 * Every failure leaves as a [SiftException]: Rust knows no other.
 *
 * Adapted from Proton Read and Proton Stream. See NOTICE.md.
 */
internal class KeystoreSecretStore(
    context: Context,
    private val presence: Presence = SystemPresence,
) : SecretStore {
    private val preferences = context.getSharedPreferences("secrets", Context.MODE_PRIVATE)
    private val keyguard = context.getSystemService(KeyguardManager::class.java)
    private val keyStore = KeyStore.getInstance("AndroidKeyStore").apply { load(null) }

    val deviceHasLock get() = keyguard.isDeviceSecure

    /** Set by the person, for a phone without a screen lock. */
    @Volatile var allowWithoutLock = false

    private enum class Guard(val alias: String, val mark: Char) {
        Open("sift-open-v1", 'o'),
        Presence("sift-presence-v1", 'p'),
    }

    override fun get(name: String, `protected`: Boolean): String? = bridging {
        val stored = preferences.getString(name, null) ?: return@bridging null
        val guard = Guard.entries.firstOrNull { it.mark == stored.firstOrNull() } ?: return@bridging null
        val value = try {
            confirmed(guard) { open(guard, stored.drop(1)) }
        } catch (_: KeyPermanentlyInvalidatedException) {
            // The screen lock was removed. What the key sealed is lost for good.
            null
        } catch (_: UnrecoverableKeyException) {
            null
        } catch (_: AEADBadTagException) {
            null
        } ?: return@bridging null
        // The phone got a screen lock since: use it from now on.
        if (`protected` && guard == Guard.Open && deviceHasLock) put(name, value, Guard.Presence)
        value
    }

    override fun set(name: String, value: String, `protected`: Boolean) = bridging {
        val guard = when {
            !`protected` -> Guard.Open
            deviceHasLock -> Guard.Presence
            allowWithoutLock -> Guard.Open
            else -> throw SiftException.Failed("Set up a screen lock on this phone first.")
        }
        put(name, value, guard)
    }

    override fun delete(name: String, `protected`: Boolean) = bridging {
        check(preferences.edit().remove(name).commit())
        // With nothing left to open, the keys go too.
        if (preferences.all.isEmpty()) Guard.entries.forEach { keyStore.deleteEntry(it.alias) }
    }

    private fun put(name: String, value: String, guard: Guard) {
        val sealed = try {
            confirmed(guard) { seal(guard, value) }
        } catch (_: KeyPermanentlyInvalidatedException) {
            // Whatever the old key sealed is lost already.
            keyStore.deleteEntry(guard.alias)
            confirmed(guard) { seal(guard, value) }
        }
        check(preferences.edit().putString(name, guard.mark + sealed).commit())
    }

    private fun seal(guard: Guard, value: String): String {
        val cipher = Cipher.getInstance(TRANSFORMATION)
        cipher.init(Cipher.ENCRYPT_MODE, key(guard))
        return Base64.encodeToString(cipher.iv + cipher.doFinal(value.toByteArray()), Base64.NO_WRAP)
    }

    /** `null` when the key is gone: a new one would not open it either. */
    private fun open(guard: Guard, sealed: String): String? {
        val key = keyStore.getKey(guard.alias, null) ?: return null
        val payload = Base64.decode(sealed, Base64.NO_WRAP)
        if (payload.size <= IV_SIZE) return null
        val cipher = Cipher.getInstance(TRANSFORMATION)
        cipher.init(Cipher.DECRYPT_MODE, key, GCMParameterSpec(128, payload, 0, IV_SIZE))
        return String(cipher.doFinal(payload, IV_SIZE, payload.size - IV_SIZE))
    }

    /** Run [work], asking for presence when its key demands it. */
    private fun <T> confirmed(guard: Guard, work: () -> T): T = try {
        work()
    } catch (error: UserNotAuthenticatedException) {
        if (guard != Guard.Presence || !presence.confirm()) throw SiftException.Failed("Not unlocked.")
        work()
    }

    private fun key(guard: Guard): SecretKey {
        (keyStore.getKey(guard.alias, null) as? SecretKey)?.let { return it }
        val spec = KeyGenParameterSpec.Builder(
            guard.alias, KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT)
            .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
            .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
            .setKeySize(256)
        if (guard == Guard.Presence) {
            spec.setUserAuthenticationRequired(true).setUserAuthenticationParameters(
                PRESENCE_SECONDS, KeyProperties.AUTH_BIOMETRIC_STRONG or KeyProperties.AUTH_DEVICE_CREDENTIAL)
        }
        return KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, "AndroidKeyStore").run {
            init(spec.build())
            generateKey()
        }
    }

    private fun <T> bridging(work: () -> T): T = try {
        work()
    } catch (error: SiftException) {
        throw error
    } catch (_: Exception) {
        throw SiftException.Failed("This phone’s key store did not answer. Try again.")
    }

    private companion object {
        const val TRANSFORMATION = "AES/GCM/NoPadding"
        const val IV_SIZE = 12
        /** Enough for one unlock to read both protected secrets. */
        const val PRESENCE_SECONDS = 10
    }
}
