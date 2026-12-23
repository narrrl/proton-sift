package io.narl.protonsift

import android.content.Context
import uniffi.sift_bridge.Sift

/** The one [Sift] of the process, which holds the session and the index. */
internal object SiftRuntime {
    private external fun initTls(context: Context): Boolean
    private var started: Pair<Sift, KeystoreSecretStore>? = null

    /** Reads the disk, so not on the main thread. */
    @Synchronized fun start(context: Context): Pair<Sift, KeystoreSecretStore> = started ?: run {
        val app = context.applicationContext
        System.loadLibrary("sift_bridge")
        check(initTls(app)) { "Android certificate verifier unavailable" }
        val secrets = KeystoreSecretStore(app)
        (Sift(app.noBackupFilesDir.path, secrets) to secrets).also { started = it }
    }
}
