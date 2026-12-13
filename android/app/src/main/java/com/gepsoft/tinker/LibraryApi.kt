package com.gepsoft.tinker

import org.json.JSONArray
import org.json.JSONObject
import uniffi.tinker_ffi.Clarifier

// Managing the library on `tenkts-server`, as the desktop does (store/src/store.rs,
// store/src/api.rs, LibraryAPI.swift): pictures, categories, names, versions,
// deleting and restoring, and the gallery of public apps with its ratings.

/** One saved state of an app, without its HTML (`VersionSummary`). */
data class VersionSummary(
    val id: Int,
    val version: Int,
    /** `created`, `refined`, `edited`, `restored`, ... */
    val kind: String,
    val request: String,
    val title: String,
    val linesAdded: Int,
    val linesRemoved: Int,
    val model: String,
    val createdAt: Long,
    /** The newest version: the app as it stands. */
    val current: Boolean,
    /** For a `restored` version: the number of the version it copies. */
    val restoredFrom: Int? = null,
) {
    companion object {
        fun from(o: JSONObject) = VersionSummary(
            o.getInt("id"), o.getInt("version"), o.optString("kind"), o.optString("request"), o.optString("title"),
            o.optInt("lines_added"), o.optInt("lines_removed"), o.optString("model"), o.optLong("created_at"),
            o.optBoolean("current"),
            if (o.isNull("restored_from")) null else o.optInt("restored_from"),
        )
    }
}

/** A version compared with the one before it. */
data class VersionDiff(val version: Int, val against: Int?, val lines: List<Line>) {
    /** `tag`: " " unchanged, "-" removed, "+" added, "~" a gap of unchanged lines. */
    data class Line(val tag: String, val text: String, val old: Int?, val new: Int?)

    companion object {
        fun from(o: JSONObject) = VersionDiff(
            o.getInt("version"), o.optIntOrNull("against"),
            o.getJSONArray("lines").objects().map {
                Line(it.optString("tag"), it.optString("text"), it.optIntOrNull("old"), it.optIntOrNull("new"))
            },
        )
    }
}

/** What deleting the current state of an app did. */
data class DeleteOutcome(
    val appId: Int,
    val versionId: Int?,
    val title: String,
    /** The version that became current, or null when the whole app went. */
    val promoted: Int?,
)

/** A deleted app (`versionId` null) or a deleted version of a live app. */
data class DeletedItem(
    val appId: Int,
    val versionId: Int?,
    val version: Int?,
    val title: String,
    val deletedAt: Long,
    /** For a deleted app: how many versions go with it. */
    val versions: Int,
) {
    val key get() = "$appId-${versionId ?: 0}"
}

/** An app someone on the server shares (`PublicApp`). */
data class PublicApp(
    val owner: String,
    val ownerName: String,
    /** It is yours: opening it opens the original. */
    val mine: Boolean,
    val appId: Int,
    val title: String,
    val prompt: String,
    val updated: Long,
    val rating: Double,
    val ratings: Int,
    /** Changes when the picture does. */
    val thumbRev: String?,
    /** The picture itself, from an older server. */
    val thumb: String?,
    val category: String?,
    /** The built-in or public design system selected on its last turn. */
    val designSystem: String? = null,
    /** What its owner wrote about it as they made it public. */
    val description: String? = null,
) {
    val key get() = "$owner/$appId"

    /** What the gallery says about it: the owner's description, else its first request
     *  (empty when the owner keeps the requests to themselves). */
    val blurb get() = description ?: prompt.split(" → ").first()

    companion object {
        fun from(o: JSONObject) = PublicApp(
            o.getString("owner"), o.optString("owner_name"), o.optBoolean("mine"), o.getInt("id"), o.getString("title"),
            o.optString("prompt"), o.optLong("updated"), o.optDouble("rating", 0.0), o.optInt("ratings"),
            o.optStringOrNull("thumb_rev"), o.optStringOrNull("thumb"), o.optStringOrNull("category"),
            o.optStringOrNull("design_system"), o.optStringOrNull("description")?.ifEmpty { null },
        )
    }
}

/** Which public apps to show (`PublicQuery` on the server). Empty fields ask for all. */
data class PublicQuery(
    val q: String = "",
    val category: String = "",
    /** "" is all of them, "none" the apps without one, otherwise "ds:" and its name. */
    val design: String = "",
    val sort: String = "recent",
    val hideMine: Boolean = false,
) {
    /** The page of a whole list: what is done here with a server from before pages. */
    fun pageOf(list: List<PublicApp>): PublicPage {
        val words = q.trim().split(Regex("\\s+")).filter { it.isNotEmpty() }
        val order = LibrarySort.gallery.firstOrNull { it.first == sort }?.second ?: LibrarySort.gallery.first().second
        val shown = list.filter { a ->
            !(hideMine && a.mine) && (category.isEmpty() || (a.category ?: "other") == category) &&
                (design.isEmpty() || design == (a.designSystem?.let { "ds:$it" } ?: "none")) &&
                words.all { "${a.title} ${a.prompt} ${a.ownerName} ${a.description.orEmpty()}".contains(it, true) }
        }.sortedWith(order)
        val designs = list.mapNotNull { it.designSystem }.distinct().sortedWith(String.CASE_INSENSITIVE_ORDER)
        return PublicPage(shown, null, shown.size, designs)
    }
}

/** One page of the public apps. `next`: where the next page starts; null on the last one. */
data class PublicPage(val apps: List<PublicApp>, val next: String?, val total: Int, val designs: List<String>)

/** One person's rating of a public app. */
data class AppRating(val userName: String, val stars: Int, val comment: String, val mine: Boolean, val updated: Long = 0)

/** A public app's content: its HTML and its windows as the server sends them (passed on to a copy). */
data class SharedApp(val title: String, val html: String, val windows: Any?)

fun JSONObject.optIntOrNull(key: String): Int? = if (isNull(key)) null else optInt(key)

fun JSONArray.objects(): List<JSONObject> = List(length()) { getJSONObject(it) }

private fun args(vararg values: Any?) = JSONArray().apply { values.forEach { put(it ?: JSONObject.NULL) } }

// MARK: pictures, names, categories

/** Every app's picture, as image data URLs. */
suspend fun ApiClient.appThumbs(): Map<Int, String> = thumbPairs("app_thumbs")

/** The fingerprint of every app's picture, to fetch only the ones not kept here. */
suspend fun ApiClient.appThumbRevs(): Map<Int, String> = thumbPairs("app_thumb_revs")

/** The fingerprint of every app, to fetch only the ones that changed. An older server has none: an error. */
suspend fun ApiClient.appRevs(): Map<Int, String> = thumbPairs("app_revs")

/** These apps, whole, as `listApps` gives them; at most 500 at a time. */
suspend fun ApiClient.appsByIds(ids: List<Int>): List<AppSummary> {
    val a = rpc("apps_by_ids", JSONArray().put(JSONArray(ids))) as? JSONArray ?: return emptyList()
    return List(a.length()) { AppSummary.from(a.getJSONObject(it)) }
}

/** One app's picture. */
suspend fun ApiClient.appThumb(id: Int): String? = rpc("app_thumb", args(id)) as? String

private suspend fun ApiClient.thumbPairs(method: String): Map<Int, String> {
    val pairs = rpc(method, null) as? JSONArray ?: return emptyMap()
    return buildMap {
        for (i in 0 until pairs.length()) {
            val pair = pairs.optJSONArray(i) ?: continue
            if (pair.length() == 2 && !pair.isNull(1)) put(pair.getInt(0), pair.getString(1))
        }
    }
}

/** Save (or with null, remove) an app's picture. */
suspend fun ApiClient.setAppThumb(id: Int, dataUrl: String?) {
    rpc("set_app_thumb", args(id, dataUrl))
}

/** Records the design system selected on the app's last turn (null: none to show). */
suspend fun ApiClient.setAppDesignSystem(id: Int, name: String?) {
    rpc("set_app_design_system", args(id, name))
}

suspend fun ApiClient.setAppCategory(id: Int, category: String) {
    rpc("set_app_category", args(id, category))
}

/** Rename an app (its request chain stays as it is). */
suspend fun ApiClient.rename(id: Int, title: String, prompt: String) {
    rpc("set_prompt", args(id, prompt, title))
}

/** Share an app with the other people on the server, or stop. */
suspend fun ApiClient.setAppPublic(id: Int, isPublic: Boolean): Boolean = rpc("set_app_public", args(id, isPublic)) as? Boolean ?: false
/** Whether the people a public app is shared with also see the requests that made it. */
/** What the gallery says about an app (empty: nothing, it shows the first request). */
suspend fun ApiClient.setAppDescription(id: Int, description: String) {
    rpc("set_app_description", args(id, description))
}

/** The description an app was given as it was made public; null when none. */
suspend fun ApiClient.appDescription(id: Int): String? = rpc("app_description", args(id)) as? String

suspend fun ApiClient.setAppPromptsPublic(id: Int, isPublic: Boolean): Boolean = rpc("set_app_prompts_public", args(id, isPublic)) as? Boolean ?: false

/** The library app with exactly this HTML, if any. */
suspend fun ApiClient.findByHtml(html: String): Int? = rpc("find_by_html", args(html)) as? Int

suspend fun ApiClient.setMeta(key: String, value: String) {
    rpc("meta_set", args(key, value))
}

/** Passes a public app's windows on to its copy. */
suspend fun ApiClient.setWindows(id: Int, windows: Any) {
    rpc("set_windows", args(id, windows))
}

// MARK: versions

/** Every saved version of an app, newest first. */
suspend fun ApiClient.versions(id: Int): List<VersionSummary> =
    (rpc("versions", args(id)) as? JSONObject)?.getJSONArray("versions")?.objects()?.map(VersionSummary::from) ?: emptyList()

suspend fun ApiClient.versionDiff(id: Int, version: Int): VersionDiff? =
    (rpc("version_diff", args(id, version)) as? JSONObject)?.let(VersionDiff::from)

/** The HTML of version `number` (its number, not its row), for the history's Try. */
suspend fun ApiClient.versionHtml(id: Int, number: Int): String? =
    (rpc("app_source", args(id, number)) as? JSONArray)?.optString(2)

/** Make an older version current again (as a new version). Returns its number. */
suspend fun ApiClient.restoreVersion(id: Int, version: Int): Int? = rpc("restore_version", args(id, version)) as? Int

/** Make the version before (-1) or after (1) the current one current. Returns its number, or null when there is none. */
/** View source's Save: `html` as a new version of the app, made current (the desktop's `save_current_app_source`).
 *  The new version's number; null when the code is the same as the app now. */
suspend fun ApiClient.saveSource(id: Int, html: String): Int? {
    val changed = rpc("edit_app", args(id, "Edited the code", html, null)) as? Boolean
        ?: throw ApiError.Server(tr("That app is no longer in the library."))
    if (!changed) return null
    return (rpc("app_source", args(id, null)) as? JSONArray)?.optInt(3)
}

suspend fun ApiClient.stepVersion(id: Int, delta: Int): Int? = rpc("step_version", args(id, delta)) as? Int

// MARK: deleting and restoring

/** Delete the app as it stands: its current version, or the whole app when it has
 *  no older one (then the previous version becomes current). */
suspend fun ApiClient.deleteCurrent(id: Int): DeleteOutcome? = (rpc("delete_current", args(id)) as? JSONObject)?.let {
    DeleteOutcome(it.getInt("app_id"), it.optIntOrNull("version_id"), it.optString("title"), it.optIntOrNull("promoted"))
}

/** Bring back a deleted app (`version` null) or version. Returns its title. */
suspend fun ApiClient.restoreDeleted(id: Int, version: Int?): String? = rpc("restore_deleted", args(id, version)) as? String

suspend fun ApiClient.deletedItems(): List<DeletedItem> = (rpc("deleted_items", null) as? JSONArray)?.objects()?.map {
    DeletedItem(
        it.getInt("app_id"), it.optIntOrNull("version_id"), it.optIntOrNull("version"), it.optString("title"),
        it.optLong("deleted_at"), it.optInt("versions"),
    )
} ?: emptyList()

/** Delete a deleted app or version for good. */
suspend fun ApiClient.purge(id: Int, version: Int?) {
    rpc("purge", args(id, version))
}

/** Delete everything that is marked deleted for good. Returns how many. */
suspend fun ApiClient.purgeAll(): Int = rpc("purge_all", null) as? Int ?: 0

// MARK: the gallery of public apps

/** One page of the public apps, from where `cursor` says. A server from before pages
 *  sends them all, and the page is made from those here. */
suspend fun ApiClient.publicPage(query: PublicQuery, limit: Int = 40, cursor: String? = null): PublicPage = runCatching {
    val params = listOf(
        "limit" to limit.toString(), "cursor" to (cursor ?: ""), "q" to query.q, "category" to query.category,
        "design" to query.design, "sort" to query.sort, "hide_mine" to if (query.hideMine) "true" else "",
    ).filter { it.second.isNotEmpty() }.joinToString("&") { "${it.first}=${java.net.URLEncoder.encode(it.second, "UTF-8")}" }
    val text = request("v1/public/apps?$params", auth = true)
    if (text.trimStart().startsWith("[")) {
        query.pageOf(JSONArray(text).objects().map(PublicApp::from))
    } else {
        val o = JSONObject(text)
        val designs = o.optJSONArray("designs")
        PublicPage(
            o.getJSONArray("apps").objects().map(PublicApp::from), o.optStringOrNull("next"), o.optInt("total"),
            if (designs == null) emptyList() else List(designs.length()) { designs.getString(it) },
        )
    }
}.getOrElse { if (it is ApiError || it is kotlinx.coroutines.CancellationException) throw it else throw ApiError.Server("Unexpected answer from the server.") }

/** A public app's content; null when it is private again or gone. */
suspend fun ApiClient.publicApp(owner: String, id: Int): SharedApp? {
    val (text, status) = response("v1/public/apps/$owner/$id", auth = true, allowMissing = true)
    if (status == 404) return null
    val o = runCatching { JSONObject(text) }.getOrNull() ?: return null
    if (!o.has("html")) return null
    return SharedApp(o.optString("title"), o.getString("html"), if (o.isNull("windows")) null else o.get("windows"))
}

/** A public app's picture (an image data URL); null when it has none. */
suspend fun ApiClient.publicThumb(owner: String, id: Int): String? {
    val (text, status) = response("v1/public/apps/$owner/$id/thumb", auth = true, allowMissing = true)
    return if (status == 404) null else text
}

/** The ratings of a public app, newest first. */
suspend fun ApiClient.ratings(owner: String, id: Int): List<AppRating> =
    JSONArray(request("v1/public/apps/$owner/$id/ratings", auth = true)).objects().map {
        AppRating(it.optString("user_name"), it.getInt("stars"), it.optString("comment"), it.optBoolean("mine"), it.optLong("updated"))
    }

// MARK: the stage (API.swift's signed-in endpoints)

/** What the server gives this person for the model (`GET /v1/model-login`). */
class GivenModelLogin(val login: ModelLogin?, val unconfirmed: Boolean)

/** The model the server gives this person, if any, and whether it holds one back until they confirm their
 *  email address (the server's `x-tinker-unconfirmed`, the desktop's `awaits_confirmation`). Throws when the
 *  server cannot be asked, so a failure is not taken for "no model". */
suspend fun ApiClient.modelLogin(): GivenModelLogin {
    var unconfirmed = false
    val (text, _) = response("v1/model-login", auth = true, headers = { unconfirmed = it.getHeaderField("x-tinker-unconfirmed") == "1" })
    if (text.isBlank()) return GivenModelLogin(null, unconfirmed)
    return GivenModelLogin(ModelLogin.from(JSONObject(text)), false)
}

/** The prompt clarifier the server gives this person (TypeSafe's Jev, asked before the prompt
 *  coach), as one to ask; null when it has none, has it off, or is too old to know of it.
 *  Kept in memory only: it carries an API key. */
suspend fun ApiClient.clarifier(): Clarifier? {
    val (text, status) = response("v1/clarifier-login", auth = true, allowMissing = true)
    if (status != 200 || text.isBlank()) return null
    val o = runCatching { JSONObject(text) }.getOrNull() ?: return null
    return Clarifier(o.getString("endpoint"), o.getString("api_key"), o.getString("model"))
}

/** A saved app the server ranked for a request (`Ranked`: the summary plus a score). */
data class RankedApp(val app: AppSummary, val score: Float)

/** Saved apps that may fit a request, best first. */
suspend fun ApiClient.rank(prompt: String, minScore: Float, limit: Int): List<RankedApp> =
    (rpc("rank", args(prompt, minScore.toDouble(), limit)) as? JSONArray)?.objects()
        ?.map { RankedApp(AppSummary.from(it), it.optDouble("score").toFloat()) } ?: emptyList()

/** Records a request; returns its id. */
suspend fun ApiClient.logPrompt(text: String): Int =
    rpc("log_prompt", args(text)) as? Int ?: throw ApiError.Server("Unexpected answer from the server.")

/** Makes a request a follow-up of `root`, the first request of its conversation (null: a first request itself). */
suspend fun ApiClient.setPromptRoot(promptId: Int, root: Int?) {
    rpc("set_prompt_root", args(promptId, root))
}

/** Records which app a request produced (`fromCache`: opened from the library). */
suspend fun ApiClient.linkPrompt(promptId: Int, app: Int, fromCache: Boolean) {
    rpc("link_prompt", args(promptId, app, fromCache))
}

/** An app's request chain ("tic tac toe → bigger board"); null when it is gone. */
suspend fun ApiClient.appPrompt(id: Int): String? =
    (rpc("meta", args(id)) as? JSONArray)?.optString(1)

/** The request chain of a new app made from the one on screen (the model gave the
 *  refinement a new title): that app's chain with `request` appended, so the new app
 *  keeps the request that started it (`tinker_core::library::follow_on`). */
fun followOn(chain: String?, request: String): String =
    chain?.trim().takeUnless { it.isNullOrEmpty() }?.let { "$it → ${request.trim()}" } ?: request

/** Saves a new version of an app; `refinement` is the request that changed it. */
suspend fun ApiClient.updateApp(id: Int, refinement: String, html: String, provider: String, model: String) {
    rpc("update_app", args(id, refinement, html, provider, model))
}

/** Records what a request cost (`TurnRecord` in store/src/model.rs). */
suspend fun ApiClient.insertTurn(record: JSONObject) {
    rpc("insert_turn", args(record))
}

/** Rate someone else's public app 1 to 5 stars (again to change it); 0 withdraws the rating. */
suspend fun ApiClient.rate(owner: String, id: Int, stars: Int, comment: String) {
    val path = "v1/public/apps/$owner/$id/ratings"
    if (stars == 0) {
        response(path, "DELETE", auth = true, allowMissing = true)
    } else {
        request(path, "PUT", JSONObject().put("stars", stars).put("comment", comment).toString(), auth = true)
    }
}
