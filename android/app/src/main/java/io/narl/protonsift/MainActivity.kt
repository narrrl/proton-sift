package io.narl.protonsift

import android.os.Bundle
import android.view.WindowManager
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.activity.viewModels
import io.narl.protonsift.ui.SiftApp
import io.narl.protonsift.ui.theme.SiftTheme

class MainActivity : ComponentActivity() {
    private val model: SiftModel by viewModels()

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        // No screenshots, no preview in the recent apps.
        window.setFlags(WindowManager.LayoutParams.FLAG_SECURE, WindowManager.LayoutParams.FLAG_SECURE)
        enableEdgeToEdge()
        SystemPresence.activity = this
        setContent { SiftTheme { SiftApp(model) } }
    }

    override fun onStart() {
        super.onStart()
        SystemPresence.activity = this
        model.returned()
    }

    override fun onStop() {
        if (!isChangingConfigurations) model.left()
        super.onStop()
    }

    override fun onDestroy() {
        if (SystemPresence.activity === this) SystemPresence.activity = null
        super.onDestroy()
    }
}
