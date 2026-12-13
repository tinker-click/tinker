package com.gepsoft.tinker

import android.content.Context
import org.json.JSONArray
import org.json.JSONObject
import java.io.File

/**
 * The library kept on this device, so it opens without the server (a plane, a
 * basement, a server being restarted): the list of apps and every app opened
 * while online (Offline.swift). Saving anything still needs the server.
 */
class OfflineLibrary(context: Context) {
    private val folder = File(context.cacheDir, "Library")

    private fun file(name: String) = File(folder.apply { mkdirs() }, name)

    /** Writes through a temporary file, so a crash never leaves half a file. */
    private fun write(name: String, text: String) {
        runCatching {
            val tmp = file("$name.tmp")
            tmp.writeText(text)
            tmp.renameTo(file(name))
        }
    }

    private fun read(name: String): String? = runCatching { file(name).takeIf { it.exists() }?.readText() }.getOrNull()

    fun saveList(apps: List<AppSummary>, server: String) {
        val list = JSONArray().apply { apps.forEach { put(it.toJson()) } }
        write("apps.json", JSONObject().put("server", server).put("apps", list).toString())
    }

    /** The list kept on this device, if any. (Signing out clears it, so it is
     *  always the signed-in account's.) */
    fun list(): List<AppSummary>? = runCatching {
        val a = JSONObject(read("apps.json") ?: return null).getJSONArray("apps")
        List(a.length()) { AppSummary.from(a.getJSONObject(it)) }
    }.getOrNull()

    fun saveThumbs(thumbs: Map<Int, String>) = saveById("thumbs.json", thumbs)

    fun thumbs(): Map<Int, String> = loadById("thumbs.json")

    /** Which state of each app the list kept here has (`app_revs`). */
    fun saveAppRevs(revs: Map<Int, String>) = saveById("app-revs.json", revs)

    fun appRevs(): Map<Int, String> = loadById("app-revs.json")

    /** Which picture each one kept is (`app_thumb_revs`). */
    fun saveThumbRevs(revs: Map<Int, String>) = saveById("thumb-revs.json", revs)

    fun thumbRevs(): Map<Int, String> = loadById("thumb-revs.json")

    private fun saveById(name: String, values: Map<Int, String>) =
        write(name, JSONObject().apply { values.forEach { (id, value) -> put(id.toString(), value) } }.toString())

    private fun loadById(name: String): Map<Int, String> = runCatching {
        val o = JSONObject(read(name) ?: return emptyMap())
        o.keys().asSequence().mapNotNull { k -> k.toIntOrNull()?.let { it to o.getString(k) } }.toMap()
    }.getOrDefault(emptyMap())

    fun saveApp(app: CachedApp) = write("app-${app.id}.json", app.toJson().toString())

    fun app(id: Int): CachedApp? = runCatching { CachedApp.from(JSONObject(read("app-$id.json") ?: return null)) }.getOrNull()

    /** Forget everything (signing out). */
    fun clear() {
        folder.deleteRecursively()
    }
}
