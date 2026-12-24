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
import kotlinx.coroutines.withTimeoutOrNull
import uniffi.sift_bridge.Action
import uniffi.sift_bridge.BigChunk
import uniffi.sift_bridge.Crumb
import uniffi.sift_bridge.Duplicates
import uniffi.sift_bridge.EmptyFolders
import uniffi.sift_bridge.Item
import uniffi.sift_bridge.MapTile
import uniffi.sift_bridge.Overview
import uniffi.sift_bridge.Question
import uniffi.sift_bridge.Queue
import uniffi.sift_bridge.ScanListener
import uniffi.sift_bridge.Sift
import uniffi.sift_bridge.SiftException
import uniffi.sift_bridge.SignIn
import uniffi.sift_bridge.Status
import uniffi.sift_bridge.TrashPage

internal sealed interface Screen {
    data object Starting : Screen
    data class SigningIn(val step: SignIn) : Screen
    data object Locked : Screen
    data object Open : Screen
}

internal enum class Tab { Overview, Map, Chunks, Duplicates, Trash }

/** What the pages show of the index. */
internal class Shown(
    val overview: Overview,
    val chunks: List<BigChunk> = emptyList(),
    val duplicates: Duplicates = Duplicates(emptyList(), "", false),
    val trash: TrashPage = TrashPage(emptyList(), "", emptyList()),
    val emptyFolders: EmptyFolders = EmptyFolders(emptyList(), emptyList()),
)

/** An action that waits for an answer. */
internal class Asked(val action: Action, val question: Question)

internal val NOTHING_WAITS = Queue("", "", false, "", false)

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
    /** The question on screen. */
    var asked by mutableStateOf<Asked?>(null)
        private set
    /** The actions that wait, and what was done. */
    var queue by mutableStateOf(NOTHING_WAITS)
        private set
    /** Whether waiting actions are being done. */
    var working by mutableStateOf(false)
        private set
    /** An answer that is not about an action. */
    var notice by mutableStateOf<String?>(null)
    /** The file chosen on the map. */
    var chosen by mutableStateOf<String?>(null)
    /** What was picked on the map to go together, or `null` when nothing is being picked. */
    var picked by mutableStateOf<Set<String>?>(null)
        private set
    /** What is on its way to another folder. */
    var moving by mutableStateOf<String?>(null)
    /** Copies whose tick was changed by hand. */
    var flipped by mutableStateOf(emptySet<String>())
        private set
    var deviceHasLock by mutableStateOf(true)
        private set

    private var sift: Sift? = null
    private var secrets: KeystoreSecretStore? = null
    private var leaving: Job? = null
    private var leftAt = 0L
    /** The folders down to the one on the map, itself included. */
    private var way = emptyList<String>()
    /** So that an older state never replaces a newer one. */
    private val inOrder = Dispatchers.IO.limitedParallelism(1)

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

    /** Do it, after a question where one is needed. */
    fun ask(action: Action) {
        val question = sift?.question(action)
        if (question == null) perform(action) else asked = Asked(action, question)
    }

    fun answer(yes: Boolean) {
        val action = asked?.action
        asked = null
        if (yes && action != null) perform(action)
    }

    private fun perform(action: Action) {
        chosen = null
        picked = null
        if (action is Action.Move) moving = null
        change { it.add(action) }
    }

    fun undo() = change { it.undo() }

    fun dismiss() = change { it.dismiss() }

    fun forgetWaiting() = change { it.forgetWaiting() }

    fun tryAgain() = change {}

    /** Change what waits, show it at once, and see that it gets done. */
    private fun change(what: (Sift) -> Unit) {
        val sift = sift ?: return
        notice = null
        viewModelScope.launch {
            withContext(inOrder) { runCatching { what(sift) } }.onFailure { problem = said(it) }
            refresh(sift)
            if (working || screen != Screen.Open) return@launch
            working = true
            var failed = false
            do {
                val step = withContext(Dispatchers.IO) { runCatching { sift.work() } }
                refresh(sift)
                // Something new can have been added since it failed. That is
                // worth one more try.
                val again = if (step.isSuccess) step.getOrThrow() else !failed && !queue.paused
                failed = step.isFailure
            } while (screen == Screen.Open && (again || !failed && queue.waiting.isNotEmpty()))
            working = false
        }
    }

    private suspend fun refresh(sift: Sift) {
        val (queue, found) = withContext(inOrder) { sift.queue() to read(sift) }
        if (screen != Screen.Open) return
        this.queue = queue
        found?.let(::show)
    }

    /** Look for older versions of a file, and ask whether they can go. */
    fun findVersions(file: String) = act {
        val found = need().findVersions(file)
        ({
            if (screen == Screen.Open) {
                if (found == null) notice = "This file has no older versions." else ask(found)
            }
        })
    }

    /** Pick several things on the map, starting with the chosen file. */
    fun startPicking() {
        picked = setOfNotNull(chosen)
        chosen = null
    }

    fun stopPicking() { picked = null }

    /** Pick this one too, or no longer. */
    fun pick(id: String) {
        if (picked == null) startPicking() else if (id in picked.orEmpty()) {
            picked = picked.orEmpty() - id
            return
        }
        picked = picked.orEmpty() + id
    }

    /** What was picked, in words. */
    fun picked(ids: Set<String>): String = sift?.picked(ids.toList()).orEmpty()

    fun flip(copy: String) { flipped = if (copy in flipped) flipped - copy else flipped + copy }

    fun item(id: String): Item? = sift?.item(id)

    fun canMove(id: String, to: String): Boolean = sift?.canMove(id, to) == true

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
            // What is known already shows while the scan runs.
            refresh(sift)
            val failure = withContext(Dispatchers.IO) { runCatching { run(sift, listener) }.exceptionOrNull() }
            scanning = null
            if (screen != Screen.Open) return@launch
            if (failure != null && failure !is SiftException.Stopped) problem = said(failure)
            refresh(sift)
        }
    }

    private fun read(sift: Sift): Shown? = runCatching {
        val overview = sift.overview() ?: return@runCatching null
        val duplicates = sift.duplicates() ?: return@runCatching null
        val trash = sift.trash() ?: return@runCatching null
        Shown(overview, sift.chunks(System.currentTimeMillis() / 1000), duplicates, trash, sift.emptyFolders())
    }.getOrNull()

    private fun show(found: Shown) {
        shown = found
        // The folder on the map can be gone after an update, or in the trash.
        val next = sift?.nearest(way)
        if (next != folder) {
            folder = next
            chosen = null
            picked = null
        }
        way = next?.let(::trail).orEmpty().map { it.id }
        picked = picked?.filterTo(mutableSetOf()) { item(it)?.canTrash == true }
    }

    fun map(width: Float, height: Float): List<MapTile> = sift?.map(folder, width, height).orEmpty()

    fun trail(folder: String): List<Crumb> = sift?.trail(folder).orEmpty()

    /** Show a folder on the map, or the whole Drive. */
    fun enter(next: String?) {
        folder = next
        way = next?.let(::trail).orEmpty().map { it.id }
        chosen = null
        picked = null
        tab = Tab.Map
    }

    fun stopScan() { sift?.stopScan() }

    private fun closed(next: Screen) {
        shown = null
        folder = null
        way = emptyList()
        asked = null
        queue = NOTHING_WAITS
        notice = null
        chosen = null
        picked = null
        moving = null
        flipped = emptySet()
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

    /**
     * The app left the screen. It locks a minute later, or once what waits is
     * done, which does not take much longer.
     */
    fun left() {
        if (SystemPresence.asking) return
        leftAt = SystemClock.elapsedRealtime()
        leaving = viewModelScope.launch {
            delay(GRACE)
            withTimeoutOrNull(GRACE) { while (working) delay(500) }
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
