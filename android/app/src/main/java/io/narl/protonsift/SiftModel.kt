package io.narl.protonsift

import android.app.Application
import android.os.SystemClock
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.lifecycle.AndroidViewModel
import androidx.lifecycle.viewModelScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import uniffi.sift_bridge.BigChunk
import uniffi.sift_bridge.Crumb
import uniffi.sift_bridge.Duplicates
import uniffi.sift_bridge.MapTile
import uniffi.sift_bridge.Overview
import uniffi.sift_bridge.ScanListener
import uniffi.sift_bridge.Sift
import uniffi.sift_bridge.SiftException
import uniffi.sift_bridge.SignIn
import uniffi.sift_bridge.Status

internal sealed interface Screen {
    data object Starting : Screen
    data class SigningIn(val step: SignIn) : Screen
    data object Locked : Screen
    data object Open : Screen
}

internal enum class Tab { Overview, Map, Chunks, Duplicates }

/** What the pages show of the index. */
internal class Shown(val overview: Overview, val chunks: List<BigChunk>, val duplicates: Duplicates)

internal data class Scanning(val text: String = "Starting", val fraction: Float = -1f)

internal class SiftModel(app: Application) : AndroidViewModel(app) {
    var screen by mutableStateOf<Screen>(Screen.Starting)
        private set
    var shown by mutableStateOf<Shown?>(null)
        private set
    var tab by mutableStateOf(Tab.Overview)
    /** The folder on the map, or `null` for the whole Drive. */
    var folder by mutableStateOf<String?>(null)
        private set
    var scanning by mutableStateOf<Scanning?>(null)
        private set
    var busy by mutableStateOf(false)
        private set
    var problem by mutableStateOf<String?>(null)
    var deviceHasLock by mutableStateOf(true)
        private set

    private var sift: Sift? = null
    private var secrets: KeystoreSecretStore? = null
    private var leaving: Job? = null
    private var leftAt = 0L

    init { start() }

    fun start() = act {
        val (sift, secrets) = SiftRuntime.start(getApplication())
        val status = sift.status()
        this@SiftModel.sift = sift
        this@SiftModel.secrets = secrets
        ({
            deviceHasLock = secrets.deviceHasLock
            when (status) {
                Status.SIGNED_OUT -> screen = Screen.SigningIn(SignIn.Done)
                Status.LOCKED -> { screen = Screen.Locked; unlock() }
                Status.OPEN -> opened()
            }
        })
    }

    /** [answer] is what the step on screen asked for. */
    fun signIn(username: String, password: String, answer: String, withoutLock: Boolean) = act({
        // A code is used up by a try. A mailbox password is not.
        if ((screen as? Screen.SigningIn)?.step != SignIn.MailboxPassword) {
            screen = Screen.SigningIn(SignIn.Done)
        }
    }) {
        secrets?.allowWithoutLock = withoutLock
        val next = need().signIn(username, password, answer)
        ({ if (next == SignIn.Done) opened() else screen = Screen.SigningIn(next) })
    }

    fun cancelSignIn() {
        sift?.cancelSignIn()
        problem = null
        screen = Screen.SigningIn(SignIn.Done)
    }

    fun unlock() = act {
        need().unlock()
        ({ opened() })
    }

    private fun opened() {
        screen = Screen.Open
        scan(fromStart = false)
    }

    fun scan(fromStart: Boolean) = work { sift, listener -> sift.scan(fromStart, listener) }

    /** Read the checksums that duplicates are found by. */
    fun compare() = work { sift, listener -> sift.compare(listener) }

    private fun work(run: (Sift, ScanListener) -> Unit) {
        val sift = sift ?: return
        if (scanning != null) return
        scanning = Scanning()
        problem = null
        viewModelScope.launch {
            val listener = object : ScanListener {
                override fun progress(text: String, fraction: Float) {
                    scanning = scanning?.let { Scanning(text, fraction) }
                }
            }
            val failure = withContext(Dispatchers.IO) {
                // What is known already shows while the scan runs.
                read(sift)?.let(::show)
                runCatching { run(sift, listener) }.exceptionOrNull()
            }
            scanning = null
            if (screen != Screen.Open) return@launch
            if (failure != null && failure !is SiftException.Stopped) problem = said(failure)
            withContext(Dispatchers.IO) { read(sift) }?.let(::show)
        }
    }

    private fun read(sift: Sift): Shown? = runCatching {
        val overview = sift.overview() ?: return@runCatching null
        val duplicates = sift.duplicates() ?: return@runCatching null
        Shown(overview, sift.chunks(System.currentTimeMillis() / 1000), duplicates)
    }.getOrNull()

    private fun show(found: Shown) {
        viewModelScope.launch {
            // Not after a lock that came in between.
            if (screen != Screen.Open) return@launch
            shown = found
            // The folder on the map can be gone after an update.
            if (folder?.let(::trail)?.isEmpty() == true) folder = null
        }
    }

    fun map(width: Float, height: Float): List<MapTile> = sift?.map(folder, width, height).orEmpty()

    fun trail(folder: String): List<Crumb> = sift?.trail(folder).orEmpty()

    /** Show a folder on the map, or the whole Drive. */
    fun enter(next: String?) {
        folder = next
        tab = Tab.Map
    }

    fun stopScan() { sift?.stopScan() }

    private fun closed(next: Screen) {
        shown = null
        folder = null
        tab = Tab.Overview
        screen = next
    }

    fun lock() {
        val sift = sift ?: return
        if (screen != Screen.Open) return
        closed(Screen.Locked)
        viewModelScope.launch(Dispatchers.IO) { sift.lock() }
    }

    fun lockAndWipe() {
        closed(Screen.Locked)
        act { need().lockAndWipe(); ({}) }
    }

    fun signOut() {
        closed(Screen.Locked)
        act { need().signOut(); ({ screen = Screen.SigningIn(SignIn.Done) }) }
    }

    /** The app left the screen. It locks a minute later. */
    fun left() {
        if (SystemPresence.asking) return
        leftAt = SystemClock.elapsedRealtime()
        leaving = viewModelScope.launch {
            delay(GRACE)
            lock()
        }
    }

    /** Android may have frozen the app meanwhile, so the clock decides. */
    fun returned() {
        leaving?.cancel()
        leaving = null
        if (leftAt != 0L && SystemClock.elapsedRealtime() - leftAt >= GRACE) lock()
        leftAt = 0L
        deviceHasLock = secrets?.deviceHasLock ?: true
    }

    private fun need() = sift ?: throw SiftException.Failed("Sift is still starting.")

    /** Run [work] off the main thread, then what it returns on it. */
    private fun act(failed: () -> Unit = {}, work: () -> () -> Unit) {
        if (busy) return
        busy = true
        problem = null
        viewModelScope.launch {
            val result = withContext(Dispatchers.IO) { runCatching(work) }
            busy = false
            result.onSuccess { it() }.onFailure { problem = said(it); failed() }
        }
    }

    private companion object {
        const val GRACE = 60_000L
    }
}

/** Rust's words. Anything else gets none of its details shown. */
internal fun said(error: Throwable): String = when (error) {
    is SiftException.Failed -> error.detail
    is SiftException.Stopped -> error.detail
    is SiftException.SessionEnded -> error.detail
    else -> "Something went wrong. Try again."
}
