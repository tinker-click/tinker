package com.gepsoft.tinker

import android.annotation.SuppressLint
import android.webkit.JavascriptInterface
import android.webkit.WebResourceRequest
import android.webkit.WebView
import android.webkit.WebViewClient
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.foundation.layout.IntrinsicSize
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TopAppBar
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
import kotlinx.coroutines.delay
import org.json.JSONException
import org.json.JSONObject
import java.text.DateFormat
import java.util.Date

/**
 * Which changes a version holds, and so what making it current would leave out or
 * bring back (the desktop's version-lineage.js). A version builds on the one before
 * it; a restored version holds what the version it copies holds.
 */
object VersionLineage {
    /** The version numbers of the changes `number` holds, itself included. */
    fun changesIn(versions: List<VersionSummary>, number: Int): Set<Int> {
        val byNumber = versions.associateBy { it.version }
        val numbers = versions.map { it.version }.sorted()
        // The newest version under `n`: deleted versions are not in the list.
        fun before(n: Int): Int? = numbers.lastOrNull { it < n }
        val held = mutableSetOf<Int>()
        val seen = mutableSetOf<Int>()
        var n: Int? = number
        while (n != null && seen.add(n)) {
            val v = byNumber[n]
            n = when {
                v == null -> before(n)
                v.kind == "restored" && v.restoredFrom != null -> v.restoredFrom
                else -> { held.add(n); before(n) }
            }
        }
        return held
    }

    /** A request, with how many versions it made when it was asked more than once. */
    data class Change(val request: String, val version: Int, val createdAt: Long, val count: Int)

    /** What making `target` current in place of `current` leaves out and brings back, newest first. */
    fun plan(versions: List<VersionSummary>, current: Int, target: Int): Pair<List<Change>, List<Change>> {
        val now = changesIn(versions, current)
        val then = changesIn(versions, target)
        fun group(numbers: Set<Int>): List<Change> {
            val out = mutableListOf<Change>()
            val index = mutableMapOf<String, Int>()
            for (v in versions.filter { it.version in numbers }.sortedByDescending { it.version }) {
                val key = v.request.trim().lowercase()
                val i = index[key]
                if (i != null) out[i] = out[i].copy(count = out[i].count + 1)
                else {
                    index[key] = out.size
                    out.add(Change(v.request, v.version, v.createdAt, 1))
                }
            }
            return out
        }
        return group(now - then) to group(then - now)
    }
}

/** An older version, running, beside what going back to it would leave out and bring back.
 *  Nothing changes until Make current. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun TryScreen(model: AppModel, app: AppSummary, version: VersionSummary, versions: List<VersionSummary>, back: () -> Unit, done: () -> Unit) {
    var html by remember(version.id) { mutableStateOf<String?>(null) }
    var error by remember(version.id) { mutableStateOf<String?>(null) }
    val errors = remember(version.id) { mutableStateListOf<String>() }
    var started by remember(version.id) { mutableStateOf(false) }
    LaunchedEffect(version.id) {
        try {
            html = model.call { it.versionHtml(app.id, version.version) } ?: throw ApiError.Server(tr("That version no longer exists."))
        } catch (e: ApiError) {
            error = e.message
        }
    }
    val current = versions.firstOrNull { it.current } ?: versions.firstOrNull()
    val now = current?.version ?: version.version
    Scaffold(
        topBar = {
            TopAppBar(
                title = { Text(tr("Version %lld", version.version)) },
                navigationIcon = { IconButton(onClick = back) { Icon(Icons.AutoMirrored.Filled.ArrowBack, contentDescription = tr("Back")) } },
                actions = {
                    TextButton(onClick = {
                        done()
                        model.launch { model.restore(version, app.id) }
                    }) { Text(tr("Make version %lld current", version.version)) }
                },
            )
        },
    ) { padding ->
        Column(
            Modifier.padding(padding).fillMaxSize().verticalScroll(rememberScrollState()).padding(16.dp),
            verticalArrangement = Arrangement.spacedBy(14.dp),
        ) {
            val when_ = DateFormat.getDateTimeInstance(DateFormat.MEDIUM, DateFormat.SHORT).format(Date(version.createdAt * 1000))
            Text(
                tr("Trying version %lld, from %@. Your app has not changed.", version.version, when_),
                style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
            Box(
                Modifier.fillMaxWidth().height(420.dp).clip(RoundedCornerShape(12.dp))
                    .border(1.dp, MaterialTheme.colorScheme.outlineVariant, RoundedCornerShape(12.dp)),
                Alignment.Center,
            ) {
                val page = html
                when {
                    page != null -> TrialWebView(
                        model, page,
                        onError = { errors.add(it.take(200)) },
                        onLoaded = { started = true },
                        modifier = Modifier.fillMaxSize().semantics { contentDescription = tr("Version %lld, on trial", version.version) },
                    )
                    error != null -> Message(tr("Could not open this version"), error!!, warning = true)
                    else -> CircularProgressIndicator()
                }
            }
            val first = errors.firstOrNull()
            when {
                first != null -> Text(
                    if (errors.size == 1) tr("This version reported an error: %@", first)
                    else tr("This version reported %lld errors. The first: %@", errors.size, first),
                    color = MaterialTheme.colorScheme.error, style = MaterialTheme.typography.bodyMedium,
                )
                else -> Text(
                    tr(if (started) "This version started without errors." else "Starting this version…"),
                    color = MaterialTheme.colorScheme.onSurfaceVariant, style = MaterialTheme.typography.bodyMedium,
                )
            }
            val (loses, regains) = remember(versions, now, version.version) { VersionLineage.plan(versions, now, version.version) }
            if (loses.isNotEmpty()) ChangeList(tr("Going back leaves out these changes from version %lld", now), loses, MaterialTheme.colorScheme.error)
            if (regains.isNotEmpty()) ChangeList(tr("It brings back"), regains, MaterialTheme.colorScheme.primary)
            if (loses.isEmpty() && regains.isEmpty()) Text(tr("This version holds the same changes as the app on screen."))
            Text(
                tr("Every version stays in the list, so you can come back to version %lld at any time.", now),
                style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
    }
}

@Composable
private fun ChangeList(heading: String, changes: List<VersionLineage.Change>, color: Color) {
    Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
        Text(heading, fontWeight = FontWeight.SemiBold, style = MaterialTheme.typography.bodyMedium)
        val shown = changes.take(6)
        for (c in shown) {
            Row(Modifier.height(IntrinsicSize.Min)) {
                Box(Modifier.width(3.dp).fillMaxHeight().background(color, RoundedCornerShape(1.dp)))
                Column(Modifier.padding(start = 8.dp)) {
                    Text("“${c.request}”", maxLines = 2, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.bodyMedium)
                    Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                        val meta = MaterialTheme.typography.labelSmall
                        val muted = MaterialTheme.colorScheme.onSurfaceVariant
                        Text(tr("Version %lld", c.version), style = meta, color = muted)
                        Text(relative(c.createdAt), style = meta, color = muted)
                        if (c.count > 1) Text(tr("%lld tries", c.count), style = meta, color = muted)
                    }
                }
            }
        }
        val more = changes.size - shown.size
        if (more > 0) {
            Text(
                if (more == 1) tr("And 1 more change") else tr("And %lld more changes", more),
                style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
    }
}

/**
 * The page of an older version on trial: the same runtime as the stage (WidgetWebView.kt),
 * but with no stage behind it. It reads no saved data, keeps nothing it saves, and reaches
 * nothing beyond the SoundFont; the errors it reports come back through `onError`.
 */
@SuppressLint("SetJavaScriptEnabled")
@Composable
private fun TrialWebView(model: AppModel, html: String, onError: (String) -> Unit, onLoaded: () -> Unit, modifier: Modifier) {
    val latestError by rememberUpdatedState(onError)
    val latestLoaded by rememberUpdatedState(onLoaded)
    val dark = isSystemInDarkTheme()
    val tokens = model.themes.current?.tokens(dark) ?: emptyMap()
    val host = remember { TrialHost() }
    host.onError = { latestError(it) }
    host.theme = tokens to dark
    LaunchedEffect(tokens, dark) { host.sendTheme() }
    AndroidView(
        modifier = modifier.clipToBounds(),
        factory = { ctx ->
            WebView(ctx).apply {
                setBackgroundColor(android.graphics.Color.TRANSPARENT)
                settings.javaScriptEnabled = true
                settings.domStorageEnabled = true
                settings.mediaPlaybackRequiresUserGesture = false
                settings.allowFileAccess = false
                settings.allowContentAccess = false
                addJavascriptInterface(host, "tenktsHost")
                webViewClient = object : WebViewClient() {
                    override fun shouldOverrideUrlLoading(view: WebView, request: WebResourceRequest) = true

                    /** The synthesizer and the SoundFont behind tk.synth, from the page's own origin (SoundFonts.kt). */
                    override fun shouldInterceptRequest(view: WebView, request: WebResourceRequest): android.webkit.WebResourceResponse? =
                        SoundFontStore.serve(request.url)

                    override fun onPageFinished(view: WebView, url: String?) {
                        view.postDelayed({ latestLoaded() }, 1500)
                    }

                    override fun onRenderProcessGone(view: WebView, detail: android.webkit.RenderProcessGoneDetail?): Boolean {
                        latestError(tr("Could not open this version"))
                        return true
                    }
                }
                host.web = this
                loadDataWithBaseURL("https://widget.tenkts.invalid/", Runtime.inject(ctx, html), "text/html", "utf-8", null)
            }
        },
        onRelease = {
            host.web = null
            it.removeJavascriptInterface("tenktsHost")
            it.destroy()
        },
    )
}

/** The trial page's side of the bridge: messages in (on a background thread), answers and the theme out. */
private class TrialHost {
    var web: WebView? = null
    var onError: (String) -> Unit = {}
    var theme: Pair<Map<String, String>, Boolean> = emptyMap<String, String>() to false
    private var ready = false

    fun sendTheme() {
        if (ready) send(JSONObject().put("__tenkts", "theme").put("tokens", JSONObject(theme.first)).put("dark", theme.second))
    }

    private fun send(message: JSONObject) {
        web?.evaluateJavascript("window.postMessage($message, '*')", null)
    }

    @JavascriptInterface
    fun post(text: String) {
        val msg = try { JSONObject(text) } catch (e: JSONException) { return }
        web?.post {
            when (msg.optString("__tenkts")) {
                "ready" -> { ready = true; sendTheme() }
                "error" -> msg.optString("message").ifEmpty { null }?.let(onError)
                "call" -> answer(msg)
                else -> {}
            }
        }
    }

    private fun answer(msg: JSONObject) {
        val id = msg.opt("id") ?: return
        val reply = JSONObject().put("__tenkts", "result").put("id", id)
        when (msg.optString("method")) {
            "storage_get", "storage_set" -> reply.put("ok", true).put("value", JSONObject.NULL) // starts with nothing, keeps nothing
            "soundfont_current" -> reply.put("ok", true).put("value", SoundFontStore.pageInfo())
            else -> reply.put("ok", false).put("error", tr("Not available while trying an older version."))
        }
        send(reply)
    }
}
