package com.gepsoft.tinker

import android.annotation.SuppressLint
import android.content.Context
import android.webkit.JavascriptInterface
import android.webkit.WebResourceError
import android.webkit.WebResourceRequest
import android.webkit.WebResourceResponse
import android.webkit.WebView
import android.webkit.WebViewClient
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.viewinterop.AndroidView
import androidx.webkit.WebViewAssetLoader
import kotlinx.coroutines.delay
import java.util.concurrent.atomic.AtomicBoolean

private const val INTRO_DELAY_MS = 500L // the empty screen, before the intro (onboarding.js)
private const val INTRO_START_LIMIT_MS = 8000L // the page has not begun by then: on to the app without it

/** What covers the screen at the start: the intro, then the tutorial if the person asked to be shown around. */
object Onboarding {
    var intro by mutableStateOf(false)
    var tutorial by mutableStateOf(false)
}

/**
 * The first start (the desktop's maybeStartTour and introThenTour, ui/js/onboarding.js): the big animation once, then
 * what the person picked at its end, the tour with its tutorial or the plain screen. Not for someone already past the
 * welcome tour. Something already on the stage keeps the screen, as on the desktop.
 */
@Composable
fun OnboardingHost(model: AppModel) {
    val context = LocalContext.current
    LaunchedEffect(Unit) {
        val prefs = context.getSharedPreferences("tinker", Context.MODE_PRIVATE)
        if (prefs.getBoolean("intro", false)) return@LaunchedEffect
        if (!model.welcomed) delay(INTRO_DELAY_MS)
        prefs.edit().putBoolean("intro", true).apply()
        if (!model.welcomed && model.workbench.stageOnScreen(model)?.isIdle == true) Onboarding.intro = true
    }
    if (Onboarding.intro) {
        IntroView { pick ->
            Onboarding.intro = false
            when (pick) {
                "tour" -> {
                    model.welcome(done = false)
                    Onboarding.tutorial = true
                }
                "skip" -> model.welcome(done = true)
            }
        }
    }
    if (Onboarding.tutorial) TutorialView(model) { Onboarding.tutorial = false }
}

/**
 * The desktop's intro itself (ui/js/intro.js, intro-orb.js, css/intro.css, copied by the Gradle task `copyIntro`), in
 * a page of its own (android/intro-shell). It ends with "tour" or "skip", or "" when it could not play. Back does what
 * Esc does on the desktop: to the last screen, then Skip for now.
 */
@SuppressLint("SetJavaScriptEnabled")
@Composable
private fun IntroView(done: (String) -> Unit) {
    val dark = isSystemInDarkTheme()
    val reduced = Motion.reduced
    val latest by rememberUpdatedState(done)
    val began = remember { AtomicBoolean(false) }
    val ended = remember { AtomicBoolean(false) }
    val end = remember { { pick: String -> if (ended.compareAndSet(false, true)) latest(pick) } }
    var web by remember { mutableStateOf<WebView?>(null) }
    BackHandler {
        if (began.get()) web?.evaluateJavascript("document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape' }))", null)
        else end("")
    }
    LaunchedEffect(Unit) {
        delay(INTRO_START_LIMIT_MS)
        if (!began.get()) end("")
    }
    // intro.css's --bg, under the system bars.
    val background = if (dark) Color(0xFF0E0E0F) else Color(0xFFEEE9E2)
    Box(
        Modifier.fillMaxSize().background(background)
            .clickable(remember { MutableInteractionSource() }, indication = null) { }
            .windowInsetsPadding(WindowInsets.safeDrawing),
    ) {
        AndroidView(
            modifier = Modifier.fillMaxSize(),
            factory = { ctx ->
                // Over https, as modules need: file:// cannot import them.
                val assets = WebViewAssetLoader.Builder()
                    .addPathHandler("/assets/", WebViewAssetLoader.AssetsPathHandler(ctx))
                    .build()
                WebView(ctx).apply {
                    // AndroidView's default is WRAP_CONTENT, and a web view that wraps its height has no viewport
                    // height: every vh is 0, and the first scenes' type (min(20vw, 46vh) and the like) with it.
                    layoutParams = android.view.ViewGroup.LayoutParams(
                        android.view.ViewGroup.LayoutParams.MATCH_PARENT,
                        android.view.ViewGroup.LayoutParams.MATCH_PARENT,
                    )
                    setBackgroundColor(background.toArgb())
                    isVerticalScrollBarEnabled = false
                    overScrollMode = android.view.View.OVER_SCROLL_NEVER
                    settings.javaScriptEnabled = true
                    settings.allowFileAccess = false
                    settings.allowContentAccess = false
                    // The scenes are measured to the window; a larger text size would push them out of it.
                    settings.textZoom = 100
                    addJavascriptInterface(object {
                        @JavascriptInterface
                        fun started() = began.set(true)

                        @JavascriptInterface
                        fun finish(pick: String?) {
                            post { end(pick ?: "") }
                        }
                    }, "TinkerIntro")
                    webViewClient = object : WebViewClient() {
                        override fun shouldInterceptRequest(view: WebView, request: WebResourceRequest): WebResourceResponse =
                            assets.shouldInterceptRequest(request.url)
                                ?: WebResourceResponse("text/plain", "utf-8", 403, "Forbidden", emptyMap(), "".byteInputStream())

                        override fun shouldOverrideUrlLoading(view: WebView, request: WebResourceRequest) = true

                        override fun onReceivedError(view: WebView, request: WebResourceRequest, error: WebResourceError) {
                            if (request.isForMainFrame) end("")
                        }

                        override fun onRenderProcessGone(view: WebView, detail: android.webkit.RenderProcessGoneDetail?): Boolean {
                            end("")
                            return true
                        }
                    }
                    web = this
                    val flags = "lang=${StageSession.language}&dark=${if (dark) 1 else 0}&reduced=${if (reduced) 1 else 0}"
                    loadUrl("https://appassets.androidplatform.net/assets/intro/intro.html?$flags")
                }
            },
            onRelease = { view ->
                view.removeJavascriptInterface("TinkerIntro")
                view.destroy()
            },
        )
    }
}
