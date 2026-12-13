package com.gepsoft.tinker

import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.os.Handler
import android.os.Looper
import android.webkit.JavascriptInterface
import android.webkit.WebResourceRequest
import android.webkit.WebResourceResponse
import android.webkit.WebView
import android.webkit.WebViewClient
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.DpSize
import androidx.compose.ui.unit.LayoutDirection
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import androidx.webkit.WebViewAssetLoader
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import org.json.JSONArray
import org.json.JSONObject
import uniffi.tinker_ffi.CoreException
import uniffi.tinker_ffi.ExplainListener
import uniffi.tinker_ffi.explainApp
import uniffi.tinker_ffi.prettyHtml
import java.util.concurrent.atomic.AtomicReference

// View source…, in the app's menu (the desktop's App > View source…): the app's code, colored and numbered, nearly
// the size of the window, with Explain, Copy and Close. Explain puts the model's explanation beside the code (below it
// on a phone) as it is written; its "Lines 12–40" scroll the code there and mark those lines for a moment.
//
// The code and the explanation are a page of ours in a web view (`android/viewsource`, with the desktop's own
// coloring and Markdown, copied in by the Gradle task `copyViewSource`), so they look as they do on the desktop.

private const val PAGE = "https://appassets.androidplatform.net/assets/viewsource/viewsource.html"

/** Calls to the page, held until it has loaded. Only on the main thread. */
private class SourcePage {
    var web: WebView? = null
    private var ready = false
    private val waiting = mutableListOf<String>()

    /** The page says the code was edited: whether it now differs from the app's, and its lines. On the main thread. */
    var onEdited: (dirty: Boolean, lines: Int) -> Unit = { _, _ -> }

    /** What the page calls, as `ViewSourceNative` (on a thread of the web view's own). */
    val native = object {
        @JavascriptInterface
        fun edited(dirty: Boolean, lines: Int) {
            Handler(Looper.getMainLooper()).post { onEdited(dirty, lines) }
        }
    }

    fun run(js: String) {
        val w = web
        if (ready && w != null) w.evaluateJavascript(js, null) else waiting += js
    }

    /** The code as it now stands, edits and all; null when the page is not there. */
    fun text(done: (String?) -> Unit) {
        val w = web
        if (!ready || w == null) return done(null)
        // The answer comes as JSON: a quoted string.
        w.evaluateJavascript("viewSource.text()") { r -> done(runCatching { JSONArray("[$r]").getString(0) }.getOrNull()) }
    }

    fun loaded() {
        ready = true
        waiting.forEach { web?.evaluateJavascript(it, null) }
        waiting.clear()
    }
}

private fun quoted(s: String) = JSONObject.quote(s)
private fun Color.css() = String.format("#%06X", 0xFFFFFF and toArgb())

private enum class Explaining { NotAsked, Asking, Done, Failed }

@Composable
fun ViewSourceDialog(model: AppModel, app: AppSummary, dismiss: () -> Unit) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val page = remember { SourcePage() }
    var html by remember(app.id) { mutableStateOf<String?>(null) }
    var open by remember { mutableStateOf(false) }
    var state by remember { mutableStateOf(Explaining.NotAsked) }
    var asking by remember { mutableStateOf<Job?>(null) }
    var copied by remember { mutableStateOf(false) }
    // Save: on once the code differs from the app's; the line count follows the edits.
    val editable = model.role.createsApps
    var dirty by remember { mutableStateOf(false) }
    var editedLines by remember { mutableStateOf<Int?>(null) }
    var saving by remember { mutableStateOf(false) }
    var discarding by remember { mutableStateOf(false) }
    page.onEdited = { d, n -> dirty = d; editedLines = n }
    // Closing with unsaved edits asks first.
    fun leave() {
        if (dirty && !saving) discarding = true else dismiss()
    }

    // The code as saved in the library, laid out to read (one element, rule or statement per line). Explain sends this
    // same text, so the explanation's line numbers match the lines shown.
    LaunchedEffect(app.id) {
        try {
            val saved = model.call { it.app(app.id) }?.html ?: throw ApiError.Server(tr("Not found"))
            html = withContext(Dispatchers.Default) { prettyHtml(saved) }
        } catch (e: ApiError) {
            model.show(tr("Could not show the source: %@", e.message))
            dismiss()
        }
    }

    val colors = MaterialTheme.colorScheme
    LaunchedEffect(html) {
        val h = html ?: return@LaunchedEffect
        page.run("viewSource.setTheme(${JSONObject(mapOf(
            "bg" to colors.surface.css(), "fg" to colors.onSurface.css(), "muted" to colors.onSurfaceVariant.css(),
            "surface2" to colors.surfaceVariant.css(), "border" to colors.outlineVariant.css(), "accent" to colors.primary.css(),
        ))})")
        page.run("viewSource.setSource(${quoted(h)})")
        page.run("viewSource.setEditable($editable, ${quoted(tr("App code"))})")
        // Find's words; the page puts the numbers in for {n} and {total}.
        page.run("viewSource.setFindLabels(${JSONObject(mapOf(
            "placeholder" to tr("Find in the code"), "find" to tr("Find"), "previous" to tr("Previous"),
            "match" to tr("%lld of %lld", "{n}", "{total}"), "none" to tr("No matches"),
            "replaceWith" to tr("Replace with"), "replace" to tr("Replace"), "replaceAll" to tr("Replace all"),
            "replaced" to tr("%lld replaced", "{n}"),
        ))})")
    }

    fun save() {
        if (saving) return
        saving = true
        page.text { text ->
            if (text == null) {
                saving = false
                return@text
            }
            scope.launch {
                if (text != html && model.saveSource(text, app.id)) dismiss()
                else {
                    saving = false
                    // Nothing different to save after all.
                    if (text == html) dirty = false
                }
            }
        }
    }
    LaunchedEffect(open) { page.run("viewSource.setExplaining($open)") }
    DisposableEffect(Unit) { onDispose { asking?.cancel() } }

    fun explanation(text: String, how: String) = page.run("viewSource.setExplanation(${quoted(text)}, ${quoted(how)})")

    // Explain: asked once, then shown or hidden; a failure can be asked again.
    fun ask(source: String) {
        val settings = when (val r = model.config.resolve()) {
            is Resolved.Ready -> r.settings
            is Resolved.Problem -> {
                state = Explaining.Failed
                return explanation(r.text, "failed")
            }
        }
        state = Explaining.Asking
        explanation(tr("Reading the code…"), "thinking")
        // The text so far, from the engine's thread; drawn at most every 50 ms.
        val latest = AtomicReference<String?>(null)
        asking = scope.launch {
            val drawing = launch {
                while (true) {
                    delay(50)
                    latest.getAndSet(null)?.let { explanation(model.revealed(it), "streaming") }
                }
            }
            try {
                // The app's request and code may hold personal data: scrubbed and logged when a
                // database's privacy is on and the model is elsewhere.
                val title = model.scrubbedFor(settings, app.title)
                val prompt = model.scrubbedFor(settings, app.prompt)
                val code = model.scrubbedFor(settings, source)
                if (model.guards(settings)) {
                    model.privacy.record(0UL, "explain", "", "${settings.provider}/${settings.model}", "$title\n$prompt\n$code")
                }
                val listener = object : ExplainListener {
                    override fun onText(text: String) = latest.set(text)
                }
                val text = explainApp(settings, title, prompt, code, StageSession.language, listener)
                drawing.cancel()
                state = Explaining.Done
                explanation(model.revealed(text), "done")
            } catch (e: ApiError) {
                drawing.cancel()
                state = Explaining.Failed
                explanation(e.message ?: "", "failed")
            } catch (e: CoreException) {
                drawing.cancel()
                state = Explaining.Failed
                explanation(e.describe(), "failed")
            }
        }
    }

    // The room between the system bars, from the activity's window: the dialog's own window sits there but gets no
    // insets, and Compose lays it out over the whole screen, which cut off the buttons under the gesture bar.
    val density = LocalDensity.current
    val root = LocalView.current.rootView
    LocalConfiguration.current // read again on rotation and resizing
    val bars = WindowInsets.safeDrawing
    val room = with(density) {
        DpSize(
            (root.width - bars.getLeft(this, LayoutDirection.Ltr) - bars.getRight(this, LayoutDirection.Ltr)).toDp(),
            (root.height - bars.getTop(this) - bars.getBottom(this)).toDp(),
        )
    }

    if (discarding) {
        AlertDialog(
            onDismissRequest = { discarding = false },
            text = { Text(tr("Discard your changes to the code?")) },
            confirmButton = { TextButton(onClick = { discarding = false; dismiss() }) { Text(tr("Discard")) } },
            dismissButton = { TextButton(onClick = { discarding = false }) { Text(tr("Cancel")) } },
        )
    }

    Dialog(onDismissRequest = ::leave, properties = DialogProperties(usePlatformDefaultWidth = false)) {
        // Nearly the size of the window, and with it as it changes (rotation, split screen, a folding screen).
        Surface(Modifier.size(room).padding(8.dp), shape = RoundedCornerShape(18.dp)) {
            BackHandler(onBack = ::leave)
            Column(Modifier.fillMaxSize()) {
                Column(Modifier.fillMaxWidth().padding(start = 20.dp, end = 20.dp, top = 16.dp, bottom = 10.dp)) {
                    Text(tr("Source of “%@”", app.title), style = MaterialTheme.typography.titleLarge, maxLines = 1, overflow = TextOverflow.Ellipsis)
                    html?.let { h ->
                        val lines = editedLines ?: (h.split('\n').size - if (h.endsWith('\n')) 1 else 0)
                        Text(tr("%lld lines", lines), style = MaterialTheme.typography.bodySmall, color = colors.onSurfaceVariant)
                    }
                }
                Box(Modifier.weight(1f).fillMaxWidth(), contentAlignment = Alignment.Center) {
                    SourceWebView(page, colors.surface)
                    if (html == null) CircularProgressIndicator()
                }
                Row(
                    Modifier.fillMaxWidth().padding(horizontal = 12.dp, vertical = 10.dp),
                    horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically,
                ) {
                    if (model.role.usesModel) {
                        OutlinedButton(enabled = html != null, onClick = {
                            open = !open
                            val h = html
                            if (open && h != null && (state == Explaining.NotAsked || state == Explaining.Failed)) ask(h)
                        }) { Text(if (open) tr("Hide explanation") else tr("Explain")) }
                    }
                    Spacer(Modifier.weight(1f))
                    OutlinedButton(enabled = html != null, onClick = {
                        // The code as it now stands, edits and all.
                        page.text { text ->
                            val h = text ?: html ?: return@text
                            (context.getSystemService(Context.CLIPBOARD_SERVICE) as ClipboardManager)
                                .setPrimaryClip(ClipData.newPlainText(app.title, h))
                            copied = true
                            scope.launch { delay(1500); copied = false }
                        }
                    }) { Text(if (copied) tr("Copied") else tr("Copy")) }
                    if (editable) {
                        OutlinedButton(enabled = html != null && dirty && !saving, onClick = ::save) { Text(tr("Save")) }
                    }
                    Button(onClick = ::leave) { Text(tr("Close")) }
                }
            }
        }
    }
}

@Composable
private fun SourceWebView(page: SourcePage, background: Color) {
    AndroidView(
        modifier = Modifier.fillMaxSize(),
        factory = { ctx ->
            // Over https, as modules need: file:// cannot import them.
            val assets = WebViewAssetLoader.Builder()
                .addPathHandler("/assets/", WebViewAssetLoader.AssetsPathHandler(ctx))
                .build()
            WebView(ctx).apply {
                // A web view that wraps its height has no viewport height, and the page fills it.
                layoutParams = android.view.ViewGroup.LayoutParams(
                    android.view.ViewGroup.LayoutParams.MATCH_PARENT,
                    android.view.ViewGroup.LayoutParams.MATCH_PARENT,
                )
                setBackgroundColor(background.toArgb())
                settings.javaScriptEnabled = true
                settings.allowFileAccess = false
                settings.allowContentAccess = false
                // Only our own page loads here (every other request is refused below).
                addJavascriptInterface(page.native, "ViewSourceNative")
                webViewClient = object : WebViewClient() {
                    override fun shouldInterceptRequest(view: WebView, request: WebResourceRequest): WebResourceResponse =
                        assets.shouldInterceptRequest(request.url)
                            ?: WebResourceResponse("text/plain", "utf-8", 403, "Forbidden", emptyMap(), "".byteInputStream())

                    // Nothing on the page goes anywhere.
                    override fun shouldOverrideUrlLoading(view: WebView, request: WebResourceRequest) = true

                    override fun onPageFinished(view: WebView, url: String) = page.loaded()
                }
                page.web = this
                loadUrl(PAGE)
            }
        },
        onRelease = { view ->
            page.web = null
            view.destroy()
        },
    )
}
