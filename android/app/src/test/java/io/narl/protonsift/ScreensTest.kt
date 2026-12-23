package io.narl.protonsift

import androidx.compose.foundation.layout.Column
import androidx.compose.runtime.mutableStateOf
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.test.*
import androidx.compose.ui.test.junit4.v2.createComposeRule
import io.narl.protonsift.ui.Field
import io.narl.protonsift.ui.MapPage
import io.narl.protonsift.ui.OverviewPage
import io.narl.protonsift.ui.SignInScreen
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import uniffi.sift_bridge.Crumb
import uniffi.sift_bridge.Duplicates
import uniffi.sift_bridge.MapTile
import uniffi.sift_bridge.Overview
import uniffi.sift_bridge.Place
import uniffi.sift_bridge.PlaceKind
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

    @Test fun onlyFoldersOnTheMapCanBeEntered() {
        val entered = mutableListOf<String?>()
        val tiles = listOf(MapTile("inner", "Films", "2 GB", 0f, 0f, 100f, 100f),
            MapTile(null, "a.iso", "1 GB", 100f, 0f, 100f, 100f))
        compose.setContent {
            Column {
                MapPage(Shown(overview, emptyList(), Duplicates(emptyList(), "", false)), "a", { listOf(Crumb("a", "laptop")) }, { _, _ -> tiles }) {
                    entered += it
                }
            }
        }
        compose.onNodeWithText("a.iso").assertHasNoClickAction()
        compose.onNodeWithText("Films").performClick()
        compose.onNodeWithText("Drive").performClick()
        assertEquals(listOf("inner", null), entered)
    }
}
