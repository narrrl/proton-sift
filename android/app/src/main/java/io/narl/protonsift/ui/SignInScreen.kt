package io.narl.protonsift.ui

import android.annotation.SuppressLint
import android.webkit.CookieManager
import android.webkit.JavascriptInterface
import android.webkit.WebResourceRequest
import android.webkit.WebStorage
import android.webkit.WebView
import android.webkit.WebViewClient
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.autofill.ContentType
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentType
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.text.input.VisualTransformation
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.compose.ui.window.Dialog
import uniffi.sift_bridge.SignIn
import uniffi.sift_bridge.isVerificationMessage

@Composable
internal fun SignInScreen(
    step: SignIn, busy: Boolean, problem: String?, deviceHasLock: Boolean,
    submit: (username: String, password: String, answer: String, withoutLock: Boolean) -> Unit,
    cancel: () -> Unit,
) {
    // Not saveable: a password must not reach the saved state on disk.
    var username by remember { mutableStateOf("") }
    var password by remember { mutableStateOf("") }
    var answer by remember(step) { mutableStateOf("") }
    var withoutLock by remember { mutableStateOf(false) }
    val ready = !busy && if (step == SignIn.Done) {
        username.isNotBlank() && password.isNotEmpty() && (deviceHasLock || withoutLock)
    } else answer.isNotBlank()
    val send = { if (ready) submit(username.trim(), password, answer.trim(), withoutLock) }

    Page {
        Title("Sign in to Proton")
        when (step) {
            SignIn.Code -> {
                Note("Enter the code from your authenticator app.")
                Field("Code", answer, keyboard = KeyboardType.Number, send = send) { answer = it }
            }
            SignIn.MailboxPassword -> {
                Note("Your account has a separate mailbox password.")
                // Unlike a code, a password can begin or end with a space.
                Field("Mailbox password", answer, secret = true,
                    send = { if (ready) submit(username.trim(), password, answer, withoutLock) }) { answer = it }
            }
            else -> {
                Note("Sift reads names, sizes and dates. It never downloads your files.")
                Field("Email or username", username, keyboard = KeyboardType.Email,
                    autofill = ContentType.Username, send = send) { username = it }
                Field("Password", password, secret = true,
                    autofill = ContentType.Password, send = send) { password = it }
                if (!deviceHasLock) NoScreenLock(withoutLock) { withoutLock = it }
            }
        }
        Problem(problem)
        Button({
            if (step == SignIn.MailboxPassword) submit(username.trim(), password, answer, withoutLock) else send()
        }, Modifier.fillMaxWidth(), enabled = ready) { Text(if (busy) "Signing in…" else "Continue") }
        if (step != SignIn.Done) TextButton(cancel, enabled = !busy) { Text("Start again") }
        Note("Unofficial app, not made or endorsed by Proton. Your password is not saved.")
    }
    if (step is SignIn.Verification && !busy) {
        Verification(step.url, { submit(username.trim(), password, it, withoutLock) }, cancel)
    }
}

@Composable
private fun NoScreenLock(accepted: Boolean, accept: (Boolean) -> Unit) {
    Text("This phone has no screen lock. Anyone who picks it up can open Sift and see the names of " +
        "everything in your Drive. Set up a screen lock in the phone’s settings first.",
        color = MaterialTheme.colorScheme.error, style = MaterialTheme.typography.bodyLarge)
    Row(Modifier.fillMaxWidth().toggleable(accepted, role = Role.Checkbox, onValueChange = accept),
        verticalAlignment = Alignment.CenterVertically) {
        Checkbox(accepted, null, Modifier.padding(12.dp))
        Text("Continue without a screen lock")
    }
}

@Composable
internal fun Field(
    label: String, value: String, secret: Boolean = false,
    keyboard: KeyboardType = if (secret) KeyboardType.Password else KeyboardType.Text,
    autofill: ContentType? = null, send: () -> Unit = {}, change: (String) -> Unit,
) {
    var reveal by remember(label) { mutableStateOf(false) }
    OutlinedTextField(
        value, change,
        Modifier.fillMaxWidth().semantics { if (autofill != null) contentType = autofill },
        singleLine = true,
        keyboardOptions = KeyboardOptions(keyboardType = keyboard, autoCorrectEnabled = false),
        keyboardActions = KeyboardActions { send() },
        label = { Text(label) },
        shape = MaterialTheme.shapes.small,
        visualTransformation = if (secret && !reveal) PasswordVisualTransformation() else VisualTransformation.None,
        trailingIcon = if (secret) {
            { TextButton({ reveal = !reveal }) { Text(if (reveal) "Hide" else "Show") } }
        } else null,
    )
}

/** Proton's page that tells people from programs. Leaves nothing on disk. */
@SuppressLint("SetJavaScriptEnabled")
@Composable
private fun Verification(url: String, solved: (String) -> Unit, cancel: () -> Unit) {
    Dialog(cancel) {
        AndroidView({ context ->
            WebView(context).apply {
                settings.javaScriptEnabled = true
                settings.domStorageEnabled = true
                settings.allowFileAccess = false
                settings.allowContentAccess = false
                val web = this
                var answered = false
                addJavascriptInterface(object {
                    @JavascriptInterface fun result(message: String) {
                        if (message.length > 32768 || !isVerificationMessage(message)) return
                        web.post {
                            if (!answered && web.url?.startsWith(PAGE) == true) {
                                answered = true
                                solved(message)
                            }
                        }
                    }
                }, "siftVerification")
                webViewClient = object : WebViewClient() {
                    // Stay on Proton's own pages.
                    override fun shouldOverrideUrlLoading(view: WebView, request: WebResourceRequest) =
                        request.url.scheme != "https" || request.url.host?.endsWith(".proton.me") != true
                    override fun onPageFinished(view: WebView, url: String?) {
                        if (url?.startsWith(PAGE) == true) view.evaluateJavascript("""
                            window.addEventListener('message', e => {
                              if (e.origin === location.origin) siftVerification.result(JSON.stringify(e.data))
                            })
                        """, null)
                    }
                }
                loadUrl(url)
            }
        }, Modifier.fillMaxWidth().height(510.dp), onRelease = {
            it.clearCache(true)
            it.destroy()
            WebStorage.getInstance().deleteAllData()
            CookieManager.getInstance().removeAllCookies(null)
        })
    }
}

private const val PAGE = "https://verify.proton.me/"
