package com.gepsoft.tinker

import android.Manifest
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.text.format.Formatter
import android.util.Base64
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import org.json.JSONArray
import org.json.JSONObject
import org.json.JSONTokener
import uniffi.tinker_ffi.CoreException
import uniffi.tinker_ffi.ask
import uniffi.tinker_ffi.checkTheme
import uniffi.tinker_ffi.connectorsSummary
import uniffi.tinker_ffi.libraryToolDescribe
import uniffi.tinker_ffi.libraryToolInfos
import uniffi.tinker_ffi.normalizeUrl
import uniffi.tinker_ffi.shownNote
import uniffi.tinker_ffi.shownRecordKey
import uniffi.tinker_ffi.webRequest
import uniffi.tinker_ffi.webRequestForModel
import uniffi.tinker_ffi.webRequestInfo

/**
 * What a running app reaches through `window.tinker`, and what the model's tools
 * do on Android (Bridge.swift, LibraryTools.swift, Creations.swift; the desktop's
 * src-tauri/src/agent/widget.rs and ui/js/widgets/bridge.js): storage, the model,
 * the web after the user allows it, pages in a browser, stored files, the camera
 * and microphone, and the app library. One per stage: what the user allows "this
 * session" lasts as long as it.
 */
class Bridge(private val model: AppModel, private val session: StageSession) {
    /** What the user allowed for this stage's session (`approve`'s keys). */
    private val grants get() = session.grants
    private val context: Context get() = model.getApplication()

    /** One call from the app on the stage (`fromModel` false), or one of the model's
     *  tools. Answers a JSON value (org.json, or a plain string), or null. */
    suspend fun handle(method: String, args: JSONObject, fromModel: Boolean = false, midi: MidiClient? = null, speaker: Speaker? = null): Any? = try {
        call(method, args, fromModel, midi, speaker).also { if (!fromModel) noteShown(method, args, it) }
    } catch (e: CoreException) {
        throw ApiError.Server(e.describe())
    }

    /** A picture the app on the stage showed (a stored one, one in a shared folder, one from
     *  the web) is noted, so publishing it offers the pictures it needs (`ShownPictures`).
     *  Nothing is noted while the assistant is at work (it may be changing the app). */
    private fun noteShown(method: String, args: JSONObject, result: Any?) {
        if (method !in ShownPictures.METHODS || session.busy) return
        val shown = session.shown ?: return
        val id = shown.appId ?: return
        val call = runCatching { ShownPictures.call(method, args, result) }.getOrNull() ?: return
        model.launch { runCatching { ShownPictures.note(model, id, shown.version, call) } }
    }

    private suspend fun approve(title: String, detail: String, longer: String, key: String, fromModel: Boolean, host: String? = null) =
        model.approve(title, detail, longer, key, grants, host, fromModel)

    private suspend fun call(method: String, args: JSONObject, fromModel: Boolean, midi: MidiClient?, speaker: Speaker?): Any? = when (method) {
        "storage_get" -> model.storageGet(text(args, "key"), session.shown?.appId)?.let { JSONTokener(it).nextValue() }
        "storage_set" -> {
            val value = args.opt("value")
            model.storageSet(text(args, "key"), if (value == null || value == JSONObject.NULL) null else json(value))
            null
        }
        "ask" -> {
            val settings = when (val r = model.resolveModel()) {
                is Resolved.Ready -> r.settings
                is Resolved.Problem -> throw ApiError.Server("The model is not set up. Open Model settings.")
            }
            val question = model.guarded(args.optString("prompt"), "app", "tinker.ask", settings)
            model.revealed(ask(settings, question, args.opt("system") as? String, StageSession.language))
        }
        "answer" -> {
            val reply = args.optString("text").trim()
            if (reply.isEmpty()) throw ApiError.Server("Empty answer.")
            if (session.busy) throw ApiError.Server("Busy; try again in a moment.")
            session.send(reply)
            null
        }
        "media_access" -> mediaAccess(args)
        // MIDI belongs to the window that asks (its ports close with it), so never the model's.
        "midi_access" -> midiAccess(args, midi ?: throw ApiError.Server("MIDI is not available here."))
        "midi_open" -> { (midi ?: throw ApiError.Server("MIDI is not available here.")).open(args); null }
        "midi_close" -> { (midi ?: throw ApiError.Server("MIDI is not available here.")).close(args); null }
        "midi_send" -> { (midi ?: throw ApiError.Server("MIDI is not available here.")).send(args); null }
        "create_theme" -> createTheme(args)
        // For tk.synth: where the synthesizer and the chosen SoundFont load from, and the font's credits.
        "soundfont_current" -> SoundFontStore.pageInfo()
        // For SpeechRecognition / tk.speech: whether a model is installed, and the transcription of an utterance (Speech.kt).
        "speech_status" -> SpeechStore.status()
        "speech_offer" -> speechOffer(fromModel)
        "speech_transcribe" -> SpeechStore.transcribe(args)
        // For speechSynthesis / tk.speech.say, which the WebView lacks: the window's own voice (Speaker.kt), so never the model's.
        "tts_voices" -> (speaker ?: throw ApiError.Server("Speaking is not available here.")).voices()
        "tts_speak" -> { (speaker ?: throw ApiError.Server("Speaking is not available here.")).speak(args); null }
        "tts_stop" -> { (speaker ?: throw ApiError.Server("Speaking is not available here.")).stop(); null }
        "list_connectors" -> {
            model.mcp.prepare()
            val summary = JSONObject(connectorsSummary())
            val list = summary.optJSONArray("connectors") ?: JSONArray()
            for (c in model.data.summary(model.vault.key) + model.mcp.summary()) list.put(c)
            summary.put("connectors", list)
        }
        "connector" -> {
            // tinker.connector(id, tool, args): the app library, the databases, email and plugins, and the MCP servers.
            val tool = args.optString("tool")
            val input = args.optJSONObject("args") ?: JSONObject()
            when {
                session.isDataTool(tool) -> session.runDataTool(tool, input, false)
                session.isMcpTool(tool) -> session.runMcpTool(tool, input, false)
                LIBRARY_TOOLS.none { it.name == tool } ->
                    throw ApiError.Server("There is no connector tool “$tool”, or its connector is not set up in /connectors.")
                else -> libraryTool(tool, input, fromModel)
            }
        }
        "http_request" -> {
            val input = args.toString()
            val info = webRequestInfo(input)
            if (!approve("Make a web request", info.detail, "Always allow ${info.host}", "http:${info.host}", fromModel, info.host)) {
                throw ApiError.Server("The user denied this request.")
            }
            // The model's pictures are shrunk to the size set in Settings (the desktop's image_fit); apps get the answer as it came.
            JSONObject(if (fromModel) webRequestForModel(input, model.config.webImageKb.toUInt()) else webRequest(input))
        }
        "open_url", "browse" -> {
            val address = normalizeUrl(text(args, "url"))
            val host = Uri.parse(address).host?.lowercase() ?: ""
            if (!approve("Open a web page", address, "Always allow $host", "browse", fromModel, host)) {
                throw ApiError.Server("The user denied opening the page.")
            }
            session.openBrowser(Uri.parse(address))
            JSONObject().put("url", address)
        }
        "vfile_save" -> saveFile(args, fromModel)
        "vfile_list" -> {
            val files = model.call {
                it.fileList(args.optString("query"), args.optString("mime"), args.optString("tag"), args.optInt("limit", 50).coerceIn(1, 500))
            }
            JSONObject().put("count", files.length()).put("files", model.call { it.withFolders(files) } ?: files)
        }
        "vfile_info" -> JSONObject().put("file", file(args))
        "vfile_read" -> {
            val info = file(args)
            if (info.optLong("size") > 20L * 1024 * 1024) throw ApiError.Server("The file is too large to read.")
            val data = model.call { it.fileData(number(args, "id")) }
            val content = if (args.optString("encoding") == "base64") Base64.encodeToString(data, Base64.NO_WRAP) else data.decodeToString()
            JSONObject().put("file", info).put("content", content)
        }
        "vfile_open" -> {
            val info = file(args)
            val id = number(args, "id")
            if (!approve("Open a stored file", label(info), "Allow opening this file this session", "vfile:open:$id", fromModel)) {
                throw ApiError.Server("The user denied opening the file.")
            }
            openFile(context, model.tempCopy(id), info.optString("mime").ifEmpty { null })
            JSONObject().put("opened", info.optString("name")).put("note", "A read-only copy was opened; changes made there are not saved back.")
        }
        "vfile_export" -> {
            val info = file(args)
            val id = number(args, "id")
            // Confirmed every time, as on the desktop. Android's share sheet picks the place.
            if (!approve("Export a stored file", label(info) + "\n\nwith the share sheet", "", "vfile:export:$id", fromModel)) {
                throw ApiError.Server("The user denied exporting the file.")
            }
            shareFile(context, model.tempCopy(id), info.optString("mime").ifEmpty { null })
            JSONObject().put("exported", info.optString("name")).put("note", "The share sheet is open; the user picks where it goes.")
        }
        "vfile_delete" -> {
            val info = file(args)
            val id = number(args, "id")
            if (!approve("Delete a stored file", label(info), "", "vfile:delete:$id", fromModel)) {
                throw ApiError.Server("The user denied deleting the file.")
            }
            JSONObject().put("deleted", model.call { it.deleteFile(id) })
        }
        "database_exists" -> databaseExists(args)
        "convert_datafile_to_db" -> {
            // Asks every time, as on the desktop.
            val info = file(args)
            val id = number(args, "id")
            val fileName = info.optString("name")
            if (!Tabular.isTabular(fileName)) throw ApiError.Server("Only CSV and Excel files can become a database.")
            val name = args.opt("name") as? String
            val replace = args.optBoolean("replace", false)
            var detail = label(info)
            if (!name.isNullOrBlank()) detail += "\n\n" + tr("as the database “%@”", name)
            if (replace) detail += "\n\n" + tr("replacing a database of that name")
            if (!approve("Create a database", detail, "", "vfile:database:$id", fromModel)) {
                throw ApiError.Server("The user denied creating the database.")
            }
            val data = model.call { it.fileData(id) }
            withContext(Dispatchers.IO) { Databases.convert(context, id, fileName, data, name, replace) }
        }
        "create_presentation" -> createPresentation(context, model, args)
        // The published page's shared data, as its owner; a draft while it is not published (SharedData.kt).
        "shared_list", "shared_op" -> session.shown.let { SharedData.call(model, it?.appId, it?.html ?: "", method, args) }
        in DesignSystems.TOOLS -> {
            if (!fromModel) throw ApiError.Server("Only the assistant writes design systems.")
            session.designSystemTool(method, args)
        }
        in SharedFolders.TOOLS -> {
            if (method == "folder_delete") {
                val what = "${args.optString("folder")}/${args.optString("path")}"
                if (!approve("Delete a file", what, "", "folder:delete:$what", fromModel)) {
                    throw ApiError.Server("The user denied deleting the file.")
                }
            }
            model.folders.run(method, args)
        }
        in INVITE_TOOLS -> inviteTool(method, args, fromModel)
        in UNAVAILABLE -> throw ApiError.Server(
            "“$method” is not available on Android: there is no shell or file system here beyond the shared folders (tinker.folder). Keep files with tinker.files instead.",
        )
        else -> when {
            LIBRARY_TOOLS.any { it.name == method } -> libraryTool(method, args, fromModel)
            session.isDataTool(method) -> session.runDataTool(method, args, fromModel)
            session.isMcpTool(method) -> session.runMcpTool(method, args, fromModel)
            else -> throw ApiError.Server("Unknown method: $method")
        }
    }

    /** Invite codes (Invites.kt): an administrator on a server only; making and withdrawing ask every time. */
    private suspend fun inviteTool(method: String, args: JSONObject, fromModel: Boolean): Any {
        if (!model.managesInvites) {
            throw ApiError.Server(
                if (model.onDevice) "Invite codes need a Tinker server: this library is only on this device."
                else "Only an administrator can manage invite codes.",
            )
        }
        return when (method) {
            "invites_list" -> model.call { it.invitesCall(inviteListQuery(args.opt("user") as? String)) }
            "invites_show" -> {
                val id = number(args, "id")
                model.call { it.invitesCall("/$id") }
            }
            "invites_create" -> {
                val batch = NewInviteBatch.from(args)
                if (!approve(tr("Make invite codes"), batch.detail, "", "invites:create", fromModel)) {
                    throw ApiError.Server("The user denied making the invite codes.")
                }
                model.call { it.invitesCall("", "POST", batch.body) }
            }
            "invites_revoke" -> {
                val id = number(args, "id")
                val detail = tr("Batch #%lld: its unused codes stop working. Accounts made with it keep what they got.", id)
                if (!approve(tr("Withdraw an invite batch"), detail, "", "invites:revoke:$id", fromModel)) {
                    throw ApiError.Server("The user denied withdrawing the batch.")
                }
                model.call { it.invitesCall("/$id/revoke", "POST") }
            }
            else -> {
                val code = text(args, "code").trim()
                val detail = tr("The code ending %@ stops working.", inviteCodeEnds(code))
                if (!approve(tr("Withdraw an invite code"), detail, "", "invites:revoke-code:$code", fromModel)) {
                    throw ApiError.Server("The user denied withdrawing the code.")
                }
                model.call { it.invitesCall("/revoke-code", "POST", JSONObject().put("code", code)) }
            }
        }
    }

    /** `tinker.media`: the user allows it, then Android does (the page's own request is then granted). */
    private suspend fun mediaAccess(args: JSONObject): Any? {
        val audio = args.optBoolean("audio")
        val video = args.optBoolean("video")
        val what = if (audio && video) "Use the camera and microphone" else if (video) "Use the camera" else "Use the microphone"
        if (!approve(what, "This app wants to record from your device.", "Allow this app to use it this session", "media:$audio:$video", false)) {
            throw ApiError.Server("The user denied access.")
        }
        val needed = listOfNotNull(
            Manifest.permission.CAMERA.takeIf { video },
            Manifest.permission.RECORD_AUDIO.takeIf { audio },
        )
        if (!Permissions.request(context, needed)) throw ApiError.Server("Android did not allow it (Settings → Apps → Tinker → Permissions).")
        return null
    }

    /** `speech_offer`: an app started listening and no speech model is ready, so ask to download one
     *  (`offer` in commands/speech.rs). Answers `speech_status`, whatever comes of it. A metered
     *  connection is told in the same question, and someone who has no Speech card is not asked. */
    private suspend fun speechOffer(fromModel: Boolean): JSONObject {
        val store = SpeechStore
        // The card or another recognizer may be at it already: wait for that, not a second question.
        while (store.offering || store.downloading.isNotEmpty()) delay(300)
        store.offering = true
        try {
            store.refresh()
            val offered = store.models.firstOrNull { it.id == SpeechStore.OFFERED }
            if (store.ready() || !model.config.role.usesTools || offered == null) return store.status()
            val size = Formatter.formatShortFileSize(context, offered.size.toLong())
            var detail = tr("This app wants to listen to you, and that takes a speech model. Download %@ (%@)? It runs on this device: nothing you say leaves it. You can choose another in /speech.", offered.name, size)
            if (store.metered()) {
                val left = Formatter.formatShortFileSize(context, offered.size.toLong() - offered.partial.toLong())
                detail += "\n\n" + tr("You are on a mobile or metered connection. %@ may use your data plan. Download anyway?", left)
            }
            if (!approve(tr("Download a speech model"), detail, "", "speech-model:${offered.id}", fromModel)) return store.status()
            coroutineScope {
                // No card is open, so a message says how it goes for as long as it does.
                val progress = launch {
                    while (true) {
                        val percent = ((store.downloading[offered.id] ?: 0f) * 100).toLong()
                        model.show(tr("Downloading %@: %lld%%", offered.name, percent))
                        delay(1000)
                    }
                }
                try {
                    store.download(offered)
                    progress.cancel()
                    model.show(tr("%@ downloaded.", offered.name))
                } catch (e: ApiError) {
                    progress.cancel()
                    // What was downloaded stays: the card offers to resume, and so does the next offer.
                    if (e.message != tr("Download cancelled.")) model.show(e.message ?: "")
                }
            }
            return store.status()
        } finally {
            store.offering = false
        }
    }

    /** `navigator.requestMIDIAccess`: the user allows it (a stronger question for system exclusive,
     *  which can reach a device's settings and memory), then the window gets the device lists. */
    private suspend fun midiAccess(args: JSONObject, midi: MidiClient): Any? {
        val sysex = args.optBoolean("sysex")
        // A grant that included system exclusive covers the plain question too.
        val asked = sysex || "midi:true" !in grants
        if (asked && !approve(
                if (sysex) "Use MIDI devices, including system exclusive" else "Use MIDI devices",
                if (sysex) "This app wants to play and listen to your MIDI devices, and to send them system exclusive messages, which can change their settings or memory."
                else "This app wants to play and listen to your MIDI devices.",
                "Allow this app to use them this session", "midi:$sysex", false)
        ) {
            throw ApiError.Server("The user denied access.")
        }
        return midi.access(sysex)
    }

    /** `create_theme`: the engine checks the spec; the theme is kept and applied.
     *  (A logo for the corner of the stage comes with a later phase.) */
    private suspend fun createTheme(args: JSONObject): String {
        val spec = checkTheme(args.toString())
        model.themes.addCustom(spec, model.client) ?: throw ApiError.Server("The theme could not be kept.")
        val name = model.themes.current?.name ?: "The theme"
        model.show("Switched to the theme “$name”.")
        return "The theme “$name” is saved and applied: the user can pick it again, or another, in Settings → Theme. Apps made from now on get its colours."
    }

    private suspend fun saveFile(args: JSONObject, fromModel: Boolean): JSONObject {
        val name = text(args, "name")
        if (args.has("from_path")) throw ApiError.Server("There are no files on the device to import; pass `content`.")
        val content = args.optString("content")
        val data = if (args.optString("encoding") == "base64") {
            runCatching { Base64.decode(content.trim(), Base64.DEFAULT) }.getOrNull()
                ?: throw ApiError.Server("Content is not valid base64.")
        } else content.toByteArray()
        val tags = args.optJSONArray("tags")?.let { a -> List(a.length()) { a.optString(it) } } ?: emptyList()
        return model.saveFile(
            name, data, args.optString("mime").ifEmpty { null }, args.optString("description"), tags,
            args.optString("source").ifEmpty { if (fromModel) "generated by the assistant" else "saved by an app" },
            folder = args.optString("folder"),
        )
    }

    /** `database_exists`, as the desktop answers it (`tinker_core::databases`): the engine says what to look
     *  for and judges what was found; the shared folders are Android document trees, searched here (`Folders.kt`). */
    private suspend fun databaseExists(args: JSONObject): JSONObject {
        val name = (args.opt("name") as? String).orEmpty().trim()
        if (name.isEmpty()) throw ApiError.Server("Give the database's name.")
        val search = uniffi.tinker_ffi.databaseSearch(name)
        val hits = mutableListOf<uniffi.tinker_ffi.FolderHit>()
        var truncated = false
        for (folder in model.folders.names) {
            val input = JSONObject().put("folder", folder).put("query", search.query)
                .put("extensions", JSONArray(search.extensions)).put("limit", 2000)
            val found = runCatching { model.folders.run("folder_search", input) }.getOrNull() ?: continue
            truncated = truncated || found.optBoolean("truncated")
            val results = found.optJSONArray("results") ?: continue
            for (i in 0 until results.length()) {
                results.optJSONObject(i)?.optString("path")?.let { hits += uniffi.tinker_ffi.FolderHit(folder, it) }
            }
        }
        val configured = model.data.sqlitePaths(model.vault.key)
        return try {
            JSONObject(uniffi.tinker_ffi.databaseExistsAnswer(name, configured, hits, truncated))
        } catch (e: uniffi.tinker_ffi.CoreException) {
            throw ApiError.Server(e.describe())
        }
    }

    private suspend fun file(args: JSONObject): JSONObject {
        val id = number(args, "id")
        val info = model.call { it.fileInfo(id) } ?: throw ApiError.Server("There is no stored file #$id.")
        return model.call { it.withFolders(info) } as? JSONObject ?: info
    }

    // MARK: the app library (LibraryTools.swift)

    /** `apps_list`, `apps_get`, … Saving always asks; an app reading the library asks once per session. */
    private suspend fun libraryTool(name: String, args: JSONObject, fromModel: Boolean): Any? {
        val tool = LIBRARY_TOOLS.first { it.name == name }
        if ((tool.writes || !fromModel) && !approve(tool.title, libraryToolDescribe(name, args.toString()), "Allow this session",
                if (tool.writes) "apps:$name" else "apps:read", fromModel)) {
            throw ApiError.Server("The user denied this.")
        }
        suspend fun rpc(method: String, vararg a: Any?) = model.call { it.rpcJson(method, *a) }
        suspend fun versionRow(id: Int, version: Int) = rpc("version_row", id, version)
            ?: throw ApiError.Server("App #$id has no version $version.")
        suspend fun newest(id: Int) = (rpc("app_source", id, null) as? JSONArray)?.opt(3)
        return when (name) {
            "apps_list" -> {
                val apps = rpc("app_infos", trimmed(args, "query") ?: "", args.optInt("limit", 100).coerceIn(1, 1000)) as? JSONArray ?: JSONArray()
                JSONObject().put("count", apps.length()).put("apps", apps)
            }
            "apps_get" -> {
                val id = number(args, "id")
                val version = if (args.has("version") && !args.isNull("version")) args.optInt("version") else null
                val source = rpc("app_source", id, version) as? JSONArray
                if (source == null || source.length() != 4) {
                    throw ApiError.Server(version?.let { "App #$id has no version $it." } ?: missing(id))
                }
                JSONObject().put("id", id).put("version", source.opt(3)).put("title", source.opt(0))
                    .put("prompt", source.opt(1)).put("html", source.opt(2))
            }
            "apps_versions" -> number(args, "id").let { id -> rpc("versions", id) ?: throw ApiError.Server(missing(id)) }
            "apps_diff" -> {
                val id = number(args, "id")
                rpc("version_diff", id, versionRow(id, number(args, "version"))) ?: throw ApiError.Server(missing(id))
            }
            "apps_open" -> {
                val id = number(args, "id")
                val window = args.optInt("window", 0)
                if (window < 0) throw ApiError.Server("`window` must be 0 or more.")
                val app = model.load(model.apps.firstOrNull { it.id == id } ?: throw ApiError.Server(missing(id)))
                if (window >= 1) {
                    // Beside the app: as the model's split_ui would open it.
                    val out = session.splitUi(JSONObject().put("title", app.title).put("html", app.html).put("window", window).toString())
                    if (out.isError) throw ApiError.Server(out.content)
                    return if (fromModel) "“${app.title}” is now in window $window. ${out.content}"
                    else JSONObject().put("id", id).put("title", app.title).put("window", window)
                }
                if (fromModel) {
                    // Like a render, but the app already is in the library: nothing is saved.
                    session.showFromLibrary(app)
                    "“${app.title}” is now in window 0."
                } else {
                    model.workbench.open(id)
                    JSONObject().put("id", id).put("title", app.title)
                }
            }
            "apps_save" -> {
                val id = number(args, "id")
                val html = html(args)
                val request = (trimmed(args, "request") ?: "Edited in an app").take(300)
                val changed = rpc("edit_app", id, request, html, trimmed(args, "title")?.take(200)) ?: throw ApiError.Server(missing(id))
                val version = newest(id)
                model.refreshNow()
                model.reloadStages()
                JSONObject().put("id", id).put("version", version ?: JSONObject.NULL).put("changed", changed)
            }
            "apps_create" -> {
                val title = trimmed(args, "title")?.take(200) ?: throw ApiError.Server("Missing string argument `title`.")
                val html = html(args)
                model.call { it.findByHtml(html) }?.let { return JSONObject().put("id", it).put("created", false) }
                if (!model.role.createsApps) throw ApiError.Server("Your account cannot create new apps.")
                val id = model.call { it.insertApp(trimmed(args, "request") ?: title, title, html, "editor", "", "") }
                model.refreshNow()
                JSONObject().put("id", id).put("created", true)
            }
            "apps_restore" -> {
                val id = number(args, "id")
                val version = number(args, "version")
                rpc("restore_version", id, versionRow(id, version)) ?: throw ApiError.Server(missing(id))
                val now = newest(id)
                model.refreshNow()
                model.reloadStages()
                JSONObject().put("id", id).put("restored", version).put("version", now ?: JSONObject.NULL)
            }
            else -> throw ApiError.Server("Unknown app library tool “$name”.")
        }
    }

    private fun html(args: JSONObject): String {
        val html = args.opt("html") as? String ?: throw ApiError.Server("Missing string argument `html`.")
        if (html.isBlank()) throw ApiError.Server("`html` is empty.")
        if (html.toByteArray().size > 8_000_000) throw ApiError.Server("`html` is too big (limit 8 MB).")
        return html
    }

    companion object {
        /** Every app-library tool the engine defines (`tinker_core::library_tools`). */
        val LIBRARY_TOOLS = libraryToolInfos()
        /** Not on Android (no shell, no file system beyond the shared folders). */
        private val UNAVAILABLE = setOf("read_file", "write_file", "list_dir", "run_command")

        private fun text(args: JSONObject, key: String): String =
            (args.opt(key) as? String)?.ifEmpty { null } ?: throw ApiError.Server("Missing `$key`.")

        private fun number(args: JSONObject, key: String): Int = when (val v = args.opt(key)) {
            is Number -> v.toInt()
            is String -> v.toIntOrNull()
            else -> null
        } ?: throw ApiError.Server("Missing `$key`.")

        private fun trimmed(args: JSONObject, key: String): String? = (args.opt(key) as? String)?.trim()?.ifEmpty { null }

        private fun missing(id: Int) = "There is no app #$id in the library."

        private fun label(info: JSONObject) = "${info.optString("name", "file")} (${info.optString("mime", "?")}, ${info.optLong("size")} bytes)"

        /** Any org.json value as JSON text. */
        fun json(value: Any): String = when (value) {
            is JSONObject, is JSONArray -> value.toString()
            is String -> JSONObject.quote(value)
            else -> value.toString()
        }
    }
}

/**
 * The pictures each app showed while it ran here, as the desktop notes them (`note_shown` in
 * src-tauri/src/agent/widget.rs): kept in the library's meta (`shownRecordKey`), tied to the
 * version of the app's HTML as the library keeps it, the same HTML the Publish card reads.
 */
object ShownPictures {
    /** The calls that may show a picture (`tinker_core::shown::from_call`). */
    val METHODS = setOf("vfile_read", "folder_read", "http_request")

    /** One call to note: the method, and its arguments and answer as JSON, without their contents. */
    class Call(val method: String, val args: String, val result: String)

    /** The app's HTML and its record, kept for a while: a gallery reads many pictures at once, and
     *  the library may be on a server, so the app is not read again for each of them. */
    private class Known(val stage: Int, val at: Long, val html: String, var record: String?)

    private val known = mutableMapOf<Int, Known>()
    private val lock = Mutex()
    /** How long the app's HTML is trusted before it is read again. */
    private const val FOR_MS = 5_000L

    /** Only what `shownNote` looks at: a picture's bytes stay out of it. */
    fun call(method: String, args: JSONObject, result: Any?): Call? {
        val r = result as? JSONObject ?: return null
        fun pick(o: JSONObject, vararg keys: String) = JSONObject().also { out -> keys.forEach { k -> o.opt(k)?.let { out.put(k, it) } } }
        return when (method) {
            "vfile_read" -> Call(method, pick(args, "id").toString(), pick(r, "file").toString())
            "folder_read" -> Call(method, pick(args, "folder", "path").toString(), pick(r, "folder", "path", "mime").toString())
            "http_request" -> Call(method, pick(args, "url", "method", "encoding").toString(), pick(r, "status", "headers").toString())
            else -> null
        }
    }

    /** Note `call` of app `id` (`stage`: the version on the stage); saved when it changed the record. */
    suspend fun note(model: AppModel, id: Int, stage: Int, call: Call) = lock.withLock {
        // The library as it is (a lapsed session is for the app's own calls to report, not this).
        val c = model.client ?: return@withLock
        val now = System.currentTimeMillis()
        var k = known[id]?.takeIf { it.stage == stage && now - it.at < FOR_MS }
        if (k == null) {
            val html = c.app(id)?.html ?: return@withLock
            k = Known(stage, now, html, c.metaGet(shownRecordKey(id.toLong())))
            known[id] = k
        }
        val changed = shownNote(k.record, k.html, call.method, call.args, call.result) ?: return@withLock
        c.setMeta(shownRecordKey(id.toLong()), changed)
        k.record = changed
    }
}

/** A page in another app: the device's browser, or mail and phone links in theirs. */
fun openPage(context: Context, url: Uri) {
    runCatching { context.startActivity(Intent(Intent.ACTION_VIEW, url).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)) }
}
