package io.narl.protonsift.ui

import android.app.Activity
import android.view.WindowManager
import androidx.compose.foundation.Image
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import io.narl.protonsift.R
import io.narl.protonsift.Screen
import io.narl.protonsift.SiftModel

@Composable
internal fun SiftApp(model: SiftModel) {
    KeepScreenOn(model.scanning != null || model.working)
    Surface(Modifier.fillMaxSize(), color = MaterialTheme.colorScheme.background) {
        when (val screen = model.screen) {
            Screen.Starting -> Page {
                if (model.problem == null) CircularProgressIndicator()
                else {
                    Problem(model.problem)
                    Button({ model.start() }) { Text("Try again") }
                }
            }
            is Screen.SigningIn -> SignInScreen(screen.step, model.busy, model.problem, model.deviceHasLock,
                submit = model::signIn, cancel = model::cancelSignIn)
            Screen.Locked -> LockedScreen(model.busy, model.problem, model::unlock, model::signOut)
            Screen.Open -> MainScreen(model)
        }
    }
}

/** A first scan can take longer than the screen stays on. */
@Composable
private fun KeepScreenOn(on: Boolean) {
    val window = (LocalView.current.context as? Activity)?.window ?: return
    DisposableEffect(on) {
        if (on) window.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
        onDispose { window.clearFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON) }
    }
}

/** A centred column that scrolls above the keyboard. */
@Composable
internal fun Page(content: @Composable ColumnScope.() -> Unit) {
    Box(Modifier.fillMaxSize().safeDrawingPadding(), Alignment.Center) {
        Column(
            Modifier.widthIn(max = 420.dp).verticalScroll(rememberScrollState()).padding(24.dp),
            verticalArrangement = Arrangement.spacedBy(16.dp),
            horizontalAlignment = Alignment.CenterHorizontally,
            content = content,
        )
    }
}

@Composable
internal fun Title(text: String) {
    Image(painterResource(R.drawable.ic_sift_mark), null, Modifier.size(64.dp))
    Text(text, style = MaterialTheme.typography.displayMedium, textAlign = TextAlign.Center)
}

@Composable
internal fun Note(text: String, modifier: Modifier = Modifier) =
    Text(text, modifier, color = MaterialTheme.colorScheme.onSurfaceVariant,
        style = MaterialTheme.typography.bodyLarge)

@Composable
internal fun Problem(text: String?) {
    if (text != null) Text(text, Modifier.fillMaxWidth(), color = MaterialTheme.colorScheme.error,
        style = MaterialTheme.typography.bodyLarge)
}

@Composable
internal fun LockedScreen(busy: Boolean, problem: String?, unlock: () -> Unit, signOut: () -> Unit) = Page {
    Title("Sift is locked")
    Note("Your index is encrypted, and its key is not in memory.")
    Problem(problem)
    Button(unlock, Modifier.fillMaxWidth(), enabled = !busy) { Text("Unlock") }
    TextButton(signOut, enabled = !busy) { Text("Sign out") }
}
