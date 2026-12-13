package com.gepsoft.tinker

import android.content.Context
import android.content.Intent
import android.database.Cursor
import android.net.Uri
import android.os.Environment
import android.provider.DocumentsContract
import android.provider.DocumentsContract.Document
import android.util.Base64
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import org.json.JSONArray
import org.json.JSONObject
import uniffi.tinker_ffi.folderName
import java.io.File
import java.io.IOException

/**
 * Shared folders (SharedFolders.swift, the desktop's /folders): folders the person
 * picks with Android's folder picker, which the model (folder_list, folder_search,
 * folder_read, folder_write, folder_delete) and apps (tinker.folder) can use.
 * Reading and adding files run freely, deleting asks every time.
 *
 * The engine's folder tools (`tinker_core::folders`) work on file-system paths and
 * Android hands out document trees (`content://`), so the same tools are written
 * here over `DocumentsContract`, answering the same JSON with the same rules: paths
 * are relative and stay inside their folder, folders come before files, existing
 * files are never overwritten, only files are deleted. The two folders a new install
 * starts with are the app's own, on the file system (`file://`); the tools reach both
 * kinds through a `Drive`.
 */
class SharedFolders(private val context: Context) {
    /** A shared folder: the name the model and apps use, where it is (for the person), its tree (or a `file://` folder). */
    data class Entry(val name: String, val place: String, val uri: String) {
        val isFile get() = uri.startsWith("file:")
    }

    private val prefs = context.getSharedPreferences("tinker", Context.MODE_PRIVATE)

    var entries by mutableStateOf(load()); private set
    val names get() = entries.map { it.name }

    init {
        seedDefaults()
    }

    /** The desktop starts with Pictures and Documents shared (`store::files::default_folders`), once: after
     *  that the list belongs to the person, even if they empty it. Android gives no silent way into the phone's
     *  own Documents and Pictures, so here they are the app's own (`getExternalFilesDir`): they go with the
     *  app when it is uninstalled, and the phone's gallery and most file managers do not show them. */
    private fun seedDefaults() {
        if (prefs.getBoolean(SEEDED, false)) return
        prefs.edit().putBoolean(SEEDED, true).apply()
        val seeds = listOf("pictures" to Environment.DIRECTORY_PICTURES, "documents" to Environment.DIRECTORY_DOCUMENTS)
            // A folder the person already shared under the name keeps it (the tools ignore case in names).
            .filter { (name, _) -> entries.none { it.name.equals(name, ignoreCase = true) } }
            .map { (name, type) ->
                val dir = context.getExternalFilesDir(type) ?: File(context.filesDir, type)
                dir.mkdirs()
                Entry(name, dir.path, Uri.fromFile(dir).toString())
            }
        if (seeds.isEmpty()) return
        entries = (entries + seeds).sortedBy { it.name }
        save()
    }

    private fun load(): List<Entry> = runCatching {
        val a = JSONArray(prefs.getString(KEY, "[]"))
        List(a.length()) { a.getJSONObject(it).let { o -> Entry(o.getString("name"), o.optString("place"), o.getString("uri")) } }
    }.getOrDefault(emptyList())

    private fun save() {
        val a = JSONArray(entries.map { JSONObject().put("name", it.name).put("place", it.place).put("uri", it.uri) })
        prefs.edit().putString(KEY, a.toString()).apply()
    }

    /** Share a tree picked in the folder picker under `raw` (made safe; a number is added when taken). */
    fun add(tree: Uri, raw: String) {
        context.contentResolver.takePersistableUriPermission(
            tree, Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_GRANT_WRITE_URI_PERMISSION,
        )
        val place = placeOf(tree)
        var name = folderName(raw).ifEmpty { folderName(place) }.ifEmpty { "folder" }
        val base = name
        var n = 2
        while (entries.any { it.name == name }) name = "$base-${n++}"
        entries = entries + Entry(name, place, tree.toString())
        save()
    }

    fun remove(name: String) {
        val e = entries.firstOrNull { it.name == name } ?: return
        entries = entries - e
        save()
        if (!e.isFile && entries.none { it.uri == e.uri }) {
            runCatching {
                context.contentResolver.releasePersistableUriPermission(
                    Uri.parse(e.uri), Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_GRANT_WRITE_URI_PERMISSION,
                )
            }
        }
    }

    /** What the picker's tree is called: the folder's own name. */
    fun placeOf(tree: Uri): String {
        val doc = DocumentsContract.buildDocumentUriUsingTree(tree, DocumentsContract.getTreeDocumentId(tree))
        return query(doc)?.name ?: DocumentsContract.getTreeDocumentId(tree).substringAfterLast(':').substringAfterLast('/')
    }

    /** Run a folder tool with its JSON input (off the main thread); the answer is the engine's JSON. */
    suspend fun run(tool: String, input: JSONObject): JSONObject = withContext(Dispatchers.IO) {
        try {
            runTool(tool, input)
        } catch (e: SecurityException) {
            throw ApiError.Server("Android no longer lets Tinker into that folder. Share it again in Settings → Shared folders.")
        }
    }

    /** A file's size in a shared folder, without reading it; null when it is not there. */
    suspend fun sizeOf(folder: String, path: String): Long? = withContext(Dispatchers.IO) {
        runCatching { resolve(scope(folder, path)).second?.takeIf { !it.isDir }?.size }.getOrNull()
    }

    /** A whole file of a shared folder, for a published page (the same rules as `folder_read`),
     *  and when it last changed (seconds; 0 when unknown). At most `limit` bytes. */
    suspend fun readWhole(folder: String, path: String, limit: Long): Pair<ByteArray, Long> = withContext(Dispatchers.IO) {
        try {
            val at = scope(folder, path)
            val d = existing(at)
            if (d.isDir || d.size > limit) fail("“${at.label}”: it is not a picture a page can carry.")
            val bytes = at.drive.read(d.id) ?: fail("Could not read ${at.label}.")
            if (bytes.size > limit) fail("“${at.label}”: it is not a picture a page can carry.")
            bytes to (d.modified ?: 0)
        } catch (e: SecurityException) {
            throw ApiError.Server("Android no longer lets Tinker into that folder. Share it again in Settings → Shared folders.")
        }
    }

    // MARK: the tools (tinker_core::folders::run)

    private fun runTool(tool: String, input: JSONObject): JSONObject {
        if (tool == "list_folders") {
            return JSONObject().put("folders", JSONArray(entries.map { JSONObject().put("name", it.name).put("path", it.place) }))
        }
        val base64 = input.optString("encoding") == "base64"
        val folder = input.opt("folder") as? String ?: fail("Missing string argument `folder`.")
        val at = scope(folder, input.opt("path") as? String ?: "")
        val limit = (input.opt("limit") as? Number)?.toLong()?.takeIf { it >= 0 }?.coerceIn(1, MAX_LIMIT.toLong())?.toInt() ?: DEFAULT_LIMIT
        val exts = input.optJSONArray("extensions")?.let { a ->
            (0 until a.length()).mapNotNull { a.opt(it) as? String }.map { it.trimStart('.').lowercase() }
        } ?: emptyList()
        return when (tool) {
            "folder_list" -> list(at, exts, limit)
            "folder_search" -> search(at, input.opt("query") as? String ?: "", exts, input.optBoolean("include_dirs", false), limit)
            "folder_read" -> read(at, base64)
            "folder_write" -> write(at, input.opt("content") as? String ?: fail("Missing string argument `content`."), base64)
            "folder_delete" -> delete(at)
            else -> fail("Unknown folder tool `$tool`.")
        }
    }

    /** A path inside a shared folder: the parts that exist, and the ones still to make. */
    private class Scoped(val folder: String, val drive: Drive, val parts: List<String>) {
        val rel get() = parts.joinToString("/")
        val label get() = if (parts.isEmpty()) folder else "$folder/$rel"
    }

    private fun scope(name: String, raw: String): Scoped {
        val n = name.trim()
        val e = entries.firstOrNull { it.name.equals(n, ignoreCase = true) } ?: fail(
            if (entries.isEmpty()) "No shared folders are configured."
            else "Unknown folder `$n`. Available: ${entries.joinToString(", ") { it.name }}.",
        )
        val rel = raw.trim()
        if (rel.getOrNull(1) == ':' || rel.startsWith("/") || rel.startsWith("\\")) fail(OUTSIDE)
        val parts = rel.replace('\\', '/').split('/').filter { it.isNotEmpty() && it != "." }
        if (parts.any { it == ".." }) fail(OUTSIDE)
        val uri = Uri.parse(e.uri)
        return Scoped(e.name, if (e.isFile) FileDrive(File(uri.path ?: "")) else TreeDrive(uri), parts)
    }

    /** One document: its id, name, type, size and when it changed. */
    private class Doc(val id: String, val name: String, val mime: String, val size: Long, val modified: Long?) {
        val isDir get() = mime == Document.MIME_TYPE_DIR
    }

    /** What the tools need of a shared folder, whichever kind it is. A document's id means something only to its drive. */
    private interface Drive {
        fun root(): Doc?
        fun children(id: String): List<Doc>
        fun read(id: String): ByteArray?
        fun makeFolder(parent: String, name: String): Doc?
        fun writeFile(parent: String, name: String, bytes: ByteArray): Boolean
        fun delete(id: String): Boolean
    }

    /** A folder the person picked: a document tree. */
    private inner class TreeDrive(private val tree: Uri) : Drive {
        private fun uri(id: String) = DocumentsContract.buildDocumentUriUsingTree(tree, id)
        private val resolver get() = context.contentResolver

        override fun root() = query(uri(DocumentsContract.getTreeDocumentId(tree)))

        override fun children(id: String): List<Doc> {
            val uri = DocumentsContract.buildChildDocumentsUriUsingTree(tree, id)
            return resolver.query(uri, columns, null, null, null)?.use { c ->
                buildList { while (c.moveToNext()) add(doc(c)) }
            } ?: emptyList()
        }

        override fun read(id: String) = resolver.openInputStream(uri(id))?.use { it.readBytes() }

        override fun makeFolder(parent: String, name: String) =
            DocumentsContract.createDocument(resolver, uri(parent), Document.MIME_TYPE_DIR, name)?.let(::query)

        override fun writeFile(parent: String, name: String, bytes: ByteArray): Boolean {
            // As octet-stream: a provider adds an extension to a name that does not fit the type.
            val file = DocumentsContract.createDocument(resolver, uri(parent), "application/octet-stream", name) ?: return false
            return resolver.openOutputStream(file, "w")?.use { it.write(bytes) } != null
        }

        override fun delete(id: String) = DocumentsContract.deleteDocument(resolver, uri(id))
    }

    /** One of the app's own folders, on the file system. Ids are paths; a name only ever comes from
     *  one part of a checked path (`scope`), or from listing the folder it is in. */
    private class FileDrive(private val top: File) : Drive {
        private fun doc(f: File) = Doc(
            f.path, f.name, if (f.isDirectory) Document.MIME_TYPE_DIR else mime(f.name),
            if (f.isDirectory) 0 else f.length(), f.lastModified().takeIf { it > 0 }?.let { it / 1000 },
        )

        // The folder comes back if something emptied the app's storage.
        override fun root() = if (top.isDirectory || top.mkdirs()) doc(top) else null

        override fun children(id: String) = File(id).listFiles()?.map(::doc) ?: emptyList()

        override fun read(id: String) = try {
            File(id).readBytes()
        } catch (e: IOException) {
            null
        }

        override fun makeFolder(parent: String, name: String) = File(parent, name).takeIf { it.mkdir() }?.let(::doc)

        override fun writeFile(parent: String, name: String, bytes: ByteArray) = try {
            val file = File(parent, name)
            file.createNewFile() && run { file.writeBytes(bytes); true }
        } catch (e: IOException) {
            false
        }

        override fun delete(id: String) = File(id).delete()
    }

    private val columns = arrayOf(
        Document.COLUMN_DOCUMENT_ID, Document.COLUMN_DISPLAY_NAME, Document.COLUMN_MIME_TYPE,
        Document.COLUMN_SIZE, Document.COLUMN_LAST_MODIFIED,
    )

    private fun doc(c: Cursor) = Doc(
        c.getString(0), c.getString(1) ?: "", c.getString(2) ?: "",
        if (c.isNull(3)) 0 else c.getLong(3), if (c.isNull(4)) null else c.getLong(4) / 1000,
    )

    private fun query(uri: Uri): Doc? = context.contentResolver.query(uri, columns, null, null, null)?.use { c ->
        if (c.moveToFirst()) doc(c) else null
    }

    private fun root(at: Scoped): Doc = at.drive.root() ?: fail("The folder `${at.folder}` is not available.")

    /** The document at `at`, or null (and how far it got) when part of the path is missing. */
    private fun resolve(at: Scoped): Pair<List<Doc>, Doc?> {
        val chain = mutableListOf(root(at))
        for (part in at.parts) {
            val next = at.drive.children(chain.last().id).firstOrNull { it.name == part } ?: return chain to null
            chain += next
        }
        return chain to chain.last()
    }

    private fun existing(at: Scoped): Doc = resolve(at).second ?: fail("No such file or directory: ${at.label}")

    private fun entry(path: String, d: Doc) = JSONObject()
        .put("path", path).put("name", d.name).put("is_dir", d.isDir)
        .put("size", if (d.isDir) 0 else d.size).put("modified", d.modified ?: JSONObject.NULL)

    private fun matchesExt(name: String, exts: List<String>) =
        exts.isEmpty() || (name.contains('.') && name.substringAfterLast('.').lowercase() in exts)

    private fun join(rel: String, name: String) = if (rel.isEmpty()) name else "$rel/$name"

    private fun list(at: Scoped, exts: List<String>, limit: Int): JSONObject {
        val dir = existing(at)
        if (!dir.isDir) fail("Not a directory: ${at.label}")
        val all = at.drive.children(dir.id)
            .filter { it.isDir || matchesExt(it.name, exts) }
            .sortedWith(compareBy<Doc>({ !it.isDir }, { it.name.lowercase() }))
        return JSONObject().put("folder", at.folder).put("path", at.rel)
            .put("entries", JSONArray(all.take(limit).map { entry(join(at.rel, it.name), it) }))
            .put("total", all.size).put("truncated", all.size > limit)
    }

    private fun search(at: Scoped, query: String, exts: List<String>, includeDirs: Boolean, limit: Int): JSONObject {
        val words = query.split(Regex("\\s+")).filter { it.isNotEmpty() }.map { it.lowercase() }
        val found = mutableListOf<JSONObject>()
        val start = existing(at)
        val stack = ArrayDeque(listOf(start.id to at.rel))
        var visited = 0
        var truncated = false
        walk@ while (stack.isNotEmpty()) {
            val (id, rel) = stack.removeLast()
            for (d in at.drive.children(id)) {
                if (++visited > MAX_VISITED) { truncated = true; break@walk }
                val path = join(rel, d.name)
                if (d.isDir) stack.addLast(d.id to path)
                if (d.isDir && !includeDirs) continue
                if (!d.isDir && !matchesExt(d.name, exts)) continue
                val hay = path.lowercase()
                if (words.all { hay.contains(it) }) {
                    if (found.size >= limit) { truncated = true; break@walk }
                    found += entry(path, d)
                }
            }
        }
        found.sortBy { it.getString("path") }
        return JSONObject().put("folder", at.folder).put("results", JSONArray(found)).put("truncated", truncated)
    }

    private fun read(at: Scoped, base64: Boolean): JSONObject {
        val d = existing(at)
        if (d.isDir) fail("That is not a file.")
        if (d.size > MAX_READ_BYTES) fail("File is too large (${d.size} bytes).")
        val bytes = at.drive.read(d.id) ?: fail("Could not read ${at.label}.")
        if (bytes.size > MAX_READ_BYTES) fail("File is too large (${bytes.size} bytes).")
        val content = if (base64) Base64.encodeToString(bytes, Base64.NO_WRAP) else bytes.decodeToString()
        return JSONObject().put("folder", at.folder).put("path", at.label).put("size", bytes.size)
            .put("mime", mime(d.name)).put("content", content)
    }

    private fun write(at: Scoped, content: String, base64: Boolean): JSONObject {
        if (at.parts.isEmpty()) fail("Give a file path inside the folder.")
        val bytes = if (base64) {
            runCatching { Base64.decode(content.trim(), Base64.DEFAULT) }.getOrNull() ?: fail("Content is not valid base64.")
        } else content.toByteArray()
        val (chain, found) = resolve(at)
        if (found != null) fail("${at.label} already exists. Choose another name; existing files are never overwritten.")
        // Make the folders still missing on the way, then the file (a provider would rename a clash, so it was checked first).
        var parent = chain.last()
        for (part in at.parts.subList(chain.size - 1, at.parts.size - 1)) {
            parent = at.drive.makeFolder(parent.id, part) ?: fail("Could not make the folder $part.")
        }
        if (!parent.isDir) fail("Not a directory: ${at.folder}/${at.parts.dropLast(1).joinToString("/")}")
        if (!at.drive.writeFile(parent.id, at.parts.last(), bytes)) fail("Could not write ${at.label}.")
        return JSONObject().put("path", at.label).put("bytes", bytes.size)
    }

    private fun delete(at: Scoped): JSONObject {
        if (at.parts.isEmpty()) fail("Give a file path inside the folder.")
        val d = existing(at)
        if (d.isDir) fail("Only files can be deleted, not folders.")
        if (!at.drive.delete(d.id)) fail("Could not delete ${at.label}.")
        return JSONObject().put("deleted", at.label)
    }

    companion object {
        private const val KEY = "sharedFolders"
        private const val SEEDED = "sharedFoldersSeeded"
        /** The folder tools (the desktop's names). */
        val TOOLS = setOf("list_folders", "folder_list", "folder_search", "folder_read", "folder_write", "folder_delete")
        private const val DEFAULT_LIMIT = 200
        private const val MAX_LIMIT = 2000
        private const val MAX_VISITED = 200_000
        private const val MAX_READ_BYTES = 20L * 1024 * 1024
        private const val OUTSIDE = "Paths must be relative to the folder, without `..`."

        private fun fail(message: String): Nothing = throw ApiError.Server(message)

        /** By extension, as the engine does (`tinker_core::folders::mime`). */
        fun mime(name: String): String = when (name.substringAfterLast('.', "").lowercase()) {
            "jpg", "jpeg" -> "image/jpeg"
            "png" -> "image/png"
            "gif" -> "image/gif"
            "webp" -> "image/webp"
            "bmp" -> "image/bmp"
            "svg" -> "image/svg+xml"
            "avif" -> "image/avif"
            "pdf" -> "application/pdf"
            "txt", "md", "log" -> "text/plain"
            "csv" -> "text/csv"
            "json" -> "application/json"
            "html", "htm" -> "text/html"
            "mp3" -> "audio/mpeg"
            "wav" -> "audio/wav"
            "mp4" -> "video/mp4"
            "webm" -> "video/webm"
            else -> "application/octet-stream"
        }
    }
}
