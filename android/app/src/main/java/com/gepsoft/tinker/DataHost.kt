package com.gepsoft.tinker

import android.annotation.SuppressLint
import android.content.Context
import android.webkit.JavascriptInterface
import android.webkit.WebResourceRequest
import android.webkit.WebResourceResponse
import android.webkit.WebView
import android.webkit.WebViewClient
import androidx.webkit.WebViewAssetLoader
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeout
import org.json.JSONObject
import java.util.UUID
import java.util.concurrent.ConcurrentHashMap

// Shared data on GUN on Android (docs/GUN-SHARED-DATA-DESIGN.md): the desktop's data host
// (ui/js/data/gun-host.js, bundled as one script) runs in a web view that is never shown,
// loaded from the app's assets over https (WebViewAssetLoader, so IndexedDB keeps the copy),
// and this answers tinker.shared for apps on GUN, writes a page's rules when it is published,
// and starts it with the account's key pair. The pair is the account's on every device: the
// server keeps it sealed and hands it to each signed-in device (GET v1/gun/pair); the first
// device makes it here and keeps it there first. Apps never see the pair or the network.

/** The account's GUN key pair as another device kept it on the server; null before any did. */
private suspend fun ApiClient.gunPair(): JSONObject? {
    val (text, status) = response("v1/gun/pair", auth = true, allowMissing = true)
    return if (status == 404) null else JSONObject(text)
}

/** Keep the account's pair on the server (sealed there), registering its public halves. */
private suspend fun ApiClient.gunSavePair(pair: JSONObject) {
    val body = JSONObject().put("pub", pair.getString("pub")).put("epub", pair.getString("epub")).put("pair", pair)
    request("v1/gun/key", "PUT", body.toString(), auth = true)
}

/** The public halves of the key of the person at `email` (`{pub, epub, name}`); null when they have none yet. */
private suspend fun ApiClient.gunLookup(email: String): JSONObject? {
    val (text, status) = response("v1/gun/keys?email=${java.net.URLEncoder.encode(email, "UTF-8")}", auth = true, allowMissing = true)
    return if (status == 404) null else JSONObject(text)
}

/** Have the super node keep app `uid`'s data although it is not published (shared with members). */
private suspend fun ApiClient.gunKeep(uid: String) {
    request("v1/gun/spaces", "POST", JSONObject().put("uid", uid).toString(), auth = true)
}

/** Someone an app's data is shared with. `role`: "member" (may change it) or "viewer" (only looks). */
data class DataMember(val pub: String, val epub: String?, val role: String, val name: String) {
    fun json(): JSONObject = JSONObject().put("pub", pub).put("epub", epub ?: JSONObject.NULL).put("role", role).put("name", name)

    companion object {
        fun from(o: JSONObject) = DataMember(o.getString("pub"), o.optString("epub").takeIf { it.isNotEmpty() }, o.optString("role", "member"), o.optString("name"))
    }
}

/** Who has an app's data: its space (`owner`/`uid`), whether it is this account's, and the people. */
data class DataPeople(val owner: String, val uid: String, val mine: Boolean, val members: List<DataMember>)

object DataHost {
    private const val PAGE = "https://appassets.androidplatform.net/assets/datahost/datahost.html"
    private var web: WebView? = null
    private var loaded: CompletableDeferred<Unit>? = null
    private val waiting = ConcurrentHashMap<String, CompletableDeferred<String>>()
    private val starting = Mutex()
    /** `account/pub` the data host was started with. */
    private var started: String? = null
    private var pub: String? = null

    private object Native {
        @JavascriptInterface
        fun done(id: String, json: String) {
            waiting.remove(id)?.complete(json)
        }
    }

    @SuppressLint("SetJavaScriptEnabled")
    private suspend fun page(context: Context): WebView {
        val (view, ready) = withContext(Dispatchers.Main) {
            web?.let { return@withContext it to loaded!! }
            val ready = CompletableDeferred<Unit>()
            val assets = WebViewAssetLoader.Builder()
                .addPathHandler("/assets/", WebViewAssetLoader.AssetsPathHandler(context.applicationContext))
                .build()
            val view = WebView(context.applicationContext).apply {
                settings.javaScriptEnabled = true
                settings.domStorageEnabled = true
                settings.allowFileAccess = false
                settings.allowContentAccess = false
                addJavascriptInterface(Native, "TinkerDataNative")
                webViewClient = object : WebViewClient() {
                    override fun shouldInterceptRequest(view: WebView, request: WebResourceRequest): WebResourceResponse? =
                        // Its own files from the assets; the websocket to the super node is not a request seen here.
                        assets.shouldInterceptRequest(request.url)
                            ?: if (request.url.host == "appassets.androidplatform.net")
                                WebResourceResponse("text/plain", "utf-8", 404, "Not found", emptyMap(), "".byteInputStream())
                            else null

                    override fun shouldOverrideUrlLoading(view: WebView, request: WebResourceRequest) = true

                    override fun onPageFinished(view: WebView, url: String) {
                        ready.complete(Unit)
                    }

                    override fun onRenderProcessGone(view: WebView, detail: android.webkit.RenderProcessGoneDetail?): Boolean {
                        reset()
                        return true
                    }
                }
                loadUrl(PAGE)
            }
            web = view
            loaded = ready
            view to ready
        }
        withTimeout(20_000) { ready.await() }
        return view
    }

    /** The page is gone (its process ended): start again on the next call. */
    private fun reset() {
        web?.destroy()
        web = null
        loaded = null
        started = null
        pub = null
        for (d in waiting.values) d.completeExceptionally(ApiError.Server("Shared data stopped; try again."))
        waiting.clear()
    }

    /** One call to the page (datahost.js): its value, or its error as an ApiError. */
    private suspend fun call(context: Context, req: JSONObject, timeout: Long = 30_000): Any? {
        val view = page(context)
        val id = UUID.randomUUID().toString()
        val answer = CompletableDeferred<String>()
        waiting[id] = answer
        withContext(Dispatchers.Main) {
            view.evaluateJavascript("tinkerData.android(${JSONObject.quote(id)}, ${JSONObject.quote(req.toString())})", null)
        }
        val text = try {
            withTimeout(timeout) { answer.await() }
        } finally {
            waiting.remove(id)
        }
        val o = JSONObject(text)
        if (!o.optBoolean("ok")) throw ApiError.Server(o.optString("error").ifEmpty { "Shared data failed." })
        return if (o.isNull("value")) null else o.opt("value")
    }

    /** Start the data host with the account's pair (made and kept on the server the first time). */
    private suspend fun start(model: AppModel): String = starting.withLock { startLocked(model) }

    private suspend fun startLocked(model: AppModel): String {
        val relay = model.gunRelay ?: throw ApiError.Server(tr("Your Tinker server does not keep shared data yet."))
        val account = model.user?.id ?: throw ApiError.SignedOut()
        val context = model.getApplication<android.app.Application>()
        pub?.let { if (started?.startsWith("$account/") == true) return it }
        val pair = model.call { it.gunPair() } ?: run {
            val made = call(context, JSONObject().put("op", "makePair")) as JSONObject
            // The server first: a pair it refuses is not used.
            model.call { it.gunSavePair(made) }
            made
        }
        val req = JSONObject().put("op", "start").put("account", account).put("pair", pair)
            .put("relay", relay).put("arbiter", model.gunArbiter ?: JSONObject.NULL)
        val mine = (call(context, req) as JSONObject).getString("pub")
        started = "$account/$mine"
        pub = mine
        return mine
    }

    /** This account's GUN pub, starting the data host first (Publish sends it). */
    suspend fun ownerPub(model: AppModel): String = start(model)

    /** `shared_list` or `shared_op` for an app whose data is in space `owner`/`uid`. */
    suspend fun shared(model: AppModel, owner: String, uid: String, method: String, args: JSONObject): Any? {
        start(model)
        val req = JSONObject().put("op", "shared").put("owner", owner).put("uid", uid).put("method", method).put("args", args)
        return call(model.getApplication<android.app.Application>(), req)
    }

    /** After the server published the page and pinned its space: write its rules, certificates and code there. */
    suspend fun publish(model: AppModel, uid: String, collections: JSONObject, open: Boolean, code: String) {
        start(model)
        val req = JSONObject().put("op", "publish").put("uid", uid).put("collections", collections).put("open", open).put("code", code)
        call(model.getApplication<android.app.Application>(), req, timeout = 60_000)
    }

    /**
     * Share this account's app `uid` with the person at `email`, who must have signed in to Tinker on
     * this server once. `collections` (the app's tinker-shared block) are the space's rules when the app
     * was never published. Answers the space, `<owner>/<uid>`, for the copy sent to them.
     */
    suspend fun shareWith(model: AppModel, uid: String, email: String, collections: JSONObject?): String {
        val owner = start(model)
        val person = model.call { it.gunLookup(email) }
            ?: throw ApiError.Server(tr("Nobody with that address can receive shared data yet: they need to sign in to Tinker on this server once."))
        model.call { it.gunKeep(uid) }
        val req = JSONObject().put("op", "share").put("uid", uid).put("pub", person.getString("pub")).put("epub", person.getString("epub"))
            .put("name", person.optString("name")).put("role", "member").put("collections", collections ?: JSONObject.NULL)
        call(model.getApplication<android.app.Application>(), req, timeout = 60_000)
        return "$owner/$uid"
    }

    /** Who has the data of space `owner`/`uid` (null `owner`: this account's app `uid`). */
    suspend fun people(model: AppModel, owner: String?, uid: String): DataPeople {
        val me = start(model)
        val space = owner ?: me
        val v = call(model.getApplication<android.app.Application>(), JSONObject().put("op", "members").put("owner", space).put("uid", uid)) as JSONObject
        val list = v.optJSONArray("members")
        val members = (0 until (list?.length() ?: 0)).mapNotNull { i -> list?.optJSONObject(i)?.let(DataMember::from) }
        return DataPeople(space, uid, v.optBoolean("mine"), members)
    }

    suspend fun setRole(model: AppModel, uid: String, member: DataMember, role: String) {
        start(model)
        val req = JSONObject().put("op", "setRole").put("uid", uid).put("member", member.json()).put("role", role)
        call(model.getApplication<android.app.Application>(), req, timeout = 60_000)
    }

    suspend fun unshare(model: AppModel, uid: String, pub: String) {
        start(model)
        call(model.getApplication<android.app.Application>(), JSONObject().put("op", "unshare").put("uid", uid).put("pub", pub), timeout = 60_000)
    }

    /** The owner's settings of this account's app `uid` (`{open, code}`) for the Publish card; null when it has none. */
    suspend fun settings(model: AppModel, uid: String): JSONObject? {
        start(model)
        return call(model.getApplication<android.app.Application>(), JSONObject().put("op", "settings").put("uid", uid)) as? JSONObject
    }

    /** Signed out: forget the account's data host. */
    suspend fun stop() {
        withContext(Dispatchers.Main) { reset() }
    }
}
