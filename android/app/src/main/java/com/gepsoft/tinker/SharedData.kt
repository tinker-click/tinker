package com.gepsoft.tinker

import android.content.Context
import org.json.JSONArray
import org.json.JSONObject
import uniffi.tinker_ffi.publishPageKey
import uniffi.tinker_ffi.sharedBlock

// tinker.shared from the app on screen (the desktop's `shared_call`, src-tauri/src/commands/publish.rs,
// and ui/js/widgets/shared-draft.js): the shared data of the page the app was published as, read and
// changed as its owner. An app that is not published, or was published before it shared anything,
// keeps a draft on this device instead, under the app's lasting id, so the owner can try it before
// publishing; publishing starts from empty on the server.

/** An app's lasting id: answers from visitors belong to the app they were sent to, and library ids
 *  repeat across libraries and accounts. Kept in the library's meta (`app-uid:<id>`), as on the desktop. */
suspend fun AppModel.appTag(id: Int, make: Boolean): String? {
    val key = "app-uid:$id"
    call { it.metaGet(key) }?.takeIf { it.isNotEmpty() }?.let { return it }
    if (!make) return null
    val tag = java.util.UUID.randomUUID().toString().replace("-", "")
    call { it.metaSet(key, tag) }
    return tag
}

/** Where the library remembers which page an app was last published as. */
fun appPageKey(id: Int) = "published-app:$id"

/** The page app `id` was last published as, while it is still published from it. */
internal suspend fun AppModel.pageOf(id: Int): String? {
    val slug = runCatching { call { it.metaGet(appPageKey(id)) } }.getOrNull()?.takeIf { it.isNotEmpty() } ?: return null
    val from = runCatching { call { it.metaGet(publishPageKey(slug)) } }.getOrNull()
    return slug.takeIf { from == "$id" }
}

/** Where the library remembers that a page's shared data is on GUN, and that an app uses
 *  someone else's data there (shared with you): `<owner>/<uid>`, as on the desktop. */
fun gunPageKey(slug: String) = "published-gun:${slug.trim().lowercase()}"
fun gunAppKey(id: Int) = "gun-space:$id"

/** The GUN space app `id` uses, `(owner, uid)`, or null when its data is not on GUN. */
internal suspend fun AppModel.gunSpace(id: Int): Pair<String, String>? {
    if (onDevice) return null
    val link = pageOf(id)?.let { slug -> runCatching { call { it.metaGet(gunPageKey(slug)) } }.getOrNull() }?.takeIf { it.isNotEmpty() }
        ?: runCatching { call { it.metaGet(gunAppKey(id)) } }.getOrNull()?.takeIf { it.isNotEmpty() }
        ?: return null
    val at = link.indexOf('/')
    return if (at > 0) link.substring(0, at) to link.substring(at + 1) else null
}

object SharedData {
    /** `shared_list` or `shared_op` for the app `appId` (`html` as on screen). */
    suspend fun call(model: AppModel, appId: Int?, html: String, method: String, args: JSONObject): Any? {
        if (method != "shared_list" && method != "shared_op") throw ApiError.Server("Unknown method: $method")
        val id = appId ?: throw ApiError.Server("Save the app first: shared data belongs to an app in your library.")
        // On GUN: answered by this device's data host, live and offline (DataHost.kt).
        model.gunSpace(id)?.let { (owner, uid) -> return DataHost.shared(model, owner, uid, method, args) }
        // Published, but this library does not know its space yet (a page the server moved there
        // from the old engine, or published from another device): the server says.
        val slug = if (model.onDevice || model.gunRelay == null) null else model.pageOf(id)
        if (slug != null) {
            val space = model.call { it.siteInfo() }.pages.firstOrNull { it.slug.equals(slug, ignoreCase = true) }?.gun
            if (space != null) {
                runCatching { model.call { it.setMeta(gunPageKey(slug), "${space.owner}/${space.uid}") } }
                return DataHost.shared(model, space.owner, space.uid, method, args)
            }
        }
        val tag = model.appTag(id, make = true) ?: throw ApiError.Server("The app has no id.")
        val block = sharedBlock(html)?.let { JSONObject(it) }
        block?.optString("error")?.takeIf { it.isNotEmpty() }?.let { throw ApiError.Server(it) }
        return Draft(model.getApplication(), tag).call(block?.optJSONObject("collections") ?: JSONObject(), method, args)
    }

    private fun JSONObject.optLongOrNull(key: String): Long? = if (has(key) && !isNull(key)) optLong(key) else null

    /** The draft of an app not published yet (role "unpublished"): the owner may do everything here;
     *  the app's tinker-shared block still names the collections and their limits. */
    private class Draft(context: Context, private val app: String) {
        private val prefs = context.getSharedPreferences("tinker_shared_draft", Context.MODE_PRIVATE)

        private fun load(): JSONObject = runCatching { JSONObject(prefs.getString(app, null) ?: "") }.getOrNull()
            ?.takeIf { it.has("seq") && it.optJSONObject("records") != null }
            ?: JSONObject().put("seq", 1).put("records", JSONObject())

        private fun now() = System.currentTimeMillis() / 1000

        fun call(declared: JSONObject, method: String, args: JSONObject): Any {
            val d = load()
            val seq = d.getLong("seq")
            val records = d.getJSONObject("records")
            if (method == "shared_list") {
                if (args.has("since") && !args.isNull("since") && args.optLong("since") == seq) {
                    return JSONObject().put("seq", seq).put("unchanged", true)
                }
                val collections = JSONObject()
                for (name in declared.keys()) {
                    val c = JSONObject(declared.getJSONObject(name).toString())
                    val recs = records.optJSONObject(name) ?: JSONObject()
                    val list = recs.keys().asSequence().map { k ->
                        val r = recs.getJSONObject(k)
                        JSONObject().put("key", k).put("value", r.opt("value") ?: JSONObject.NULL).put("mine", true)
                            .put("at", r.optLong("at")).put("updated", r.optLong("updated")).put("author", "owner")
                    }.sortedWith(compareBy<JSONObject> { it.optLong("at") }.thenBy { it.optString("key") }).toList()
                    collections.put(name, c.put("records", JSONArray(list)))
                }
                return JSONObject().put("seq", seq).put("open", true).put("role", "unpublished").put("collections", collections)
            }
            val name = args.opt("collection")?.toString() ?: ""
            val c = declared.optJSONObject(name) ?: throw ApiError.Server("This page has no shared collection “$name”.")
            val recs = records.optJSONObject(name) ?: JSONObject().also { records.put(name, it) }
            val room = {
                if (recs.length() >= c.optInt("max", 500)) throw ApiError.Server("“$name” is full.")
            }
            val value = if (args.has("value")) args.get("value") else JSONObject.NULL
            var key: String? = if (args.has("key") && !args.isNull("key")) args.get("key").toString() else null
            when (val op = args.optString("op")) {
                "claim", "put" -> {
                    val k = key?.takeIf { it.isNotEmpty() } ?: throw ApiError.Server("A key is 1 to 100 characters, without line breaks.")
                    val old = recs.optJSONObject(k)
                    if (old != null) old.put("value", value).put("updated", now())
                    else {
                        room()
                        recs.put(k, JSONObject().put("value", value).put("at", now()).put("updated", now()))
                    }
                }
                "add" -> {
                    room()
                    key = java.lang.Long.toHexString(java.util.Random().nextLong()).padStart(16, '0').take(12)
                    recs.put(key, JSONObject().put("value", value).put("at", now()).put("updated", now()))
                }
                "remove" -> {
                    if (key == null || !recs.has(key)) return JSONObject().put("ok", true).put("key", key ?: JSONObject.NULL).put("removed", false)
                    recs.remove(key)
                }
                "clear" -> {
                    records.put(name, JSONObject())
                    key = null
                }
                else -> throw ApiError.Server("Unknown change: $op")
            }
            d.put("seq", seq + 1)
            prefs.edit().putString(app, d.toString()).apply()
            return JSONObject().put("ok", true).put("key", key ?: JSONObject.NULL).put("seq", seq + 1)
        }
    }
}
