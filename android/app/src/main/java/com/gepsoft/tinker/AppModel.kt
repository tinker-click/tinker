package com.gepsoft.tinker

import android.app.Application
import android.content.Context
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.lifecycle.AndroidViewModel
import androidx.compose.ui.graphics.ImageBitmap
import androidx.lifecycle.viewModelScope
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import org.json.JSONObject
import uniffi.tinker_ffi.Clarifier

class AppModel(application: Application) : AndroidViewModel(application) {
    enum class Phase { Loading, SignedOut, Ready }

    var phase by mutableStateOf(Phase.Loading); private set
    var serverUrl by mutableStateOf(""); private set
    var user by mutableStateOf<AuthUser?>(null); private set
    var apps by mutableStateOf<List<AppSummary>>(emptyList()); private set
    var listError by mutableStateOf<String?>(null); private set
    var isRefreshing by mutableStateOf(false); private set
    /** The server cannot be reached: the library shown is the one kept on this device. */
    var offline by mutableStateOf(false); private set
    /** What waits in the inbox (apps, invitations to groups, requests to join yours), for the count
     *  on the message box (InboxWatch); 0 without a signed-in server library. */
    var inboxWaiting by mutableStateOf(0); private set
    /** The server takes ratings of public apps. */
    var ratingsOn by mutableStateOf(false); private set
    /** The prompt clarifier the server gives (Coach.kt); in memory only, gone at sign-out. */
    private var serverClarifier: Clarifier? = null
    /** The one set up on this device (/classification-login). */
    private var ownClarifier: Clarifier? = null
    /** The one in use: your own wins for whoever may change the model, as on the desktop. */
    val clarifier: Clarifier? get() = (if (role.changesModel) ownClarifier else null) ?: serverClarifier

    /** Keep a classification model checked with `clarifierCheck` (null forgets it), and use it. */
    fun setOwnClarifier(login: OwnClarifierLogin?, key: String?): Boolean {
        val kept = config.setOwnClarifier(login, key)
        if (kept) loadOwnClarifier()
        return kept
    }

    private fun loadOwnClarifier() {
        val own = config.ownClarifierLogin
        val key = config.clarifierKey()
        ownClarifier = if (own != null && key != null) Clarifier(own.endpoint, key, own.model) else null
    }

    /** The server is a node of the person's own: its model login is "Your server". */
    val onOwnNode: Boolean get() = !onDevice && serverUrl.isNotEmpty() && serverUrl.trimEnd('/') != DEFAULT_SERVER
    /** The server offers Ask a question. */
    var chatOn by mutableStateOf(true); private set
    /** A password sign-in that may end with no model: say why (`loadAccount`). */
    private var explainNoModel = false
    /** Ask a question: the chat's questions and answers, until New chat (Chat.kt). */
    val chat = Chat()
    /** The server sends email for people (Share > Send by email…); without it the email app opens. */
    var mailOn by mutableStateOf(false); private set
    /** The super node and its arbiter, when the server keeps shared data on GUN (DataHost.kt). */
    var gunRelay: String? = null; private set
    var gunArbiter: String? = null; private set
    /** The most bytes the server takes for one stored file, when it says (`max_upload` in `v1/health`). */
    var maxUpload: Long? = null; private set
    /** What is being done to files a person added, such as "Processing image…" while a large or
     *  camera raw picture is made fit to store (`processingPictures`); shown with a spinner. */
    var processing by mutableStateOf<String?>(null)
    /** The server announces a newer version than this one (Update.kt); asked once a launch. */
    var update by mutableStateOf<UpdateNudge?>(null)
    private var askedUpdate = false
    /** The library is on this device, not on a server. */
    var onDevice by mutableStateOf(false); private set
    /** What is open on the stage and in the rail. */
    val workbench = Workbench()
    /** The person's picture (Avatar.kt), in memory only; null for none: their initials then. */
    var avatar by mutableStateOf<ImageBitmap?>(null); private set
    /** The apps' pictures, by app id. */
    var thumbs by mutableStateOf<Map<Int, ImageBitmap>>(emptyMap())
    /** A short message at the bottom of the screen, perhaps with Undo. */
    var toast by mutableStateOf<Toast?>(null); private set
    /** The look: the desktop's themes. */
    val themes = ThemeStore(application)
    /** Questions waiting for the user (an app's web request, the camera, …), oldest first. */
    var approvals by mutableStateOf<List<ApprovalRequest>>(emptyList())
    /** Web hosts allowed for good (kept on the server); loaded when first needed. */
    internal var allowedHosts: MutableSet<String>? = null
    /** The plan and credit, and Add credit on Google Play (Store.kt). */
    val credit = CreditStore(application, this)
    /** The web views of the apps running now, by app id (for their pictures). */
    internal val webViews = mutableMapOf<Int, java.lang.ref.WeakReference<android.webkit.WebView>>()
    /** Apps whose picture was already tried this session. */
    internal val thumbTried = mutableSetOf<Int>()

    val role get() = user?.accountRole ?: Role.Administrator

    private val prefs = application.getSharedPreferences("tinker", Context.MODE_PRIVATE)
    private val storage = application.getSharedPreferences("tinker_storage", Context.MODE_PRIVATE)
    private val store = SecureStore(application)
    /** Blank windows apps opened (`window.open`), across the stages. */
    val popups = Popups()
    /** Folders the person shared with the model and apps (Settings → Shared folders). */
    val folders = SharedFolders(application)
    /** Design systems, and the one new apps use. */
    val designs = DesignSystems()
    /** The model this device asks, and the person's settings for it. */
    val config = ModelConfig(application, store)
    /** MCP servers the person added (the connectors). */
    val mcp = McpHub(application, store)
    /** The desktop's connectors: databases, email, plugins (DataConnectors.kt). */
    val data = ConnectorStore(application)
    /** The key the connectors' secrets are sealed with (Security.kt). */
    val vault = VaultStore(store)
    /** What the model sees of databases with privacy on, and the privacy log (kept out of backups). */
    val privacy = uniffi.tinker_ffi.Privacy(java.io.File(application.noBackupFilesDir, "privacy.sqlite").path)
    /** The stages, one per destination (a new app, or a saved one), made when first shown. */
    private val sessions = mutableMapOf<Workbench.Destination, StageSession>()
    /** Saved layouts (the desktop's /layout), kept in the app's files in the desktop's format. */
    val layoutShelf = uniffi.tinker_ffi.LayoutShelf(java.io.File(application.filesDir, "Layouts").path)
    /** Show the other open apps in a rail beside the stage (Settings; the desktop's /mode). */
    var rail by mutableStateOf(application.getSharedPreferences("tinker", Context.MODE_PRIVATE).getBoolean("rail", true))
        private set
    fun showRail(on: Boolean) {
        rail = on
        prefs.edit().putBoolean("rail", on).apply()
    }
    /** The welcome tour's samples are done with: the person sent a request of their own, or skipped them. */
    var welcomed by mutableStateOf(application.getSharedPreferences("tinker", Context.MODE_PRIVATE).getBoolean("welcomed", false))
        private set
    fun welcome(done: Boolean) {
        if (welcomed == done) return
        welcomed = done
        prefs.edit().putBoolean("welcomed", done).apply()
    }

    /** The window is wide (a tablet's layout) and dark: what the model is told about the device. Set by the UI. */
    var wideScreen = true
    var darkMode = false

    init {
        Strings.init(application)
        // The engine's debug log, error reports and the chatter box listen from here.
        uniffi.tinker_ffi.debugInstall()
        // App pages show the real values where the model wrote privacy placeholders (WidgetWebView).
        Runtime.reveal = { html -> revealScript(html) }
        SlashCommands.init(application)
        StageZoom.init(application)
        SoundFontStore.init(application)
        SpeechStore.init(application)
        // A stage with nothing on it is not worth parking in the rail.
        workbench.isIdle = { d -> sessions[d]?.isIdle ?: (d is Workbench.Destination.New) }
        workbench.isWide = { wideScreen }
    }

    /** Apps changed in the library (a restored version, an undone delete): stages
     *  showing saved apps start afresh from the library (one that is busy stays). */
    fun reloadStages() {
        sessions.keys.retainAll { it is Workbench.Destination.New || sessions[it]?.busy == true }
        workbench.reload()
    }
    internal val kept = OfflineLibrary(application)
    /** The server (or the library on the device) the app talks to; null when signed out. */
    internal var client: ApiClient? = null
        private set

    init {
        serverUrl = prefs.getString("serverURL", "") ?: ""
        user = prefs.getString("user", null)?.let { runCatching { AuthUser.from(JSONObject(it)) }.getOrNull() }
        val token = runCatching { store.token }.getOrNull()
        val base = runCatching { ApiClient.normalize(serverUrl) }.getOrNull()
        val local = if (prefs.getBoolean(ON_DEVICE_KEY, false)) runCatching { onDeviceClient(application) }.getOrNull() else null
        when {
            local != null -> start(local, ON_DEVICE_USER)
            !token.isNullOrEmpty() && base != null -> start(ApiClient(base, token), user)
            else -> phase = Phase.SignedOut
        }
    }

    /** Show the library `client` reaches (at launch, keeping the phase until the list is in). */
    private fun start(c: ApiClient, who: AuthUser?) {
        client = c
        user = who
        onDevice = c.isOnDevice
        viewModelScope.launch {
            refreshNow()
            loadAccount()
            loadAvatar()
            // The credit, and any Play purchase the server has not seen yet (Store.kt).
            credit.resumed()
            themes.sync(c)
            runCatching { call { designs.load(it) } }
        }
    }

    /** Show the library `client` reaches, after signing in or choosing the device. */
    private fun opened(c: ApiClient, who: AuthUser) {
        apps = emptyList()
        thumbs = emptyMap()
        avatar = null
        sessions.clear()
        workbench.reset()
        start(c, who)
        phase = Phase.Ready
    }

    fun signedIn(session: SessionInfo, server: String, byPassword: Boolean = false) {
        explainNoModel = byPassword
        serverUrl = server
        prefs.edit().putString("serverURL", server).putString("user", session.user.toJson()).apply()
        store.token = session.token
        opened(ApiClient(server, session.token), session.user)
    }

    /** Use Tinker without a server, from the sign-in screen. */
    fun useOnDevice() {
        val c = onDeviceClient(getApplication())
        prefs.edit().putBoolean(ON_DEVICE_KEY, true).apply()
        opened(c, ON_DEVICE_USER)
    }

    /** Ask the server again for the model it gives this person. Only an answer changes what is kept: a request
     *  that fails (no network, the server restarting) leaves the login as it was and marks it not known, so the
     *  next chance asks again (`resolveModel`, coming back to the app, Settings). Before this, one failure at
     *  launch left the app asking for an API key until it was reopened. */
    suspend fun refreshModelLogin() {
        val c = client ?: return
        if (onDevice) return
        if (!role.usesModel) {
            config.serverLogin = null
            config.awaitsConfirmation = false
            config.modelLoginKnown = true
            return
        }
        val given = runCatching { c.modelLogin() }.getOrNull()
        if (given == null) {
            config.modelLoginKnown = false
            return
        }
        config.serverLogin = given.login
        config.awaitsConfirmation = given.unconfirmed
        config.modelLoginKnown = true
    }

    /** The model a request goes to (`ModelConfig.resolve`); when there is none and the server's model login was
     *  never had, asks the server once more first. */
    suspend fun resolveModel(): Resolved {
        val first = config.resolve()
        if (first is Resolved.Ready || onDevice || config.modelLoginKnown) return first
        refreshModelLogin()
        return config.resolve()
    }

    /** The person's role and whether the server takes ratings, which can change on the server between launches. */
    private suspend fun loadAccount() {
        val c = client ?: return
        runCatching { c.me() }.getOrNull()?.let { me ->
            user = me
            if (!onDevice) prefs.edit().putString("user", me.toJson()).apply()
        }
        config.role = role
        refreshModelLogin()
        // The server gives a password account no model until its address is confirmed (204 on /v1/model-login,
        // with x-tinker-unconfirmed).
        if (explainNoModel && role.usesModel && config.serverLogin == null && config.awaitsConfirmation) {
            show(tr("No model yet. If the server mailed you a link, open it to confirm your address, then sign in again."))
        }
        explainNoModel = false
        serverClarifier = if (role.usesModel) runCatching { c.clarifier() }.getOrNull() else null
        loadOwnClarifier()
        val health = runCatching { c.health() }.getOrNull()
        ratingsOn = health?.ratings ?: false
        mailOn = health?.mail ?: false
        chatOn = health?.chat ?: true
        gunRelay = health?.gunRelay
        gunArbiter = health?.gunArbiter
        maxUpload = health?.maxUpload
        if (!askedUpdate && health != null) {
            askedUpdate = true
            health.release?.nudge(BuildConfigVersion.name)?.let { n ->
                if (n.required || !n.snoozed(getApplication())) update = n
            }
        }
        vault.load(this)
        data.load(this)
    }

    /** The person's picture, asked of the server again. */
    suspend fun loadAvatar() {
        // Only the newest ask counts: the start's ask must not land over the one after an upload.
        val asked = ++avatarAsks
        val picture = runCatching { call { it.avatar() } }.getOrNull()?.let { Avatars.decode(it) }
        if (asked == avatarAsks) avatar = picture
    }
    private var avatarAsks = 0

    /** Keep `picture` as the person's picture. With `onlyIfNone`, not over one they already have
     *  (a browser sign-in from the create-account form that found an account). */
    suspend fun setAvatar(picture: AvatarPicture, onlyIfNone: Boolean = false) {
        if (onlyIfNone && call { it.avatar() } != null) return loadAvatar()
        call { it.putAvatar(picture.data, picture.type) }
        loadAvatar()
    }

    /** Back to their initials. */
    suspend fun removeAvatar() {
        call { it.deleteAvatar() }
        avatarAsks++
        avatar = null
    }

    /** Back to sign-in. On the device, nothing to sign out of: the library is kept for next time. */
    fun signOut() {
        val old = client
        if (onDevice) {
            prefs.edit().putBoolean(ON_DEVICE_KEY, false).apply()
        } else {
            viewModelScope.launch { old?.signOut() }
            runCatching { store.token = null }
            prefs.edit().remove("user").apply()
        }
        client = null
        user = null
        avatar = null
        viewModelScope.launch { DataHost.stop() } // the account's shared data and key go with it
        apps = emptyList()
        thumbs = emptyMap()
        toast = null
        sessions.values.forEach { it.stop() }
        sessions.clear()
        config.serverLogin = null
        config.awaitsConfirmation = false
        config.modelLoginKnown = false
        credit.reset()
        serverClarifier = null
        vault.forget(this)
        data.clear()
        allowedHosts = null
        thumbTried.clear()
        approvals.forEach { it.answer.complete(ApprovalRequest.Decision.Deny) }
        kept.clear()
        offline = false
        onDevice = false
        listError = null
        workbench.reset()
        chat.turns.clear()
        chat.picked = null
        inboxJob?.cancel()
        inboxWaiting = 0
        phase = Phase.SignedOut
    }

    fun refresh() {
        viewModelScope.launch { refreshNow() }
    }

    private var inboxJob: kotlinx.coroutines.Job? = null

    /** Check the inbox now, then every few minutes (InboxWatch); again from the start when that setting changes. */
    /** What the server switches on and off (ratings, Ask a question), looked at again while Tinker is on screen. */
    suspend fun watchCapabilities() {
        while (true) {
            kotlinx.coroutines.delay(60_000)
            if (!TurnNotice.visible || onDevice) continue
            val health = runCatching { client?.health() }.getOrNull() ?: continue
            ratingsOn = health.ratings
            chatOn = health.chat
        }
    }

    fun watchInbox() {
        inboxJob?.cancel()
        inboxJob = viewModelScope.launch {
            while (true) {
                checkInbox()
                delay(InboxWatch.minutes(getApplication()) * 60_000L)
            }
        }
    }

    /** The inbox screen closed: count again what is left after accepting and declining. */
    fun recountInbox() {
        if (phase == Phase.Ready && !onDevice) viewModelScope.launch { checkInbox() }
    }

    /** Never asks to sign in: signed out or offline, it just tries again next time. The groups'
     *  part counts as empty when only it fails, as on the desktop. */
    private suspend fun checkInbox() {
        val c = client ?: return
        if (onDevice) { inboxWaiting = 0; return }
        if (offline) return
        val apps = runCatching { c.inbox(pictures = false) }.getOrNull() ?: return
        val groups = runCatching { c.groupInbox() }.getOrDefault(GroupInbox.empty)
        val items = InboxWatch.waiting(apps, groups)
        inboxWaiting = items.size
        val fresh = InboxWatch.fresh(getApplication(), items)
        if (fresh.isEmpty()) return
        val body = InboxWatch.message(fresh)
        if (!InboxWatch.notify(getApplication(), body)) show(body)
    }

    suspend fun refreshNow() {
        val c = client ?: return
        isRefreshing = true
        try {
            apps = if (onDevice) c.listApps().sortedByDescending { it.lastUsedAt } else syncedApps(c)
            listError = null
            offline = false
            if (phase == Phase.Loading) phase = Phase.Ready
            loadThumbs()
        } catch (e: ApiError.SignedOut) {
            signOut()
        } catch (e: ApiError.Network) {
            // Unreachable: show the library kept on this device, if there is one.
            val list = kept.list()
            if (!list.isNullOrEmpty()) {
                if (apps.isEmpty()) apps = list
                if (thumbs.isEmpty()) thumbs = kept.thumbs().decoded()
                offline = true
                listError = null
            } else {
                listError = e.message
            }
        } catch (e: ApiError) {
            listError = e.message
        } finally {
            isRefreshing = false
            if (phase == Phase.Loading) phase = Phase.Ready
        }
    }

    /** The list of apps, kept whole on this device for offline use and brought up to date by
     *  asking only for the ones that changed, so that opening an app costs one row. It is saved
     *  only once all of it came: a failure part-way leaves what was kept, to try again next time. */
    private suspend fun syncedApps(c: ApiClient): List<AppSummary> {
        val revs = try {
            c.appRevs()
        } catch (e: ApiError.Network) {
            throw e
        } catch (e: ApiError.SignedOut) {
            throw e
        } catch (e: ApiError) {
            emptyMap() // An older server has none: the whole list, below.
        } catch (e: org.json.JSONException) {
            emptyMap()
        }
        val list = kept.list().orEmpty()
        val keptRevs = kept.appRevs()
        val have = list.associateBy { it.id }
        val wanted = revs.keys.filter { it !in have || keptRevs[it] != revs[it] }
        if (revs.isNotEmpty() && wanted.isEmpty() && list.size == revs.size) {
            return list.sortedByDescending { it.lastUsedAt }
        }
        // Nothing to go by, or so much changed that asking for it all is no worse.
        val fresh = if (revs.isEmpty() || list.isEmpty() || wanted.size > 200) {
            c.listApps()
        } else {
            val changed = HashMap<Int, AppSummary>()
            for (chunk in wanted.chunked(100)) {
                c.appsByIds(chunk).forEach { changed[it.id] = it }
            }
            // One asked for and not answered was deleted just now.
            val asked = wanted.toSet()
            revs.keys.mapNotNull { id -> if (id in asked) changed[id] else have[id] }
        }
        val sorted = fresh.sortedByDescending { it.lastUsedAt }
        kept.saveList(sorted, serverUrl)
        val listed = sorted.map { it.id }.toSet()
        kept.saveAppRevs(revs.filterKeys { it in listed })
        return sorted
    }

    /** The HTML of one app. A rejected session signs out and rethrows for the caller to show. */
    suspend fun load(app: AppSummary): CachedApp {
        val c = client ?: throw ApiError.SignedOut()
        try {
            val found = c.app(app.id) ?: throw ApiError.Server(tr("This app no longer exists."))
            viewModelScope.launch { c.touch(app.id) }
            if (!onDevice) kept.saveApp(found)
            return found
        } catch (e: ApiError.SignedOut) {
            signOut()
            throw e
        } catch (e: ApiError.Network) {
            // Offline: the copy kept when it was last opened.
            kept.app(app.id)?.let { offline = true; return it }
            throw e
        }
    }

    /** The stage for a destination, made the first time it is asked for. Stages that
     *  are no longer on screen or in the rail are let go (a busy one is kept). */
    fun session(d: Workbench.Destination): StageSession = sessions.getOrPut(d) {
        val keep = setOfNotNull(workbench.selection) + workbench.parked + listOfNotNull(workbench.phoneApp?.let { Workbench.Destination.App(it) })
        sessions.keys.retainAll { it in keep || sessions[it]?.busy == true }
        StageSession(this, (d as? Workbench.Destination.App)?.id)
    }

    /** The tools the person turned off for the model (`/model-tools`, kept with the account). */
    suspend fun toolsOff(): Set<String> = runCatching {
        val raw = call { it.metaGet(uniffi.tinker_ffi.toolsOffKey()) } ?: return emptySet()
        val a = org.json.JSONArray(raw)
        List(a.length()) { a.getString(it) }.toSet()
    }.getOrDefault(emptySet())

    /** Whether the system prompt is sent automatically, only the parts a request needs (the
     *  desktop's prompt mode, experimental), rather than whole. Kept in the library like the
     *  tool switches, so it follows the person. */
    suspend fun autoPrompt(): Boolean =
        uniffi.tinker_ffi.promptModeIsAuto(runCatching { call { it.metaGet(uniffi.tinker_ffi.promptModeKey()) } }.getOrNull())

    /** The `/model-tools` review: every request first shows the tools the prompt clarifier
     *  picked, and the others, to turn on or off. Kept in the library like the desktop's. */
    suspend fun reviewTools(): Boolean =
        runCatching { call { it.metaGet(uniffi.tinker_ffi.toolsReviewKey()) } }.getOrNull() == "1"

    /** The `/prompt-select-system` review, with the automatic prompt only: every request first shows
     *  the parts of the prompt the prompt clarifier picked, and the others, to turn on or off. */
    suspend fun reviewParts(): Boolean =
        runCatching { call { it.metaGet(uniffi.tinker_ffi.partsReviewKey()) } }.getOrNull() == "1"

    suspend fun setReviewParts(on: Boolean) {
        runCatching { call { it.metaSet(uniffi.tinker_ffi.partsReviewKey(), if (on) "1" else "0") } }
    }

    suspend fun setReviewTools(on: Boolean) {
        runCatching { call { it.metaSet(uniffi.tinker_ffi.toolsReviewKey(), if (on) "1" else "0") } }
    }

    suspend fun setAutoPrompt(auto: Boolean) {
        runCatching { call { it.metaSet(uniffi.tinker_ffi.promptModeKey(), uniffi.tinker_ffi.promptModeStored(auto)) } }
    }

    /** Runs a server call; a lapsed session signs out. */
    suspend fun <T> call(work: suspend (ApiClient) -> T): T {
        val c = client ?: throw ApiError.SignedOut()
        try {
            return work(c)
        } catch (e: ApiError.SignedOut) {
            signOut()
            throw e
        }
    }

    /** Runs `block` for as long as the model lives (past the screen that asked for it). */
    fun launch(block: suspend () -> Unit) {
        viewModelScope.launch { block() }
    }

    /** The pictures kept here, with the ones that changed fetched. Many changed (or a server
     *  from before fingerprints, or the library on this device): all of them at once. */
    private suspend fun loadThumbs() {
        val revs = if (onDevice) null else runCatching { call { it.appThumbRevs() } }.getOrNull()
        val known = kept.thumbRevs()
        val old = kept.thumbs()
        val changed = revs?.filter { (id, rev) -> known[id] != rev || id !in old }?.keys
        val all = if (revs != null && changed != null && changed.size <= 20) {
            old.filterKeys { it in revs } + changed.mapNotNull { id ->
                runCatching { call { it.appThumb(id) } }.getOrNull()?.let { id to it }
            }
        } else {
            runCatching { call { it.appThumbs() } }.getOrNull() ?: return
        }
        if (!onDevice) {
            kept.saveThumbs(all)
            kept.saveThumbRevs(revs ?: emptyMap())
        }
        thumbs = all.decoded()
    }

    // MARK: messages

    fun show(message: String, action: String? = null, perform: (suspend () -> Unit)? = null) {
        val t = Toast(message, action, perform)
        toast = t
        viewModelScope.launch {
            delay(if (perform == null) 3000 else 6000)
            if (toast === t) toast = null
        }
    }

    fun dismissToast() {
        toast = null
    }

    /** Run a library change; say what went wrong, if anything. */
    suspend fun perform(what: String, work: suspend () -> Unit) {
        try {
            work()
        } catch (e: ApiError) {
            show("$what: ${e.message}")
        }
    }

    // MARK: storage

    /** `tinker.storage`: one set of keys for every app, as on the desktop, kept with
     *  the account so it follows the person between devices; a copy on the device
     *  answers when the server cannot be reached. Values are JSON text. */
    suspend fun storageGet(key: String, appId: Int?): String? {
        val cacheKey = "storage.cache.$key"
        val raw = try {
            call { it.metaGet("storage.$key") }.also {
                storage.edit().apply { if (it == null) remove(cacheKey) else putString(cacheKey, it) }.apply()
            }
        } catch (e: ApiError) {
            return storage.getString(cacheKey, null)
        }
        if (raw != null || appId == null) return raw
        // Kept on this device, per app, by an earlier version: move it to the account.
        val old = storage.getString("storage.$appId.$key", null)
            ?.let { runCatching { org.json.JSONArray(it).get(0) }.getOrNull() }
            ?.let { org.json.JSONArray().put(it).toString().removePrefix("[").removeSuffix("]") }
            ?: return null
        runCatching { storageSet(key, old) }
        storage.edit().remove("storage.$appId.$key").apply()
        return old
    }

    /** `json` null deletes the key. */
    suspend fun storageSet(key: String, json: String?) {
        val cacheKey = "storage.cache.$key"
        storage.edit().apply { if (json == null) remove(cacheKey) else putString(cacheKey, json) }.apply()
        call { if (json == null) it.metaDelete("storage.$key") else it.metaSet("storage.$key", json) }
    }

    private companion object {
        const val ON_DEVICE_KEY = "libraryOnDevice"
    }
}
