package com.gepsoft.tinker

import android.graphics.BitmapFactory
import android.net.Uri
import android.provider.OpenableColumns
import android.util.Base64
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import uniffi.tinker_ffi.CoreException
import uniffi.tinker_ffi.appFileName
import uniffi.tinker_ffi.decodeAppFile
import uniffi.tinker_ffi.encodeAppFile
import java.io.File

// What can be done to the library (LibraryActions.swift): names, categories,
// sharing, deleting with Undo, versions, app files, and copies of public apps.

/** A short message at the bottom of the screen, perhaps with an action (Undo). */
class Toast(val message: String, val actionLabel: String? = null, val action: (suspend () -> Unit)? = null)

/** The categories the server knows, in its order, with their names. */
object Category {
    val ids = listOf("games", "stories", "tools", "work", "office", "music", "education", "development", "science", "exploration", "art", "other")

    /** For a filter menu or the make-public card: by name, with "other" last. */
    val byName = ids.filter { it != "other" }.sortedBy { name(it) } + "other"

    fun name(id: String): String = id.replaceFirstChar { it.uppercase() }
}

/** An image data URL as a picture; null when it is not one. */
fun pictureFromDataUrl(s: String): ImageBitmap? {
    if (!s.startsWith("data:image/")) return null
    val comma = s.indexOf(',').takeIf { it > 0 } ?: return null
    val bytes = runCatching { Base64.decode(s.substring(comma + 1), Base64.DEFAULT) }.getOrNull() ?: return null
    return BitmapFactory.decodeByteArray(bytes, 0, bytes.size)?.asImageBitmap()
}

fun Map<Int, String>.decoded(): Map<Int, ImageBitmap> = mapNotNull { (id, url) -> pictureFromDataUrl(url)?.let { id to it } }.toMap()

/** Save a picture (an image data URL) as the app's own. */
suspend fun AppModel.saveThumb(id: Int, dataUrl: String) {
    val image = pictureFromDataUrl(dataUrl) ?: return
    try {
        call { it.setAppThumb(id, dataUrl) }
        thumbs = thumbs + (id to image)
    } catch (e: ApiError) {
        show(tr("Could not save the picture: %@", e.message))
    }
}

/** Use what the app shows now as its picture. */
suspend fun AppModel.useAsPicture(id: Int) {
    val web = webViews[id]?.get()
    val url = web?.let { Pictures.capture(it, android.graphics.Color.WHITE) }
        ?: return show(tr("There is no saved app on screen to take a picture of."))
    saveThumb(id, url)
    show(tr("Saved as the app's picture."))
}

private val NO_NEW_APPS get() = tr("Your account cannot create new apps. Open one from Discover to use or change it.")

// MARK: names, categories, sharing

suspend fun AppModel.rename(app: AppSummary, to: String) {
    val title = to.trim()
    if (title.isEmpty() || title == app.title) return
    perform(tr("Could not rename")) {
        call { it.rename(app.id, title, app.prompt) }
        refreshNow()
    }
}

suspend fun AppModel.setCategory(app: AppSummary, category: String) = perform(tr("Could not change the category")) {
    call { it.setAppCategory(app.id, category) }
    refreshNow()
}

/** An app picked from My apps or the gallery: into the selected window when an extra window of
 *  the stage is selected (the other windows stay, as on the desktop), otherwise on a stage of its own. */
fun AppModel.openPicked(app: AppSummary) {
    val w = workbench.selectedWindow(this)
    if (w != null) {
        workbench.overlay = null
        w.first.showInWindow(app, w.second)
    } else {
        workbench.open(app.id)
    }
}

/** The copy must not keep the original's name. */
fun sameName(a: String, b: String) = a.trim().lowercase() == b.trim().lowercase()

/** Duplicate… and /app-duplicate: copy an app into the library under a new name, and show the copy.
 *  Its layout, citations and picture come along; its older versions do not. */
suspend fun AppModel.duplicate(app: AppSummary, to: String) = perform(tr("Could not duplicate it")) {
    val title = to.trim()
    if (title.isEmpty()) throw ApiError.Server(tr("The name cannot be empty."))
    if (sameName(title, app.title)) throw ApiError.Server(tr("Give the copy a different name."))
    val copy = call { c ->
        val hit = c.app(app.id) ?: throw ApiError.Server(tr("That app is no longer in the library."))
        val copy = c.insertApp(app.prompt.ifEmpty { title }, title, hit.html, "", "", "")
        // The extras are a nicety: the copy stands without them.
        hit.windows?.let { w -> runCatching { c.setWindows(copy, org.json.JSONTokener(w).nextValue()) } }
        runCatching { (c.rpcJson("app_citations", app.id) as? String)?.let { c.rpcJson("set_app_citations", copy, it) } }
        runCatching { (c.rpcJson("app_thumb", app.id) as? String)?.let { c.setAppThumb(copy, it) } }
        copy
    }
    refreshNow()
    workbench.open(copy)
    show(tr("Duplicated as “%@”.", title))
}

/** Share an app with everyone on the server, or stop. Making it public also says whether they see
 *  the requests that made it (`prompts`) and what the gallery says about it (`description`; null
 *  keeps it as it is). */
suspend fun AppModel.setPublic(app: AppSummary, isPublic: Boolean, prompts: Boolean = false, description: String? = null) =
    perform(if (isPublic) tr("Could not share it") else tr("Could not make it private")) {
        // A server from before the choice keeps prompts private only when asked to share them.
        if (isPublic) runCatching { call { it.setAppPromptsPublic(app.id, prompts) } }.onFailure { if (prompts) throw it }
        if (isPublic && description != null) call { it.setAppDescription(app.id, description) }
        call { it.setAppPublic(app.id, isPublic) }
        refreshNow()
        show(if (isPublic) tr("%@ is public. Everyone on this server can open a copy.", app.title) else tr("%@ is private again.", app.title))
    }

// MARK: deleting, restoring, versions (they change what is open)

/** Delete the app as it stands, with Undo: its newest version, or the whole app when it has no older one. */
suspend fun AppModel.delete(app: AppSummary) = perform(tr("Could not delete it")) {
    val out = call { it.deleteCurrent(app.id) } ?: throw ApiError.Server(tr("That app is no longer in the library."))
    refreshNow()
    if (out.promoted != null) {
        reloadStages()
        show(tr("Deleted. Version %lld is now the current app.", out.promoted), tr("Undo")) { undoDelete(out) }
    } else {
        workbench.closeApp(app.id)
        show(tr("Deleted %@.", out.title), tr("Undo")) { undoDelete(out) }
    }
}

private suspend fun AppModel.undoDelete(out: DeleteOutcome) = perform(tr("Could not undo")) {
    call { it.restoreDeleted(out.appId, out.versionId) }
    refreshNow()
    reloadStages()
    show(tr("Restored %@.", out.title))
}

/** Bring back something from Recently Deleted. */
suspend fun AppModel.restore(item: DeletedItem) = perform(tr("Could not restore it")) {
    call { it.restoreDeleted(item.appId, item.versionId) }
    refreshNow()
    reloadStages()
    show(tr("Restored %@.", item.title.ifEmpty { tr("Untitled") }))
}

/** Make an older version current again. */
suspend fun AppModel.restore(version: VersionSummary, appId: Int) = perform(tr("Could not restore that version")) {
    val number = call { it.restoreVersion(appId, version.id) } ?: throw ApiError.Server(tr("That version no longer exists."))
    refreshNow()
    reloadStages()
    show(tr("Version %lld is now the current app (as version %lld).", version.version, number))
}

/** View source's Save: the edited code as a new version, made current; open stages show it.
 *  True when it was saved (the code differed from the app's). */
suspend fun AppModel.saveSource(html: String, appId: Int): Boolean {
    var saved = false
    perform(tr("Could not save the code")) {
        val number = call { it.saveSource(appId, html) } ?: return@perform
        saved = true
        refreshNow()
        reloadStages()
        show(tr("Saved as version %lld, now the current app.", number))
    }
    return saved
}

/** `/app-undo` (-1) and `/app-redo` (1): the version before or after the current one, made current. */
suspend fun AppModel.step(app: AppSummary, delta: Int) = perform(tr("Could not change the version")) {
    val number = call { it.stepVersion(app.id, delta) }
        ?: return@perform show(if (delta < 0) tr("There is no earlier version.") else tr("There is no later version."))
    refreshNow()
    reloadStages()
    show(tr("Version %lld is now the current app.", number))
}

/** `/rename` with no name: the model suggests one. */
suspend fun AppModel.suggestName(app: AppSummary): String? {
    val settings = when (val r = resolveModel()) {
        is Resolved.Ready -> r.settings
        is Resolved.Problem -> {
            show(tr("Set up a model first."))
            return null
        }
    }
    return try {
        val hit = call { it.app(app.id) } ?: return null
        // The app's request and code may hold personal data: scrubbed and logged when a
        // database's privacy is on and the model is elsewhere.
        val title = scrubbedFor(settings, app.title)
        val prompt = scrubbedFor(settings, app.prompt)
        val html = scrubbedFor(settings, hit.html.take(6_000))
        if (guards(settings)) privacy.record(0UL, "name", "", "${settings.provider}/${settings.model}", "$title\n$prompt\n$html")
        revealed(uniffi.tinker_ffi.suggestAppName(settings, title, prompt, html))
    } catch (e: ApiError) {
        show(tr("Could not suggest a name: %@", e.message))
        null
    } catch (e: CoreException) {
        show(tr("Could not suggest a name: %@", e.describe()))
        null
    }
}

// MARK: files

/** The app as an `.html` file (the desktop's `/save-app` format) in the cache, to share. */
suspend fun AppModel.exportFile(app: AppSummary): File {
    val found = load(app)
    val text = encodeAppFile(found.title, app.prompt, found.html)
    return withContext(Dispatchers.IO) {
        val dir = File(getApplication<android.app.Application>().cacheDir, "export").apply { deleteRecursively(); mkdirs() }
        File(dir, appFileName(found.title)).apply { writeText(text) }
    }
}

/** Add an `.html` app file (from `/save-app`, or any self-contained page) to the
 *  library, as the desktop's `/open-app` does. Returns its id, ready to open. */
suspend fun AppModel.importFile(uri: Uri): Int {
    val resolver = getApplication<android.app.Application>().contentResolver
    val (name, size) = withContext(Dispatchers.IO) {
        resolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME, OpenableColumns.SIZE), null, null, null)?.use { c ->
            if (c.moveToFirst()) (c.getString(0) ?: "") to c.getLong(1) else null
        } ?: ("" to 0L)
    }
    if (size > 20L * 1024 * 1024) throw ApiError.Server(tr("That file is too large."))
    val text = withContext(Dispatchers.IO) {
        resolver.openInputStream(uri)?.use { it.readBytes().decodeToString() }
    } ?: throw ApiError.Server(tr("Could not read that file."))
    val file = try {
        decodeAppFile(text, name.substringBeforeLast('.'))
    } catch (e: CoreException) {
        throw ApiError.Server(e.describe())
    }
    val id = call { c ->
        c.findByHtml(file.html) ?: run {
            if (!role.createsApps) throw ApiError.Server(NO_NEW_APPS)
            c.insertApp(file.prompt, file.title, file.html, "file", "", "")
        }
    }
    refreshNow()
    return id
}

/** A saved layout's text, when `uri` is a layout file (`.tinker-layout`, or `.tenkts-layout` from before the app was called Tinker); null for anything else. */
suspend fun AppModel.readLayoutFile(uri: Uri): String? {
    val resolver = getApplication<android.app.Application>().contentResolver
    return withContext(Dispatchers.IO) {
        val name = resolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)?.use { c ->
            if (c.moveToFirst()) c.getString(0) else null
        } ?: ""
        val layout = listOf(uniffi.tinker_ffi.layoutFileExtension(), "tenkts-layout").any { name.endsWith(".$it", ignoreCase = true) }
        if (!layout) return@withContext null
        resolver.openInputStream(uri)?.use { it.readBytes().decodeToString() }
    }
}

// MARK: the gallery

/** Copy someone's public app into the library (the copy is yours and starts
 *  private), or find your own original. Returns its id, ready to open. */
suspend fun AppModel.copyPublic(p: PublicApp): Int {
    if (p.mine && apps.any { it.id == p.appId }) return p.appId
    val id = call { c ->
        val found = c.publicApp(p.owner, p.appId) ?: throw ApiError.Server(tr("That app is no longer public."))
        c.findByHtml(found.html) ?: run {
            val first = p.prompt.split(" → ").first().trim()
            val mine = c.insertApp(first.ifEmpty { found.title }, found.title, found.html, "shared", "", "")
            found.windows?.let { runCatching { c.setWindows(mine, it) } }
            // Keep the owner's picture, and remember whose app this copy is.
            runCatching { c.publicThumb(p.owner, p.appId) }.getOrNull()
                ?.takeIf { it.startsWith("data:image/") }
                ?.let { runCatching { c.setAppThumb(mine, it) } }
            runCatching { c.setMeta("origin.$mine", "${p.owner}/${p.appId}") }
            // The owner's public prompts go with the copy, credited to them (shown in the desktop's prompts card).
            val shared = p.prompt.split(" → ").map { it.trim() }.filter { it.isNotEmpty() }
            if (shared.isNotEmpty()) {
                val credit = org.json.JSONObject().put("by", p.ownerName).put("prompts", org.json.JSONArray(shared))
                runCatching { c.setMeta("shared_prompts.$mine", credit.toString()) }
            }
            mine
        }
    }
    refreshNow()
    return id
}

/** Open a public app: a copy of it, or your own original. */
suspend fun AppModel.openPublic(p: PublicApp) = perform(tr("Could not open it")) {
    val id = copyPublic(p)
    workbench.publicApp = null
    workbench.open(id)
}
