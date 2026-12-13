package com.gepsoft.tinker

import android.content.Context
import android.database.sqlite.SQLiteDatabase
import android.provider.OpenableColumns
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import android.text.format.DateUtils
import android.text.format.Formatter
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import org.json.JSONObject
import java.io.File

// /databases (Databases.swift; View > Databases on the desktop, src-tauri/src/databases.rs):
// the databases made from CSV and Excel files, kept as `.sqlite` files in one folder next to
// a `sources.json` that says which stored file each came from. The list, with the tables of
// each and their row counts, Create database (from a CSV or Excel file on the device, as the
// desktop's: `tinker_core::tabular`) and Delete. The SQLite connector reaches them.

data class DatabaseInfo(
    /** The file name, `Sales.sqlite`. */
    val name: String,
    val size: Long,
    /** Milliseconds since 1970. */
    val modified: Long,
    val tables: List<Table>,
    /** The stored file it was made from, when known. */
    val source: String?,
) {
    data class Table(val name: String, val rows: Long)

    val title get() = if (name.endsWith(".sqlite", ignoreCase = true)) name.dropLast(7) else name
}

object Databases {
    /** Where they are kept (the desktop's `created_databases_dir`). */
    fun folder(context: Context) = File(context.filesDir, "Databases")

    /** Every database in the folder, by name. */
    fun list(context: Context): List<DatabaseInfo> {
        val dir = folder(context)
        val sources = runCatching { JSONObject(File(dir, "sources.json").readText()) }.getOrDefault(JSONObject())
        return (dir.listFiles() ?: emptyArray()).filter { it.extension.lowercase() == "sqlite" }.map { f ->
            DatabaseInfo(f.name, f.length(), f.lastModified(), tables(f), sources.optJSONObject(f.name)?.optString("file_name")?.ifEmpty { null })
        }.sortedWith(compareBy(String.CASE_INSENSITIVE_ORDER) { it.name })
    }

    /** The tables of a database with their row counts, read without changing the file. */
    private fun tables(file: File): List<DatabaseInfo.Table> = runCatching {
        SQLiteDatabase.openDatabase(file.path, null, SQLiteDatabase.OPEN_READONLY).use { db ->
            val names = db.rawQuery("SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%' ORDER BY name", null)
                .use { c -> buildList { while (c.moveToNext()) add(c.getString(0)) } }
            names.map { name ->
                val rows = runCatching {
                    db.rawQuery("SELECT count(*) FROM \"${name.replace("\"", "\"\"")}\"", null).use { c -> if (c.moveToFirst()) c.getLong(0) else 0L }
                }.getOrDefault(0L)
                DatabaseInfo.Table(name, rows)
            }
        }
    }.getOrDefault(emptyList())

    /** "Create database": the data of a CSV or Excel file in a new database named after it
     *  (`Sales (2).sqlite` when that name is taken), as the desktop's (`tinker_core::tabular`). Answers its file name. */
    fun create(context: Context, fileName: String, data: ByteArray): String {
        val dir = folder(context).apply { mkdirs() }
        val stem = fileName.substringBeforeLast('.').replace("/", "-").ifEmpty { "data" }
        fun taken(n: String) = File(dir, "$n.sqlite").exists()
        val name = if (taken(stem)) (2..1000).map { "$stem ($it)" }.firstOrNull { !taken(it) } ?: stem else stem
        val file = "$name.sqlite"
        try {
            uniffi.tinker_ffi.createDatabase(fileName, data, File(dir, file).path)
        } catch (e: uniffi.tinker_ffi.CoreException) {
            throw ApiError.Server(e.describe())
        }
        val manifest = File(dir, "sources.json")
        val sources = runCatching { JSONObject(manifest.readText()) }.getOrDefault(JSONObject())
        sources.put(file, JSONObject().put("file_name", fileName))
        runCatching { manifest.writeText(sources.toString(2)) }
        return file
    }

    /** `convert_datafile_to_db` (the desktop's `tabular::create_database`): the stored CSV or Excel file
     *  `fileName` (`data`, its bytes; `fileId`, its id) in `<name>.sqlite`, `name` being the database's name
     *  (default: the file's). When that database exists and `replace` is false nothing changes and the answer
     *  is `{exists: true, name, suggestion}` with a name that is still free. */
    fun convert(context: Context, fileId: Int, fileName: String, data: ByteArray, name: String?, replace: Boolean): JSONObject {
        val dir = folder(context).apply { mkdirs() }
        val typed = name?.trim()?.ifEmpty { null }
        val stem = stem(typed ?: fileName, fromFile = typed == null)
        val file = "$stem.sqlite"
        val target = File(dir, file)
        fun taken(n: String) = File(dir, "$n.sqlite").exists()
        if (taken(stem) && !replace) {
            return JSONObject().put("exists", true).put("name", file)
                .put("suggestion", (2..1000).map { "$stem ($it)" }.firstOrNull { !taken(it) } ?: "")
        }
        // Made beside it first, so a file that cannot be read leaves the old database as it was.
        val fresh = File(dir, ".${java.util.UUID.randomUUID()}.sqlite.part")
        try {
            val tables = try {
                uniffi.tinker_ffi.createDatabase(fileName, data, fresh.path)
            } catch (e: uniffi.tinker_ffi.CoreException) {
                throw ApiError.Server(e.describe())
            }
            if (!fresh.renameTo(target)) throw ApiError.Server("The database could not be written.")
            remember(dir, file, JSONObject().put("file_id", fileId).put("file_name", fileName))
            return JSONObject().put("name", file).put("path", target.path).put("tables", org.json.JSONArray(tables.map {
                JSONObject().put("name", it.name).put("columns", it.columns.toLong()).put("rows", it.rows.toLong())
            }))
        } finally {
            fresh.delete()
        }
    }

    /** A database's file name without `.sqlite`, safe on disk (the desktop's `database_stem`): from a stored
     *  file's name (dropping its extension) or from a name typed for it (dropping a `.sqlite`). */
    fun stem(name: String, fromFile: Boolean): String {
        val base = name.split('/', '\\').last().trim()
        val safe = base.map { if (it.isLetterOrDigit() || it in ".-_ ()") it else '_' }.joinToString("").trim('.', ' ')
        val disk = safe.ifEmpty { "file" }
        val stem = when {
            fromFile -> if ('.' in disk.drop(1)) disk.substringBeforeLast('.') else disk
            disk.endsWith(".sqlite", ignoreCase = true) -> disk.dropLast(".sqlite".length).trimEnd()
            else -> disk
        }
        return stem.ifEmpty { "data" }
    }

    /** Note in `sources.json` which file a database was made from. */
    private fun remember(dir: File, file: String, source: JSONObject) {
        val manifest = File(dir, "sources.json")
        val sources = runCatching { JSONObject(manifest.readText()) }.getOrDefault(JSONObject())
        sources.put(file, source)
        runCatching { manifest.writeText(sources.toString(2)) }
    }

    /** Delete one, and its place in `sources.json`. */
    fun delete(context: Context, name: String) {
        if (name.isEmpty() || name.contains("/") || !name.lowercase().endsWith(".sqlite")) throw ApiError.Server(tr("That database no longer exists."))
        val dir = folder(context)
        val file = File(dir, name)
        if (!file.delete()) throw ApiError.Server(tr("That database no longer exists."))
        val manifest = File(dir, "sources.json")
        runCatching {
            val sources = JSONObject(manifest.readText())
            if (sources.remove(name) != null) manifest.writeText(sources.toString(2))
        }
    }
}

/** `/databases`: the list, each with Delete. */
@Composable
fun DatabasesView(model: AppModel) {
    val context = LocalContext.current
    var items by remember { mutableStateOf<List<DatabaseInfo>?>(null) }
    var deleting by remember { mutableStateOf<DatabaseInfo?>(null) }
    LaunchedEffect(Unit) { items = withContext(Dispatchers.IO) { Databases.list(context) } }
    val scope = rememberCoroutineScope()
    val pick = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri ->
        if (uri != null) scope.launch {
            try {
                val made = withContext(Dispatchers.IO) {
                    val name = context.contentResolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)
                        ?.use { c -> if (c.moveToFirst()) c.getString(0) else null } ?: "data.csv"
                    val data = context.contentResolver.openInputStream(uri)?.use { it.readBytes() }
                        ?: throw ApiError.Server(tr("Could not read the file."))
                    Databases.create(context, name, data)
                }
                items = withContext(Dispatchers.IO) { Databases.list(context) }
                model.show(tr("Made the database %@.", made))
            } catch (e: ApiError) {
                model.show(e.message ?: "")
            }
        }
    }
    val list = items
    Column(Modifier.fillMaxSize()) {
    TextButton(onClick = {
        pick.launch(arrayOf("text/csv", "text/comma-separated-values", "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
            "application/vnd.ms-excel", "application/octet-stream"))
    }, Modifier.padding(horizontal = 8.dp)) { Text(tr("Create database…")) }
    Box(Modifier.fillMaxSize()) {
        when {
            list == null -> CircularProgressIndicator(Modifier.align(Alignment.Center))
            list.isEmpty() -> Column(Modifier.align(Alignment.Center).padding(32.dp), horizontalAlignment = Alignment.CenterHorizontally,
                verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Text(tr("No databases yet"), style = MaterialTheme.typography.titleMedium)
                Text(tr("Make one from a CSV or Excel file with Create database. The assistant and your apps read it through the SQLite connector."),
                    style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
            }
            else -> LazyColumn(Modifier.fillMaxSize()) {
                items(list, key = { it.name }) { d ->
                    Column(
                        Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 10.dp),
                        verticalArrangement = Arrangement.spacedBy(4.dp),
                    ) {
                        Text(d.title, fontWeight = FontWeight.SemiBold)
                        Text(
                            listOf(
                                d.source?.let { tr("From %@", it) } ?: tr("Made from an unknown file"),
                                Formatter.formatShortFileSize(context, d.size),
                                DateUtils.getRelativeTimeSpanString(d.modified, System.currentTimeMillis(), DateUtils.MINUTE_IN_MILLIS).toString(),
                            ).joinToString(" · "),
                            style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant,
                        )
                        if (d.tables.isNotEmpty()) {
                            Text(d.tables.joinToString(", ") { tr("%@: %lld rows", it.name, it.rows) },
                                style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                        }
                        TextButton(onClick = { deleting = d }, Modifier.align(Alignment.End)) {
                            Text(tr("Delete"), color = MaterialTheme.colorScheme.error)
                        }
                    }
                    HorizontalDivider(Modifier.padding(horizontal = 16.dp))
                }
            }
        }
    }
    }
    deleting?.let { d ->
        AlertDialog(
            onDismissRequest = { deleting = null },
            title = { Text(tr("Delete the database “%@”?", d.title)) },
            text = { Text(tr("The file it was made from is not touched.")) },
            confirmButton = {
                TextButton(onClick = {
                    deleting = null
                    try {
                        Databases.delete(context, d.name)
                        items = Databases.list(context)
                    } catch (e: ApiError) {
                        model.show(e.message ?: "")
                    }
                }) { Text(tr("Delete"), color = MaterialTheme.colorScheme.error) }
            },
            dismissButton = { TextButton(onClick = { deleting = null }) { Text(tr("Cancel")) } },
        )
    }
}
