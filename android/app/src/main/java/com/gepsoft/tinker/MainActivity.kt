package com.gepsoft.tinker

import android.os.Build
import android.os.Bundle
import android.view.KeyEvent
import androidx.activity.ComponentActivity
import androidx.activity.viewModels
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.dynamicDarkColorScheme
import androidx.compose.material3.dynamicLightColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.WindowInsetsControllerCompat
import androidx.lifecycle.viewmodel.compose.viewModel

class MainActivity : ComponentActivity() {
    private val model: AppModel by viewModels()

    /** Ctrl + / Ctrl − / Ctrl 0 zoom the stage's apps (as the desktop's View menu), wherever the focus is. */
    override fun dispatchKeyEvent(event: KeyEvent): Boolean {
        if (event.isCtrlPressed && !event.isAltPressed) {
            val dir = when (event.keyCode) {
                KeyEvent.KEYCODE_EQUALS, KeyEvent.KEYCODE_PLUS, KeyEvent.KEYCODE_NUMPAD_ADD -> 1
                KeyEvent.KEYCODE_MINUS, KeyEvent.KEYCODE_NUMPAD_SUBTRACT -> -1
                KeyEvent.KEYCODE_0, KeyEvent.KEYCODE_NUMPAD_0 -> 0
                else -> null
            }
            if (dir != null && model.phase == AppModel.Phase.Ready) {
                if (event.action == KeyEvent.ACTION_DOWN && event.repeatCount == 0) {
                    model.show(tr("Zoom %lld%%", Math.round(StageZoom.step(dir) * 100)))
                }
                return true
            }
        }
        if (event.isCtrlPressed && event.keyCode == KeyEvent.KEYCODE_TAB && model.phase == AppModel.Phase.Ready && model.wideScreen) {
            if (event.action == KeyEvent.ACTION_DOWN) model.workbench.cycle(back = event.isShiftPressed)
            return true
        }
        if (fullScreenKey(event)) return true
        return super.dispatchKeyEvent(event)
    }

    /** F11 goes in and out of full screen when there is an app on screen (as on the desktop), Esc leaves it. */
    private fun fullScreenKey(event: KeyEvent): Boolean {
        val workbench = model.workbench
        val leaving = PageFullScreen.active || workbench.fullScreen
        val entering = model.phase == AppModel.Phase.Ready && workbench.stageOnScreen(model)?.shown != null
        val handled = when (event.keyCode) {
            KeyEvent.KEYCODE_ESCAPE -> leaving
            KeyEvent.KEYCODE_F11 -> leaving || entering
            else -> false
        }
        if (handled && event.action == KeyEvent.ACTION_DOWN && event.repeatCount == 0) {
            if (PageFullScreen.active) PageFullScreen.exit() else workbench.fullScreen = !workbench.fullScreen
        }
        return handled
    }

    override fun onDestroy() {
        PageFullScreen.release(this)
        super.onDestroy()
    }

    override fun onStart() {
        super.onStart()
        TurnNotice.visible = true
    }

    // Back to the front (from Play's purchase sheet, say): the credit again, and any purchase still to send.
    override fun onResume() {
        super.onResume()
        if (model.phase == AppModel.Phase.Ready) {
            model.credit.resumed()
            // The server's model login again, which may have failed at launch or changed since.
            model.launch { model.refreshModelLogin() }
        }
    }

    override fun onStop() {
        TurnNotice.visible = false
        super.onStop()
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        Permissions.register(this)
        PageFullScreen.register(this)
        Motion.load(this)
        setContent {
            val model: AppModel = viewModel()
            // Full screen: the system bars step aside; a swipe from the edge shows them for a moment.
            val hideBars = model.workbench.fullScreen || PageFullScreen.active
            LaunchedEffect(hideBars) {
                val bars = WindowCompat.getInsetsController(window, window.decorView)
                bars.systemBarsBehavior = WindowInsetsControllerCompat.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE
                if (hideBars) bars.hide(WindowInsetsCompat.Type.systemBars()) else bars.show(WindowInsetsCompat.Type.systemBars())
            }
            TinkerTheme(model) {
                Surface(Modifier.fillMaxSize(), color = MaterialTheme.colorScheme.background) {
                    RootView(model)
                }
            }
        }
    }
}

/** Tinker's screens in the chosen theme's colours (ThemedApp in Themes.swift); the
 *  system's colours when the theme has none to take. */
@Composable
fun TinkerTheme(model: AppModel, content: @Composable () -> Unit) {
    val dark = isSystemInDarkTheme()
    val context = LocalContext.current
    val scheme = model.themes.current?.colorScheme(dark) ?: when {
        Build.VERSION.SDK_INT >= Build.VERSION_CODES.S ->
            if (dark) dynamicDarkColorScheme(context) else dynamicLightColorScheme(context)
        dark -> darkColorScheme()
        else -> lightColorScheme()
    }
    val fire = model.themes.current?.fireColors(dark) ?: FireColors.default(dark)
    MaterialTheme(colorScheme = scheme) {
        androidx.compose.runtime.CompositionLocalProvider(LocalFireColors provides fire, content = content)
    }
}

@Composable
fun RootView(model: AppModel) {
    when (model.phase) {
        AppModel.Phase.Loading -> Box(Modifier.fillMaxSize(), Alignment.Center) { CircularProgressIndicator() }
        // With its messages, such as "Your account was deleted." after My account signs out.
        AppModel.Phase.SignedOut -> Box(Modifier.fillMaxSize()) {
            LoginScreen(model)
            ToastHost(model, Modifier.align(Alignment.BottomCenter))
        }
        AppModel.Phase.Ready -> MainScreen(model)
    }
    ApprovalDialog(model)
    // Apps people send arrive in the inbox of a server library (InboxWatch).
    androidx.compose.runtime.LaunchedEffect(model.phase, model.onDevice) {
        if (model.phase == AppModel.Phase.Ready && !model.onDevice) model.watchInbox()
    }
    androidx.compose.runtime.LaunchedEffect(model.phase, model.onDevice) {
        if (model.phase == AppModel.Phase.Ready && !model.onDevice) model.watchCapabilities()
    }
}
