package io.narl.protonsift

import androidx.compose.foundation.layout.Column
import androidx.compose.runtime.mutableStateOf
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.test.*
import androidx.compose.ui.test.junit4.v2.createComposeRule
import io.narl.protonsift.ui.Ask
import io.narl.protonsift.ui.DuplicatesPage
import io.narl.protonsift.ui.Field
import io.narl.protonsift.ui.MapPage
import io.narl.protonsift.ui.OverviewPage
import io.narl.protonsift.ui.PickedBar
import io.narl.protonsift.ui.QueueCard
import io.narl.protonsift.ui.SignInScreen
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import uniffi.sift_bridge.Action
import uniffi.sift_bridge.Crumb
import uniffi.sift_bridge.DuplicateCopy
import uniffi.sift_bridge.DuplicateSet
import uniffi.sift_bridge.Duplicates
import uniffi.sift_bridge.MapTile
import uniffi.sift_bridge.Overview
import uniffi.sift_bridge.Place
import uniffi.sift_bridge.PlaceKind
import uniffi.sift_bridge.Question
import uniffi.sift_bridge.Queue
import uniffi.sift_bridge.SignIn
import uniffi.sift_bridge.Usage

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class ScreensTest {
    @get:Rule val compose = createComposeRule()

    @Test fun aPasswordIsMaskedAndKeptExactly() {
        val password = mutableStateOf("")
        compose.setContent { Field("Password", password.value, true) { password.value = it } }
        val field = compose.onNode(hasSetTextAction())
        val example = "  Aa!+12 b  "
        field.performTextInput(example)
        fun shown() = field.fetchSemanticsNode().config[SemanticsProperties.EditableText].text
        assertEquals("•".repeat(example.length), shown())
        compose.onNodeWithText("Show").performClick()
        assertEquals(example, shown())
        compose.runOnIdle { assertEquals(example, password.value) }
    }

    @Test fun withoutAScreenLockSignInNeedsConsent() {
        val sent = mutableListOf<List<Any>>()
        compose.setContent {
            SignInScreen(SignIn.Done, busy = false, problem = null, deviceHasLock = false,
                submit = { user, password, _, withoutLock -> sent += listOf(user, password, withoutLock) },
                cancel = {})
        }
        compose.onNodeWithText("Email or username").performTextInput("alice ")
        compose.onNodeWithText("Password").performTextInput(" pass ")
        compose.onNodeWithText("Continue").performScrollTo().assertIsNotEnabled()
        compose.onNodeWithText("Continue without a screen lock").performScrollTo().performClick()
        compose.onNodeWithText("Continue").performScrollTo().performClick()
        assertEquals(listOf(listOf<Any>("alice", " pass ", true)), sent)
    }

    private val warning = "3 items could not be read"
    private val overview = Overview("1 GB", "2 GB", "10 GB", .2f,
        listOf(Place("a", PlaceKind.LINUX, Usage("laptop", "1 GB", "12 files", 1f))), emptyList(), warning, 0)

    @Test fun anIncompleteOverviewSaysSoAndAPlaceOpens() {
        val entered = mutableListOf<String>()
        compose.setContent { Column { OverviewPage(overview) { entered += it } } }
        compose.onNodeWithText(warning).assertExists()
        compose.onNodeWithText("laptop").performClick()
        assertEquals(listOf("a"), entered)
    }

    @Test fun foldersOnTheMapOpenAndFilesAreChosen() {
        val pressed = mutableListOf<String?>()
        val tiles = listOf(MapTile("inner", true, "Films", "2 GB", 0f, 0f, 100f, 100f),
            MapTile("iso", false, "a.iso", "1 GB", 100f, 0f, 100f, 100f),
            MapTile(null, false, "12 more", "1 MB", 200f, 0f, 100f, 100f))
        compose.setContent {
            Column {
                MapPage(Shown(overview), "a", null, null, { listOf(Crumb("a", "laptop")) }, { _, _ -> tiles },
                    enter = { pressed += it }, choose = { pressed += "chosen $it" }, pick = {}, canPick = false) {}
            }
        }
        compose.onNodeWithText("12 more").assertHasNoClickAction()
        compose.onNodeWithText("a.iso").performClick()
        compose.onNodeWithText("Films").performClick()
        compose.onNodeWithText("Drive").performClick()
        assertEquals(listOf("chosen iso", "inner", null), pressed)
    }

    @Test fun severalThingsOnTheMapArePickedAndGoTogether() {
        val picked = mutableStateOf<Set<String>?>(null)
        val entered = mutableListOf<String?>()
        val asked = mutableListOf<Action>()
        val tiles = listOf(MapTile("inner", true, "Films", "2 GB", 0f, 0f, 100f, 100f),
            MapTile("iso", false, "a.iso", "1 GB", 100f, 0f, 100f, 100f))
        compose.setContent {
            Column {
                MapPage(Shown(overview), "a", null, picked.value, { listOf(Crumb("a", "laptop")) }, { _, _ -> tiles },
                    enter = { entered += it }, choose = {}, canPick = true, pick = {
                        val now = picked.value.orEmpty()
                        picked.value = if (it in now) now - it else now + it
                    }) {
                    picked.value?.let { PickedBar("${it.size} items", it, true, { asked += it }) { picked.value = null } }
                }
            }
        }
        val films = compose.onNodeWithText("Films")
        val iso = compose.onNodeWithText("a.iso")
        films.performTouchInput { longClick() }
        films.assertIsSelected()
        // Now a press picks, also on a folder, and holding never drops.
        iso.assertIsNotSelected().performClick()
        iso.performTouchInput { longClick() }
        iso.assertIsSelected()
        compose.onNodeWithText("Move to trash").performClick()
        films.performClick()
        iso.performClick()
        compose.onNodeWithText("Move to trash").assertIsNotEnabled()
        compose.onNodeWithText("Cancel").performClick()
        films.performClick()
        assertEquals(listOf<Action>(Action.Trash(listOf("inner", "iso"))), asked)
        assertEquals(listOf<String?>("inner"), entered)
    }

    @Test fun oneCopyAlwaysStays() {
        val asked = mutableListOf<Action>()
        val flipped = mutableStateOf(emptySet<String>())
        val set = DuplicateSet("a.mp4", listOf(DuplicateCopy("a", "a.mp4", "My files", false),
            DuplicateCopy("b", "b.mp4", "My files", true)), "It is the oldest.", "1 GB")
        compose.setContent {
            Column {
                DuplicatesPage(Duplicates(listOf(set), "1 file", false), true, flipped.value,
                    { flipped.value = if (it in flipped.value) flipped.value - it else flipped.value + it },
                    { asked += it }, {})
            }
        }
        val first = compose.onNodeWithText("My files › a.mp4", substring = true)
        val second = compose.onNodeWithText("My files › b.mp4")
        first.assertIsNotEnabled()
        compose.onNodeWithText("Move 1 copy to the trash").performClick()
        // Without the tick on the second, the first can go instead.
        second.performClick()
        compose.onNodeWithText("Move 1 copy to the trash").assertDoesNotExist()
        first.assertIsEnabled().performClick()
        second.assertIsNotEnabled()
        compose.onNodeWithText("Move 1 copy to the trash").performClick()
        assertEquals(listOf<Action>(Action.TrashCopies(listOf("b")), Action.TrashCopies(listOf("a"))), asked)
    }

    @Test fun aQuestionIsAnsweredOnce() {
        val answers = mutableListOf<Boolean>()
        compose.setContent { Ask(Question("Delete “a” for good?", "Nothing can bring it back.", "Delete for good", true)) { answers += it } }
        compose.onNodeWithText("Nothing can bring it back.").assertExists()
        compose.onNodeWithText("Delete for good").performClick()
        compose.onNodeWithText("Cancel").performClick()
        assertEquals(listOf(true, false), answers)
    }

    @Test fun whatWaitsBlocksNothingAndCanBeTriedAgain() {
        val pressed = mutableListOf<String>()
        val queue = mutableStateOf(Queue("Moving 3 items to the trash", "Moved 2 items to the trash.", true, "", false))
        compose.setContent {
            Column {
                QueueCard(queue.value, true, { pressed += "undo" }, { pressed += "close" }, { pressed += "again" },
                    { pressed += "leave" })
            }
        }
        compose.onNodeWithText("Moving 3 items to the trash").assertExists()
        compose.onNodeWithText("Try again").assertDoesNotExist()
        compose.onNodeWithText("Undo").performClick()

        queue.value = Queue("Moving 3 items to the trash", "", false, "Proton can’t be reached.", true)
        compose.onNodeWithText("Undo").assertDoesNotExist()
        compose.onNodeWithText("Proton can’t be reached.").assertExists()
        // Not while the last try still runs.
        compose.onNodeWithText("Try again").assertIsNotEnabled()
        assertEquals(listOf("undo"), pressed)
    }
}
