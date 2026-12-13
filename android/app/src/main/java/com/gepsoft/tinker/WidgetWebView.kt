package com.gepsoft.tinker

import android.annotation.SuppressLint
import android.app.AlertDialog
import android.content.Context
import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Color
import android.util.Base64
import android.view.View
import android.view.ViewGroup
import android.webkit.JavascriptInterface
import android.widget.FrameLayout
import android.widget.ScrollView
import android.webkit.JsResult
import android.webkit.PermissionRequest
import android.webkit.WebResourceRequest
import android.webkit.WebView
import android.webkit.WebViewClient
import androidx.activity.ComponentActivity
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableDoubleStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.viewinterop.AndroidView
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.withContext
import org.json.JSONException
import org.json.JSONObject
import java.io.ByteArrayOutputStream
import java.lang.ref.WeakReference
import kotlin.math.abs

/**
 * Runs a saved app the way the desktop does (WidgetWebView.swift): the same
 * runtime (`window.tinker`, theme tokens, the `tk` kit) is put at the top of the
 * page, and the calls the page makes reach the host through a JavaScript interface.
 *
 * The runtime talks to `parent.postMessage`. Here the page is top level, so
 * `parent` is the page itself; a small shim forwards those messages to Kotlin,
 * and the answers come back as `window.postMessage`.
 */
@Composable
fun WidgetWebView(
    model: AppModel, session: StageSession, appId: Int?, html: String,
    /** Its address among the stage's windows (`tinker.peer`); `label` names a window beside the app in its errors. */
    peerId: String, label: String?,
    /** Changes when the page must start afresh (a new version, Restart); with the same `html` and
     *  `peerId`, a parked page is taken back instead (LiveWebs.kt). */
    generation: String, modifier: Modifier = Modifier,
) {
    val context = LocalContext.current
    val holder = remember(session, peerId, generation) { Any() }
    // A stage that was parked comes back to its running page.
    val host = remember(holder) {
        LiveWebs.take(peerId, generation, html, holder) ?: WidgetHost(model, session, appId, peerId, label).also {
            it.open(context, html)
            LiveWebs.register(LiveWebs.Entry(it, peerId, generation, html, holder), context)
        }
    }
    // Printing and its picture find the page through these. (A new app gets its id once it is saved.)
    LaunchedEffect(host, appId) { host.showing(appId) }

    // The theme and the appearance, sent again whenever either changes (`tenkts-theme`).
    val dark = isSystemInDarkTheme()
    val theme = model.themes.current
    LaunchedEffect(theme?.id, dark) { host.setTheme(theme?.tokens(dark) ?: emptyMap(), dark, theme?.color("--tk-bg", dark)?.toArgb()) }
    // Ctrl + and Ctrl − (StageZoom): every app on the stage at once.
    LaunchedEffect(StageZoom.current) { host.applyZoom() }

    key(host) {
        AndroidView(
            // Scrolled (`Fit`), the web view would otherwise draw past the stage, over the bar.
            modifier = modifier.clipToBounds(),
            factory = { host.root },
            // Off the screen but not closed: the page keeps running (LiveWebs.kt).
            onRelease = { LiveWebs.leave(peerId, host, holder) },
        )
    }
}

/**
 * Apps made on a large desktop window are often locked to the screen's height
 * (`html, body { height: 100%; overflow: hidden }`, or a `100vh` box that cuts off
 * what does not fit), so on a shorter stage their bottom is out of reach. This finds
 * the height such an app needs (in CSS pixels); the stage then gives it that much and
 * scrolls it. A page that scrolls by itself, or fits, needs nothing (0). The same
 * measure as iOS (WidgetWebView.swift's `Fit`), with a floor on how much counts as
 * a layout that ran short.
 */
private const val FIT_SCRIPT = """
(() => {
  const vh = window.innerHeight, de = document.documentElement, b = document.body;
  if (!b || vh < 50) return 0;
  const clips = (el) => { const o = getComputedStyle(el).overflowY; return o === "hidden" || o === "clip"; };
  let need = 0;
  if (clips(de) || clips(b)) need = Math.max(de.scrollHeight, b.scrollHeight);
  const boxes = [b, ...b.children];
  for (const c of b.children) boxes.push(...c.children);
  for (const el of boxes) {
    const r = el.getBoundingClientRect();
    if (r.height >= vh * 0.8 && clips(el) && el.scrollHeight > el.clientHeight + 4) {
      need = Math.max(need, vh + el.scrollHeight - el.clientHeight);
    }
  }
  // More than this is not a layout that ran short: it is content kept off screen. (At least
  // three desktop screens: a tablet's stage in landscape is far shorter than the window the app was made in.)
  return need > vh + 4 && need < Math.max(vh * 3, 3000) ? Math.ceil(need) : 0;
})()
"""

/** The page's side of the bridge: messages in, answers and the theme out. `appId`: its
 *  library row (null until a new app is saved). It lives as long as the page, on screen or
 *  parked (LiveWebs.kt), until `tearDown`. */
internal class WidgetHost(
    private val model: AppModel, val session: StageSession, private var appId: Int?,
    private val peerId: String, private val label: String?,
) : PeerEndpoint {
    var web: WebView? = null
    /** What goes on screen: the web view, or window 0's scroll view around it. */
    lateinit var root: View
        private set
    /** The activity it was made in, which it cannot outlive. */
    var activity: ComponentActivity? = null
        private set
    /** The person chose another SoundFont: the page swaps it in under the running app (SoundFonts.kt). */
    private val unwatchFont = SoundFontStore.watch { post(JSONObject().put("__tenkts", "soundfont")) }

    /** Make the web view and start the page. */
    @SuppressLint("SetJavaScriptEnabled")
    fun open(context: Context, html: String) {
        activity = context.findActivity()
        val made = WebView(context).apply {
            setBackgroundColor(Color.TRANSPARENT)
            settings.javaScriptEnabled = true
            settings.domStorageEnabled = true
            settings.mediaPlaybackRequiresUserGesture = false
            settings.allowFileAccess = false
            settings.allowContentAccess = false
            // `window.open`: a blank window is a popup the app fills (Browser.kt).
            settings.setSupportMultipleWindows(true)
            settings.javaScriptCanOpenWindowsAutomatically = true
            addJavascriptInterface(this@WidgetHost, "tenktsHost")
            webViewClient = client
            webChromeClient = chrome
            loadDataWithBaseURL("https://widget.tenkts.invalid/", Runtime.inject(context, html), "text/html", "utf-8", null)
        }
        web = made
        // Window 0 sits in a scroll view, for an app that needs more height than the stage has (`Fit`).
        // (A scroll view measures its child without a limit, so the web view's own height
        // only counts inside a frame.)
        root = if (label != null) made else ScrollView(context).apply {
            isFillViewport = true
            overScrollMode = View.OVER_SCROLL_NEVER
            val frame = FrameLayout(context)
            frame.addView(made, FrameLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT))
            addView(frame, ViewGroup.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT))
            scroller = this
            // A new stage size (rotation, split screen, the keyboard): measure afresh.
            addOnLayoutChangeListener { _, _, top, _, bottom, _, oldTop, _, oldBottom ->
                if (bottom - top != oldBottom - oldTop) refit()
            }
        }
    }

    /** On screen, new or taken back. The app's own window is the one its picture is taken from. */
    fun showing(id: Int?) {
        appId = id
        val web = web ?: return
        if (label != null) return
        id?.let { model.webViews[it] = WeakReference(web) }
        session.mainWeb = WeakReference(web)
    }

    /** Close the page for good: its ports, its voice, its popups and the web view. */
    fun tearDown() {
        val web = web ?: return
        this.web = null
        scroller = null
        midi.shutdown()
        model.launch { speaker.shutdown() }
        unwatchFont()
        session.forgetPeer(peerId, this)
        appId?.let { if (model.webViews[it]?.get() === web) model.webViews.remove(it) }
        if (session.mainWeb?.get() === web) session.mainWeb = null
        model.popups.closeFrom(web)
        (root.parent as? ViewGroup)?.removeView(root)
        web.removeCallbacks(measure)
        web.removeJavascriptInterface("tenktsHost")
        web.destroy()
    }

    /** The MIDI ports this window opened (Midi.kt); its events reach the page on the main thread. */
    val midi = MidiClient(model.getApplication()) { events -> web?.post { events.forEach(::send) } }
    /** This window's voice (Speaker.kt); its events too reach the page on the main thread. */
    val speaker = Speaker(model.getApplication()) { event -> web?.post { send(event) } }
    private val bridge get() = session.bridge
    private var loaded = false
    private var ready = false
    private var theme: Pair<Map<String, String>, Boolean> = emptyMap<String, String>() to false
    /** The page's background, behind what the app leaves transparent (its picture). */
    var background: Int = Color.WHITE

    fun setTheme(tokens: Map<String, String>, dark: Boolean, bg: Int?) {
        theme = tokens to dark
        background = bg ?: if (dark) Color.BLACK else Color.WHITE
        if (ready) sendTheme()
    }

    // MARK: fitting (window 0)

    /** Window 0's scroll view (`Fit`); null for a window beside the app. */
    var scroller: ScrollView? = null
    private val measure = Runnable { measure() }

    /** Measure once the layout has settled (after loading, and when the stage changes height). */
    private fun measureSoon(delayMs: Long) {
        val web = web ?: return
        if (scroller == null || !loaded) return
        web.removeCallbacks(measure)
        web.postDelayed(measure, delayMs)
    }

    private fun measure() {
        val web = web ?: return
        val scroller = scroller ?: return
        // Zoomed, a page locked to the screen's height is drawn taller than the height it is
        // given, whatever that is: growing it to fit would never end.
        if (StageZoom.current != 1.0) return
        web.evaluateJavascript(FIT_SCRIPT) { result ->
            val need = result?.toDoubleOrNull() ?: return@evaluateJavascript
            if (need <= 0) return@evaluateJavascript
            val px = (need * web.resources.displayMetrics.density).toInt()
            // Only ever grow: the app's layout follows its height, so measuring again at the new height asks for no more.
            if (px > maxOf(web.height, scroller.height) + 1) {
                web.layoutParams = web.layoutParams.apply { height = px }
            }
        }
    }

    /** The stage changed height: the app gets the stage's height again, then is measured. */
    fun refit() {
        val web = web ?: return
        if (web.layoutParams.height != ViewGroup.LayoutParams.MATCH_PARENT) {
            web.post { web.layoutParams = web.layoutParams.apply { height = ViewGroup.LayoutParams.MATCH_PARENT } }
        }
        measureSoon(250)
    }

    fun applyZoom() {
        if (!loaded) return
        web?.evaluateJavascript("document.documentElement.style.zoom = '${StageZoom.current}'", null)
        // The stage's height again, then measured afresh (or not at all, zoomed: see `measure`).
        refit()
    }

    private fun sendTheme() = send(JSONObject().put("__tenkts", "theme").put("tokens", JSONObject(theme.first)).put("dark", theme.second))

    // MARK: messages from the page (arrive on a background thread)

    @JavascriptInterface
    fun post(text: String) {
        val msg = try { JSONObject(text) } catch (e: JSONException) { return }
        web?.post {
            when (msg.optString("__tenkts")) {
                "ready" -> {
                    midi.reset() // a page that loads again has none of the ports it had open
                    model.launch { speaker.stop() } // and is not in the middle of saying anything
                    ready = true
                    sendTheme()
                    session.peerReady(peerId, this)
                }
                // A message for the stage's other windows.
                "peer" -> session.relayPeer(peerId, msg.opt("payload"), if (msg.has("to") && !msg.isNull("to")) msg.optInt("to") else null)
                "call" -> handleCall(msg)
                // A press in the page selects its window.
                "pointer" -> session.select(peerId)
                "error" -> msg.optString("message").ifEmpty { null }?.let { session.widgetError(label?.let { l -> "$l: $it" } ?: it) }
                else -> {} // keys have no meaning here
            }
        }
    }

    /** A relayed message, or the windows' state (`PeerEndpoint`). */
    override fun post(message: JSONObject) = send(message)

    private fun send(message: JSONObject) {
        web?.evaluateJavascript("window.postMessage($message, '*')", null)
    }

    private fun handleCall(msg: JSONObject) {
        val id = msg.opt("id") ?: return
        val method = msg.optString("method")
        val args = msg.optJSONObject("args") ?: JSONObject()
        model.launch {
            val answer = try {
                val value = bridge.handle(method, args, midi = midi, speaker = speaker)
                JSONObject().put("__tenkts", "result").put("id", id).put("ok", true).put("value", value ?: JSONObject.NULL)
            } catch (e: ApiError) {
                JSONObject().put("__tenkts", "result").put("id", id).put("ok", false).put("error", e.message)
            }
            send(answer)
        }
    }

    // MARK: navigation

    val client = object : WebViewClient() {
        override fun shouldOverrideUrlLoading(view: WebView, request: WebResourceRequest): Boolean {
            // The first load is the app; links the person taps open in the stage's browser.
            if (!loaded || request.url.scheme == "about") return false
            when (request.url.scheme?.lowercase()) {
                "http", "https" -> session.openBrowser(request.url)
                "mailto", "tel", "sms" -> openPage(view.context, request.url)
            }
            return true
        }

        /** The synthesizer and the SoundFont behind tk.synth, from the page's own origin (SoundFonts.kt). */
        override fun shouldInterceptRequest(view: WebView, request: WebResourceRequest): android.webkit.WebResourceResponse? =
            SoundFontStore.serve(request.url)

        override fun onPageFinished(view: WebView, url: String?) {
            if (!loaded) autoPicture()
            loaded = true
            if (StageZoom.current != 1.0) applyZoom()
            measureSoon(200)
            // Fonts and scripts can change the layout after loading.
            view.postDelayed({ measure() }, 1200)
        }

        /** The page's process ended (out of memory, a crash): start it again. */
        override fun onRenderProcessGone(view: WebView, detail: android.webkit.RenderProcessGoneDetail?): Boolean {
            android.util.Log.w("Tinker", "[app $appId] the web content process ended")
            // Parked, it starts again when its stage returns, not while memory is short.
            if (LiveWebs.isParked(peerId)) LiveWebs.discard(peerId) else view.reload()
            return true
        }
    }

    val chrome = object : FullScreenChrome() {
        override val backdrop get() = background

        /** The runtime asks the user (`media_access`) before the page reaches the
         *  camera or microphone, so the page's own request is granted here. */
        override fun onPermissionRequest(request: PermissionRequest) {
            request.grant(request.resources)
        }

        /** `window.open`: a popup the app fills, or a web address for the stage's browser. */
        // A parked page opens nothing over the stage in front.
        override fun onCreateWindow(view: WebView, isDialog: Boolean, isUserGesture: Boolean, resultMsg: android.os.Message): Boolean =
            !LiveWebs.isParked(peerId) && model.popups.make(view, resultMsg) { session.openBrowser(it) }

        override fun onJsAlert(view: WebView, url: String?, message: String?, result: JsResult): Boolean {
            AlertDialog.Builder(view.context).setMessage(message)
                .setPositiveButton("OK") { _, _ -> result.confirm() }
                .setOnCancelListener { result.confirm() }.show()
            return true
        }

        override fun onJsConfirm(view: WebView, url: String?, message: String?, result: JsResult): Boolean {
            AlertDialog.Builder(view.context).setMessage(message)
                .setPositiveButton("OK") { _, _ -> result.confirm() }
                .setNegativeButton(tr("Cancel")) { _, _ -> result.cancel() }
                .setOnCancelListener { result.cancel() }.show()
            return true
        }
    }

    /** A saved app without a picture gets one, taken once it has settled. */
    private fun autoPicture() {
        if (label != null) return // a window beside the app is not the app's picture
        val appId = appId ?: return
        if (model.thumbs[appId] != null || !model.thumbTried.add(appId)) return
        model.launch {
            delay(1500)
            val web = web ?: return@launch
            Pictures.capture(web, background)?.let { model.saveThumb(appId, it) }
        }
    }
}

/**
 * Pictures of apps: a 16:10 JPEG of the middle of the app, as the desktop's
 * runtime crops them (360×225, a data URL of at most 300 KB; Thumbnail in
 * LibraryActions.swift).
 */
object Pictures {
    private const val WIDTH = 360
    private const val MAX_BYTES = 300_000

    /** What the web view shows now, laid on `background` where the app is transparent. */
    suspend fun capture(web: WebView, background: Int): String? {
        val w = web.width
        val h = web.height
        if (w < 10 || h < 10) return null
        val height = minOf(h, w * 10 / 16)
        val width = minOf(w, height * 16 / 10)
        val shot = Bitmap.createBitmap(width, height, Bitmap.Config.ARGB_8888)
        Canvas(shot).apply {
            drawColor(background)
            translate(-(w - width) / 2f - web.scrollX, -(h - height) / 2f - web.scrollY)
            web.draw(this)
        }
        return withContext(Dispatchers.Default) {
            val small = Bitmap.createScaledBitmap(shot, WIDTH, WIDTH * height / width, true)
            for (quality in listOf(70, 50, 30)) {
                val out = ByteArrayOutputStream()
                small.compress(Bitmap.CompressFormat.JPEG, quality, out)
                val url = "data:image/jpeg;base64," + Base64.encodeToString(out.toByteArray(), Base64.NO_WRAP)
                if (url.length <= MAX_BYTES) return@withContext url
            }
            null
        }
    }
}

/** Zooming the stage's apps (Ctrl +, Ctrl − and Ctrl 0 on a keyboard, as on the desktop): the app
 *  is laid out in a smaller viewport and drawn larger, as a browser's own zoom does. */
object StageZoom {
    private val steps = listOf(0.5, 0.67, 0.75, 0.8, 0.9, 1.0, 1.1, 1.25, 1.5, 1.75, 2.0, 2.5, 3.0)
    private const val KEY = "stage.zoom"
    private var prefs: android.content.SharedPreferences? = null

    var current by mutableDoubleStateOf(1.0)
        private set

    fun init(context: Context) {
        prefs = context.getSharedPreferences("tinker", Context.MODE_PRIVATE)
        current = prefs?.getFloat(KEY, 1f)?.toDouble()?.let { saved -> steps.firstOrNull { abs(it - saved) < 0.001 } } ?: 1.0
    }

    /** One step in (+1) or out (−1), or back to 100% (0). Answers the new zoom. */
    fun step(dir: Int): Double {
        val at = steps.indexOfFirst { abs(it - current) < 0.001 }.takeIf { it >= 0 } ?: steps.indexOf(1.0)
        val next = if (dir == 0) 1.0 else steps[(at + dir).coerceIn(0, steps.size - 1)]
        if (next != current) {
            current = next
            prefs?.edit()?.apply { if (next == 1.0) remove(KEY) else putFloat(KEY, next.toFloat()) }?.apply()
        }
        return next
    }
}

/** Mirrors `widgets.rs::inject`: the runtime goes at the top of `<head>`. */
object Runtime {
    private fun resource(context: Context, name: String): String =
        runCatching { context.assets.open("runtime/$name").bufferedReader().use { it.readText() } }.getOrDefault("")

    // Sends the runtime's `parent.postMessage` calls (which land on this very
    // window) to Kotlin, and nothing else.
    private const val SHIM = """
window.addEventListener("message", function (e) {
  var m = e.data;
  if (e.source !== window || !m || typeof m !== "object") return;
  if (["call", "ready", "error", "key", "peer", "pointer"].indexOf(m.__tenkts) < 0) return;
  tenktsHost.post(JSON.stringify(m));
});
"""

    // Same policy as the desktop: no network from the app itself; the page may load the
    // SoundFont synthesizer and the current font from its own origin (tk.synth, SoundFonts.kt).
    // blob: for script-src is for the dictation polyfill's audio worklet, which it loads from a blob URL
    // (an audio worklet module is governed by script-src, not worker-src; iOS allows it too).
    private const val CSP = "default-src 'none'; " +
        "script-src 'unsafe-inline' 'unsafe-eval' blob: https://widget.tenkts.invalid https://cdn.jsdelivr.net https://cdnjs.cloudflare.com https://unpkg.com https://esm.sh; " +
        "style-src 'unsafe-inline' https://cdn.jsdelivr.net https://cdnjs.cloudflare.com https://unpkg.com https://fonts.googleapis.com; " +
        "font-src data: https://fonts.gstatic.com https://cdn.jsdelivr.net https://cdnjs.cloudflare.com; " +
        "img-src data: blob:; media-src data: blob:; worker-src blob:; connect-src https://widget.tenkts.invalid/_soundfont/; form-action 'none'; base-uri 'none'"

    private var prelude: String? = null

    private fun prelude(context: Context): String = prelude ?: run {
        val css = resource(context, "widget_runtime.css") + resource(context, "widget_kit.css")
        ("<meta charset=\"utf-8\">" +
            "<meta http-equiv=\"Content-Security-Policy\" content=\"$CSP\">" +
            "<meta name=\"viewport\" content=\"width=device-width,initial-scale=1,viewport-fit=cover\">" +
            "<style>$css</style>" +
            "<script>$SHIM</script>" +
            "<script>${resource(context, "widget_runtime.js")}</script>" +
            "<script>${resource(context, "widget_kit.js")}</script>").also { prelude = it }
    }

    /** The renderer of OpenUI apps (`openui_renderer.js`, built by `tools/openui`): only pages
     *  that carry an openui-lang program get it, after the runtime and the kit. */
    private fun openui(context: Context, html: String): String =
        if (uniffi.tinker_ffi.isOpenui(html)) "<script>${resource(context, "openui_renderer.js")}</script>" else ""

    /** For a page the model wrote privacy placeholders into: the script that shows their real
     *  values on screen (`AppModel.revealScript`, set at start). The page as kept keeps them. */
    @Volatile var reveal: ((String) -> String?)? = null

    fun inject(context: Context, html: String): String =
        insert(prelude(context) + (reveal?.invoke(html) ?: "") + openui(context, html), html)

    /** A page that stands on its own in any browser (the desktop's `widgets::standalone`):
     *  the theme tokens, the kit and a background, but no `window.tinker` bridge. */
    fun standalone(context: Context, html: String): String {
        val css = resource(context, "widget_runtime.css") + resource(context, "widget_kit.css")
        val head = "<meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width,initial-scale=1\">" +
            "<style>$css\nhtml{background:var(--tk-bg)}</style>${SoundFontStore.standaloneScript(html)}" +
            "<script>${resource(context, "widget_kit.js")}</script>"
        return insert(head + openui(context, html), html)
    }

    private fun insert(prelude: String, html: String): String {
        // ASCII-only lowercasing keeps every offset the same as in `html`.
        val lower = buildString(html.length) { for (c in html) append(if (c in 'A'..'Z') c + 32 else c) }
        val doctype = if (lower.trim().startsWith("<!doctype")) "" else "<!doctype html>"
        for (tag in listOf("<head", "<html")) {
            val start = lower.indexOf(tag)
            if (start < 0) continue
            val close = lower.indexOf('>', start + tag.length)
            if (close < 0) continue
            val before = html.substring(0, close + 1)
            val after = html.substring(close + 1)
            return if (tag == "<head") "$doctype$before$prelude$after"
            else "$doctype$before<head>$prelude</head>$after"
        }
        return "<!doctype html><html><head>$prelude</head><body>$html</body></html>"
    }
}
