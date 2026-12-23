package io.narl.protonsift

import android.app.Activity
import android.hardware.biometrics.BiometricManager.Authenticators
import android.hardware.biometrics.BiometricPrompt
import android.os.CancellationSignal
import java.util.concurrent.CompletableFuture

/** Asks for a fingerprint, a face or the device's PIN. */
internal fun interface Presence {
    /** Blocks until the person answers, so never on the main thread. */
    fun confirm(): Boolean
}

/** The system's prompt, shown over the activity that is on screen. */
internal object SystemPresence : Presence {
    @Volatile var activity: Activity? = null

    /** The PIN screen covers the activity, which must not count as leaving. */
    @Volatile var asking = false
        private set

    override fun confirm(): Boolean {
        val shown = activity ?: return false
        val answer = CompletableFuture<Boolean>()
        asking = true
        try {
            shown.runOnUiThread { ask(shown, answer) }
            return answer.get()
        } finally {
            asking = false
        }
    }

    private fun ask(activity: Activity, answer: CompletableFuture<Boolean>) {
        try {
            BiometricPrompt.Builder(activity)
                .setTitle("Unlock Proton Sift")
                .setAllowedAuthenticators(AUTHENTICATORS)
                .build()
                .authenticate(CancellationSignal(), activity.mainExecutor,
                    object : BiometricPrompt.AuthenticationCallback() {
                        override fun onAuthenticationSucceeded(result: BiometricPrompt.AuthenticationResult) {
                            answer.complete(true)
                        }
                        override fun onAuthenticationError(code: Int, message: CharSequence) {
                            answer.complete(false)
                        }
                    })
        } catch (error: RuntimeException) {
            answer.completeExceptionally(error)
        }
    }

    const val AUTHENTICATORS = Authenticators.BIOMETRIC_STRONG or Authenticators.DEVICE_CREDENTIAL
}
