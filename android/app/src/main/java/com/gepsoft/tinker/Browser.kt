package com.gepsoft.tinker

import android.annotation.SuppressLint
import android.content.Context
import android.graphics.Bitmap
import android.net.Uri
import android.os.Message
import android.view.ViewGroup
import android.webkit.WebResourceRequest
import android.webkit.WebView
import android.webkit.WebViewClient
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material.icons.automirrored.filled.ArrowForward
import androidx.compose.material.icons.automirrored.filled.ExitToApp
import androidx.compose.material.icons.filled.Add
import androidx.compose.material.icons.filled.Close
import androidx.compose.material.icons.filled.Refresh
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import uniffi.tinker_ffi.normalizeUrl

// Web pages and second windows, as on the desktop (Browser.swift; src-tauri's
// browser.rs and popups.rs).
//
// - The browser: a page an app or the model opens (`tinker.browse`, `open_url`, a
//   link the person taps) shows on the stage, over the app, with an address bar.
//   The app keeps running beneath it and is back when the page closes.
// - Popups: an app's `window.open("", name)` gives it a blank window to fill (a
//   presenter view, a second display). It opens as a dialog, shows only `about:`
//   pages and opens nothing further; it closes with the app that opened it.

/** A web page on the stage. Its web view lives as long as the page, not the view showing it. */
@SuppressLint("SetJavaScriptEnabled")
class BrowserPage(context: Context, url: Uri) {
    var url by mutableStateOf<Uri?>(url); private set
    var title by mutableStateOf(""); private set
    var loading by mutableStateOf(false); private set
    var progress by mutableFloatStateOf(0f); private set
    var canGoBack by mutableStateOf(false); private set
    var canGoForward by mutableStateOf(false); private set

    val webView: WebView = WebView(context.applicationContext).apply {
        settings.javaScriptEnabled = true
        settings.domStorageEnabled = true
        settings.allowFileAccess = false
        settings.allowContentAccess = false
        settings.mediaPlaybackRequiresUserGesture = false
        webViewClient = object : WebViewClient() {
            // Only web pages; never file:, javascript: or other apps' schemes. Mail and phone links go to their apps.
            override fun shouldOverrideUrlLoading(view: WebView, request: WebResourceRequest): Boolean {
                val scheme = request.url.scheme?.lowercase() ?: ""
                if (scheme in listOf("http", "https", "about", "blob", "data")) return false
                if (scheme in listOf("mailto", "tel", "sms")) openPage(view.context, request.url)
                return true
            }

            override fun onPageStarted(view: WebView, address: String?, favicon: Bitmap?) {
                loading = true
                address?.let { this@BrowserPage.url = Uri.parse(it) }
                history(view)
            }

            override fun onPageFinished(view: WebView, address: String?) {
                loading = false
                address?.let { this@BrowserPage.url = Uri.parse(it) }
                history(view)
            }

            override fun doUpdateVisitedHistory(view: WebView, address: String?, isReload: Boolean) {
                address?.let { this@BrowserPage.url = Uri.parse(it) }
                history(view)
            }
        }
        webChromeClient = object : FullScreenChrome() {
            override fun onProgressChanged(view: WebView, newProgress: Int) { this@BrowserPage.progress = newProgress / 100f }
            override fun onReceivedTitle(view: WebView, t: String?) { this@BrowserPage.title = t ?: "" }
        }
        loadUrl(url.toString())
    }

    private fun history(view: WebView) {
        canGoBack = view.canGoBack()
        canGoForward = view.canGoForward()
    }

    fun load(address: Uri) {
        url = address
        webView.loadUrl(address.toString())
    }

    /** What someone typed in the address bar: an address, or words to search for. */
    fun go(typed: String) {
        val t = typed.trim()
        if (t.isEmpty()) return
        runCatching { normalizeUrl(t) }.getOrNull()?.let { load(Uri.parse(it)) }
    }

    fun stopOrReload() = if (loading) webView.stopLoading() else webView.reload()

    fun destroy() {
        (webView.parent as? ViewGroup)?.removeView(webView)
        webView.destroy()
    }
}

/** Turn the page on screen into a library app, as the desktop's `/save-app` does on its browser view: a small
 *  launcher, titled with the page's host, that opens the page in the browser. One saved already is reused. */
suspend fun AppModel.saveWebPage(url: android.net.Uri?) {
    if (url == null) return show(tr("There is no page to save."))
    if (!role.createsApps) return show(tr("Your account cannot create new apps. Open one from Discover to use or change it."))
    perform(tr("Could not save the page")) {
        val page = try {
            uniffi.tinker_ffi.webPageApp(url.toString())
        } catch (e: uniffi.tinker_ffi.CoreException) {
            throw ApiError.Server(e.describe())
        }
        val existing = call { it.findByHtml(page.html) }
        if (existing == null) call { it.insertApp(page.title, page.title, page.html, "", "", "") }
        refreshNow()
        show(if (existing == null) tr("%@ is in your library now.", page.title) else tr("%@ is in your library already.", page.title))
    }
}

/** The page on the stage with its address bar: at the top on a tablet, at the bottom on a phone (where the thumb is). */
@Composable
fun BrowserPane(page: BrowserPage, wide: Boolean, close: () -> Unit, modifier: Modifier = Modifier, save: (() -> Unit)? = null) {
    Surface(modifier.fillMaxSize(), color = MaterialTheme.colorScheme.surface) {
        Column {
            if (wide) { BrowserBar(page, close, save); HorizontalDivider() }
            Box(Modifier.weight(1f).fillMaxWidth()) {
                HostedWebView(page.webView, Modifier.fillMaxSize())
                if (page.loading) {
                    LinearProgressIndicator(progress = { maxOf(page.progress, 0.05f) }, Modifier.fillMaxWidth().align(Alignment.TopCenter))
                }
            }
            if (!wide) { HorizontalDivider(); BrowserBar(page, close, save) }
        }
    }
}

@Composable
private fun BrowserBar(page: BrowserPage, close: () -> Unit, save: (() -> Unit)?) {
    var address by remember { mutableStateOf(page.url?.toString() ?: "") }
    var editing by remember { mutableStateOf(false) }
    val context = LocalContext.current
    LaunchedEffect(page.url) { if (!editing) address = page.url?.toString() ?: "" }
    Row(Modifier.fillMaxWidth().padding(horizontal = 4.dp, vertical = 4.dp), verticalAlignment = Alignment.CenterVertically) {
        IconButton(onClick = { page.webView.goBack() }, enabled = page.canGoBack) {
            Icon(Icons.AutoMirrored.Filled.ArrowBack, contentDescription = tr("Back"))
        }
        IconButton(onClick = { page.webView.goForward() }, enabled = page.canGoForward) {
            Icon(Icons.AutoMirrored.Filled.ArrowForward, contentDescription = tr("Forward"))
        }
        OutlinedTextField(
            address, { address = it },
            Modifier.weight(1f).heightIn(min = 48.dp).onFocusChanged { editing = it.isFocused },
            singleLine = true, shape = RoundedCornerShape(12.dp),
            placeholder = { Text(tr("Address")) },
            textStyle = MaterialTheme.typography.bodyMedium,
            keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Uri, imeAction = ImeAction.Go, autoCorrectEnabled = false),
            keyboardActions = KeyboardActions(onGo = { page.go(address) }),
        )
        IconButton(onClick = { page.stopOrReload() }) {
            Icon(if (page.loading) Icons.Default.Close else Icons.Default.Refresh, contentDescription = if (page.loading) tr("Stop loading") else tr("Reload"))
        }
        if (save != null) IconButton(onClick = save) {
            Icon(Icons.Default.Add, contentDescription = tr("Save the page as an app"))
        }
        IconButton(onClick = { page.url?.let { openPage(context, it) } }) {
            Icon(Icons.AutoMirrored.Filled.ExitToApp, contentDescription = tr("Open in the browser"))
        }
        TextButton(onClick = close) { Text(tr("Close")) }
    }
}

/** A web view made elsewhere, shown here (taken from wherever it was shown before). */
@Composable
fun HostedWebView(view: WebView, modifier: Modifier = Modifier) {
    AndroidView(
        modifier = modifier,
        factory = { (view.parent as? ViewGroup)?.removeView(view); view },
        onRelease = { (it.parent as? ViewGroup)?.removeView(it) },
    )
}

// MARK: popups

/** A blank window an app opened to fill (`window.open("", name)`). */
class Popup(val webView: WebView, val opener: WebView) {
    var title by mutableStateOf("")
}

/** Every open popup, across the stages and windows (AppModel.popups). */
class Popups {
    var open by mutableStateOf<List<Popup>>(emptyList()); private set

    /** A new popup for `opener`'s `window.open`, or false when there are too many (as on the desktop). */
    @SuppressLint("SetJavaScriptEnabled")
    fun make(opener: WebView, resultMsg: Message, openPage: (Uri) -> Unit): Boolean {
        if (open.size >= MAX) return false
        val web = WebView(opener.context)
        val popup = Popup(web, opener)
        web.settings.javaScriptEnabled = true
        web.settings.domStorageEnabled = true
        web.settings.allowFileAccess = false
        web.settings.allowContentAccess = false
        web.webViewClient = object : WebViewClient() {
            // Blank pages only: the app fills them itself. A web address goes to the stage's browser.
            override fun shouldOverrideUrlLoading(view: WebView, request: WebResourceRequest): Boolean {
                val scheme = request.url.scheme?.lowercase()
                if (scheme == "about") return false
                if (scheme == "http" || scheme == "https") {
                    openPage(request.url)
                    if (view.copyBackForwardList().size == 0) close(popup)
                }
                return true
            }
        }
        web.webChromeClient = object : FullScreenChrome() {
            override fun onReceivedTitle(view: WebView, t: String?) { popup.title = t ?: "" }
            override fun onCloseWindow(window: WebView) = close(popup)
        }
        (resultMsg.obj as WebView.WebViewTransport).webView = web
        resultMsg.sendToTarget()
        open = open + popup
        return true
    }

    fun close(popup: Popup) {
        if (popup !in open) return
        open = open - popup
        (popup.webView.parent as? ViewGroup)?.removeView(popup.webView)
        popup.webView.destroy()
    }

    /** The app that opened them has gone. */
    fun closeFrom(opener: WebView) = open.filter { it.opener === opener }.forEach(::close)

    companion object {
        const val MAX = 8
    }
}

/** The open popups, as dialogs over everything. */
@Composable
fun PopupDialogs(model: AppModel) {
    for (popup in model.popups.open) {
        Dialog(onDismissRequest = { model.popups.close(popup) }, properties = DialogProperties(usePlatformDefaultWidth = false)) {
            Surface(Modifier.fillMaxWidth(0.9f).fillMaxSize(0.85f), shape = RoundedCornerShape(16.dp)) {
                Column {
                    Row(Modifier.fillMaxWidth().padding(start = 16.dp, end = 4.dp).height(48.dp), verticalAlignment = Alignment.CenterVertically) {
                        Text(popup.title.ifEmpty { tr("Window") }, Modifier.weight(1f), style = MaterialTheme.typography.titleMedium, maxLines = 1)
                        TextButton(onClick = { model.popups.close(popup) }) { Text(tr("Close")) }
                    }
                    HorizontalDivider()
                    HostedWebView(popup.webView, Modifier.weight(1f).fillMaxWidth())
                }
            }
        }
    }
}
