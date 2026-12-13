package com.gepsoft.tinker

import android.content.Context
import android.graphics.BitmapFactory
import android.net.Uri
import android.provider.DocumentsContract
import android.provider.OpenableColumns
import android.text.format.Formatter
import androidx.activity.compose.BackHandler
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material.icons.automirrored.filled.KeyboardArrowRight
import androidx.compose.material.icons.filled.Add
import androidx.compose.material.icons.filled.KeyboardArrowDown
import androidx.compose.material.icons.filled.MoreVert
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.ListItem
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.VerticalDivider
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.graphics.vector.addPathNodes
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.withContext
import org.json.JSONArray
import org.json.JSONObject
import org.json.JSONTokener
import uniffi.tinker_ffi.checkFileName
import uniffi.tinker_ffi.filesWithFolders
import uniffi.tinker_ffi.rawPhotoExtensions
import java.io.ByteArrayOutputStream
import java.text.DateFormat
import java.util.Date

/**
 * Stored files (FilesView.swift; the desktop's /files): the files apps and the
 * model keep in the library, in folders like on a disk. Browse the folders (a tree
 * beside the list on a wide screen), search them all, add files or a whole folder
 * from the device, make, rename, move and delete folders and files, open one, share
 * it, attach it to the next message, turn a HEIC picture into a JPG, edit its name,
 * description and tags.
 */
data class StoredFile(
    val id: Int, val name: String, val mime: String, val kind: String, val size: Long,
    val created: Long, val source: String, val description: String, val tags: List<String>,
    /** The folder it is in; null is the root. */
    val folderId: Int? = null,
) {
    fun detail(context: Context): String = listOfNotNull(
        kind, Formatter.formatShortFileSize(context, size),
        DateFormat.getDateInstance(DateFormat.MEDIUM).format(Date(created * 1000)),
        source.ifEmpty { null }, tags.takeIf { it.isNotEmpty() }?.joinToString(" ") { "#$it" },
    ).joinToString(" · ")

    val isHeic get() = name.substringAfterLast('.', "").lowercase() in setOf("heic", "heif")

    companion object {
        fun from(o: JSONObject): StoredFile? {
            if (!o.has("id")) return null
            val mime = o.optString("mime")
            return StoredFile(
                o.optInt("id"), o.optString("name", "file"), mime, o.optString("kind").ifEmpty { mime }, o.optLong("size"),
                o.optLong("created_at"), o.optString("source"), o.optString("description"),
                o.optJSONArray("tags")?.let { a -> List(a.length()) { a.optString(it) } } ?: emptyList(),
                if (o.isNull("folder_id")) null else o.optInt("folder_id"),
            )
        }
    }
}

/** A folder of stored files (`vfolders`); folders nest. */
data class StoredFolder(val id: Int, val parent: Int?, val name: String) {
    companion object {
        fun from(o: JSONObject?): StoredFolder? {
            if (o == null || !o.has("id")) return null
            return StoredFolder(o.optInt("id"), if (o.isNull("parent_id")) null else o.optInt("parent_id"), o.optString("name", "folder"))
        }
    }
}

/** The folders directly inside `parent` (null: the root), by name. */
fun List<StoredFolder>.children(parent: Int?): List<StoredFolder> =
    filter { it.parent == parent }.sortedWith(compareBy(String.CASE_INSENSITIVE_ORDER) { it.name })

/** From the root down to the folder `id`. */
fun List<StoredFolder>.trail(id: Int?): List<StoredFolder> {
    val out = ArrayDeque<StoredFolder>()
    var next = id
    while (next != null && out.size < 64) {
        val f = firstOrNull { it.id == next } ?: break
        out.addFirst(f)
        next = f.parent
    }
    return out.toList()
}

/** `id` and everything below it. */
fun List<StoredFolder>.subtree(id: Int): Set<Int> {
    val out = mutableSetOf(id)
    val todo = mutableListOf(id)
    while (todo.isNotEmpty()) {
        val n = todo.removeAt(todo.lastIndex)
        for (c in this) if (c.parent == n && out.add(c.id)) todo.add(c.id)
    }
    return out
}

suspend fun ApiClient.updateFile(id: Int, name: String, description: String, tags: List<String>) {
    rpcJson("vfile_update", id, name, description, JSONArray(tags))
}

suspend fun ApiClient.folders(): List<StoredFolder> =
    (rpcJson("vfolders") as? JSONArray)?.let { a -> (0 until a.length()).mapNotNull { StoredFolder.from(a.optJSONObject(it)) } } ?: emptyList()

/** The files directly in a folder (null: the root). */
suspend fun ApiClient.files(folder: Int?): JSONArray = rpcJson("vfile_folder", folder) as? JSONArray ?: JSONArray()

/** One page of stored files; `next` is the offset of the following one. */
class FilePage(val files: JSONArray, val next: Int?)

/** One page of the files in a folder, or of the ones that fit `query`, by name. A server
 *  from before pages has only the whole list. */
suspend fun ApiClient.filePage(folder: Int?, query: String, offset: Int = 0, limit: Int = 200): FilePage {
    val asked = JSONObject().put("folder", folder ?: JSONObject.NULL).put("q", query).put("limit", limit).put("offset", offset)
    val page = runCatching { rpcJson("vfile_page", asked) as? JSONObject }.getOrNull()
    if (page != null) return FilePage(page.optJSONArray("files") ?: JSONArray(), page.optIntOrNull("next"))
    return FilePage(if (query.isEmpty()) files(folder) else fileList(query, "", "", 500), null)
}

/** The folder `name` in `parent`, and whether it is new. */
suspend fun ApiClient.createFolder(parent: Int?, name: String): Pair<StoredFolder, Boolean> {
    val pair = rpcJson("vfolder_create", parent, name) as? JSONArray
    val folder = StoredFolder.from(pair?.optJSONObject(0)) ?: throw ApiError.Server("Unexpected answer from the server.")
    return folder to pair!!.optBoolean(1, true)
}

/** The folder at `path` (names from `parent`, or the root), the folders on the way made when missing. */
suspend fun ApiClient.placeFolder(path: List<String>, parent: Int? = null): Int? {
    var folder = parent
    for (name in path) if (name.isNotEmpty()) folder = createFolder(folder, name).first.id
    return folder
}

suspend fun ApiClient.renameFolder(id: Int, name: String) { rpcJson("vfolder_rename", id, name) }
suspend fun ApiClient.moveFolder(id: Int, parent: Int?) { rpcJson("vfolder_move", id, parent) }
suspend fun ApiClient.deleteFolder(id: Int) { rpcJson("vfolder_delete", id) }
suspend fun ApiClient.moveFile(id: Int, folder: Int?) { rpcJson("vfile_move", id, folder) }

/** Stored files (one, or a list) as the tools show them: `folder`, the path of the folder
 *  each is in, in place of `folder_id`. */
suspend fun ApiClient.withFolders(files: Any): Any? {
    val all = rpcJson("vfolders") ?: JSONArray()
    val out = try {
        filesWithFolders(files.toString(), all.toString())
    } catch (e: uniffi.tinker_ffi.CoreException) {
        throw ApiError.Server(e.describe())
    }
    return JSONTokener(out).nextValue()
}

/** What the name dialog is asking for: a new folder, or another name for `folder`. */
private data class NameTask(val folder: StoredFolder?)

/** A file or folder being moved: where to is picked in the tree. */
private data class Moving(val file: StoredFile?, val folder: StoredFolder?) {
    val name get() = file?.name ?: folder?.name ?: ""
}

/** Most files one folder import stores, so a whole drive is not copied by mistake. */
private const val MAX_IMPORT = 5000

@Composable
fun FilesView(model: AppModel, dismiss: () -> Unit) {
    val context = LocalContext.current
    var folders by remember { mutableStateOf<List<StoredFolder>>(emptyList()) }
    var files by remember { mutableStateOf<List<StoredFile>?>(null) }
    var nextFiles by remember { mutableStateOf<Int?>(null) }
    var loadingMore by remember { mutableStateOf(false) }
    /** The folder shown; null is the root. */
    var current by remember { mutableStateOf<Int?>(null) }
    var query by remember { mutableStateOf("") }
    var revision by remember { mutableIntStateOf(0) }
    var editing by remember { mutableStateOf<StoredFile?>(null) }
    var deleting by remember { mutableStateOf<StoredFile?>(null) }
    var deletingFolder by remember { mutableStateOf<StoredFolder?>(null) }
    var naming by remember { mutableStateOf<NameTask?>(null) }
    var moving by remember { mutableStateOf<Moving?>(null) }
    var jumping by remember { mutableStateOf(false) }
    var addMenu by remember { mutableStateOf(false) }
    val searching = query.isNotBlank()
    val subfolders = if (searching) emptyList() else folders.children(current)
    val tree = model.wideScreen
    // The stage the next message goes from (Attach to Message): on a phone, the app open full screen or the New tab.
    val workbench = model.workbench
    val stage = if (model.wideScreen) workbench.selection
        else workbench.phoneApp?.let { Workbench.Destination.App(it) } ?: workbench.newDestination

    LaunchedEffect(query, revision, current) {
        delay(250)
        runCatching { model.call { it.folders() } }.getOrNull()?.let { all ->
            folders = all
            if (current != null && all.none { it.id == current }) current = null
        }
        val q = query.trim()
        val here = current
        runCatching { model.call { it.filePage(here, q) } }.getOrNull()?.let { page ->
            files = (0 until page.files.length()).mapNotNull { page.files.optJSONObject(it)?.let(StoredFile::from) }
            nextFiles = page.next
        } ?: run { if (files == null) files = emptyList() }
    }

    /** The last file came into view: the next page of them. */
    suspend fun moreFiles(after: StoredFile) {
        val offset = nextFiles
        if (after.id != files?.lastOrNull()?.id || offset == null || loadingMore) return
        loadingMore = true
        val q = query.trim()
        val here = current
        val page = runCatching { model.call { it.filePage(here, q, offset) } }.getOrNull()
        if (page != null && here == current && q == query.trim()) {
            val had = files.orEmpty().map { it.id }.toSet() // files move while you scroll: never one twice
            files = files.orEmpty() + (0 until page.files.length()).mapNotNull { page.files.optJSONObject(it)?.let(StoredFile::from) }.filter { it.id !in had }
            nextFiles = page.next
        }
        loadingMore = false
    }

    val add = rememberLauncherForActivityResult(ActivityResultContracts.OpenMultipleDocuments()) { uris ->
        if (uris.isNotEmpty()) model.launch {
            var added = 0
            val here = current
            val names = uris.map { displayName(context, it) ?: "file" }
            model.processingPictures(names.count(::isFittablePicture)) {
                for ((uri, name) in uris.zip(names)) {
                    try {
                        val data = withContext(Dispatchers.IO) { context.contentResolver.openInputStream(uri)?.use { it.readBytes() } }
                            ?: throw ApiError.Server(tr("Could not read it."))
                        if (isZip(name)) { unpackZip(model, name, data, here); continue }
                        // A camera raw photo is stored as the JPEG in it, and a picture over the limit smaller, not refused.
                        val (stored, bytes) = model.fitPicture(name, data)
                        val mime = if (stored == name) context.contentResolver.getType(uri) else "image/jpeg"
                        model.saveFile(stored, bytes, mime, "", emptyList(), "added by you", folderId = here)
                        added++
                    } catch (e: ApiError) {
                        model.show(tr("Could not add %@: %@", name, e.message))
                    }
                }
            }
            if (added > 0) model.show(if (added == 1) tr("Added 1 file.") else tr("Added %lld files.", added))
            revision++
        }
    }

    val importing = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocumentTree()) { uri ->
        if (uri != null) model.launch {
            importFolder(model, context, uri, current)
            revision++
        }
    }

    fun open(f: StoredFile, share: Boolean) = model.launch {
        model.perform(tr("Could not open it")) {
            val copy = model.tempCopy(f.id)
            if (share) shareFile(context, copy, f.mime.ifEmpty { null }) else openFile(context, copy, f.mime.ifEmpty { null })
        }
    }

    /** The file goes with the next message, as a chip above the message box. */
    fun attach(f: StoredFile, to: StageSession) = model.launch {
        to.attachStored(f)
        dismiss()
        // My apps (a tablet's overlay) covers the message box the chip is above; on a phone, the New tab has it.
        model.workbench.overlay = null
        if (!model.wideScreen && model.workbench.phoneApp == null) model.workbench.phoneTab = Workbench.PhoneTab.New
    }

    /** A HEIC picture becomes a JPG beside it (the desktop's *Convert to JPG*); the HEIC is replaced. */
    fun convert(f: StoredFile) = model.launch {
        model.perform(tr("Could not change it")) {
            val data = model.call { it.fileData(f.id) }
            val jpeg = withContext(Dispatchers.Default) {
                BitmapFactory.decodeByteArray(data, 0, data.size)?.let { b ->
                    ByteArrayOutputStream().also { b.compress(android.graphics.Bitmap.CompressFormat.JPEG, 90, it) }.toByteArray()
                }
            } ?: throw ApiError.Server(tr("Could not read the HEIC file."))
            val stem = f.name.substringBeforeLast('.')
            val saved = model.saveFile("$stem.jpg", jpeg, "image/jpeg", f.description, f.tags, f.source, folderId = f.folderId)
            model.call { it.deleteFile(f.id) }
            model.show(tr("Converted to %@", saved.optJSONObject("file")?.optString("name")?.ifEmpty { null } ?: "$stem.jpg"))
        }
        revision++
    }

    fun move(item: Moving, dest: Int?) = model.launch {
        model.perform(tr("Could not change it")) {
            item.file?.let { f -> model.call { it.moveFile(f.id, dest) } }
            item.folder?.let { f -> model.call { it.moveFolder(f.id, dest) } }
        }
        revision++
    }

    /** Where a file is, for search results: its folders from the root (null in the root). */
    fun path(folder: Int?): String? = folders.trail(folder).map { it.name }.ifEmpty { null }?.joinToString(" / ")

    val title = folders.firstOrNull { it.id == current }?.name ?: tr("Stored Files")
    CommandDialog(title, dismiss, actions = {
        folders.firstOrNull { it.id == current }?.let { up ->
            IconButton(onClick = { current = up.parent }) { Icon(Icons.AutoMirrored.Filled.ArrowBack, contentDescription = tr("Up")) }
        }
        if (!tree && folders.isNotEmpty()) {
            IconButton(onClick = { jumping = true }) { Icon(FolderIcon, contentDescription = tr("Folders")) }
        }
        Box {
            IconButton(onClick = { addMenu = true }) { Icon(Icons.Default.Add, contentDescription = tr("Add")) }
            DropdownMenu(addMenu, { addMenu = false }) {
                DropdownMenuItem(text = { Text(tr("Add files")) }, onClick = { addMenu = false; add.launch(arrayOf("*/*")) })
                DropdownMenuItem(text = { Text(tr("Import Folder…")) }, onClick = { addMenu = false; importing.launch(null) })
                DropdownMenuItem(text = { Text(tr("New Folder…")) }, onClick = { addMenu = false; naming = NameTask(null) })
            }
        }
    }) {
        // In a folder, Back goes up.
        BackHandler(enabled = current != null && !searching) { current = folders.firstOrNull { it.id == current }?.parent }
        Row(Modifier.fillMaxSize()) {
            if (tree) {
                FolderTree(folders, current, Modifier.width(220.dp).fillMaxHeight()) { current = it }
                VerticalDivider()
            }
            Column(Modifier.weight(1f).fillMaxHeight()) {
                OutlinedTextField(
                    query, { query = it }, Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 4.dp),
                    singleLine = true, placeholder = { Text(tr("Search files")) }, shape = RoundedCornerShape(12.dp),
                )
                Box(Modifier.fillMaxSize()) {
                    val list = files
                    when {
                        list == null -> {}
                        list.isEmpty() && subfolders.isEmpty() -> Text(
                            when {
                                searching -> tr("No files match “%@”.", query.trim())
                                current == null -> tr("No stored files. Files apps and the assistant save show up here; add some with Add files.")
                                else -> tr("This folder is empty")
                            },
                            Modifier.align(Alignment.Center).padding(32.dp), color = MaterialTheme.colorScheme.onSurfaceVariant,
                        )
                        else -> LazyColumn(Modifier.fillMaxSize()) {
                            items(subfolders, key = { "folder-${it.id}" }) { f ->
                                var menu by remember { mutableStateOf(false) }
                                ListItem(
                                    modifier = Modifier.clickable { current = f.id },
                                    leadingContent = { Icon(FolderIcon, contentDescription = null, tint = MaterialTheme.colorScheme.primary) },
                                    headlineContent = { Text(f.name, maxLines = 1, overflow = TextOverflow.Ellipsis) },
                                    trailingContent = {
                                        Box {
                                            IconButton(onClick = { menu = true }) { Icon(Icons.Default.MoreVert, contentDescription = tr("More")) }
                                            DropdownMenu(menu, { menu = false }) {
                                                DropdownMenuItem(text = { Text(tr("Open")) }, onClick = { menu = false; current = f.id })
                                                DropdownMenuItem(text = { Text(tr("Rename…")) }, onClick = { menu = false; naming = NameTask(f) })
                                                DropdownMenuItem(text = { Text(tr("Move to…")) }, onClick = { menu = false; moving = Moving(null, f) })
                                                DropdownMenuItem(text = { Text(tr("Delete"), color = MaterialTheme.colorScheme.error) }, onClick = { menu = false; deletingFolder = f })
                                            }
                                        }
                                    },
                                )
                                HorizontalDivider(Modifier.padding(horizontal = 16.dp))
                            }
                            items(list, key = { it.id }) { f ->
                                LaunchedEffect(f.id) { moreFiles(f) }
                                var menu by remember { mutableStateOf(false) }
                                ListItem(
                                    modifier = Modifier.clickable { open(f, share = false) },
                                    headlineContent = { Text(f.name, maxLines = 1, overflow = TextOverflow.Ellipsis) },
                                    supportingContent = {
                                        Column {
                                            Text(f.detail(context), maxLines = 2, overflow = TextOverflow.Ellipsis)
                                            if (searching) path(f.folderId)?.let { Text(it, maxLines = 1, overflow = TextOverflow.Ellipsis) }
                                            if (f.description.isNotEmpty()) Text(f.description, maxLines = 2, overflow = TextOverflow.Ellipsis)
                                        }
                                    },
                                    trailingContent = {
                                        Box {
                                            IconButton(onClick = { menu = true }) { Icon(Icons.Default.MoreVert, contentDescription = tr("More")) }
                                            DropdownMenu(menu, { menu = false }) {
                                                DropdownMenuItem(text = { Text(tr("Open")) }, onClick = { menu = false; open(f, share = false) })
                                                stage?.let { s ->
                                                    DropdownMenuItem(text = { Text(tr("Attach to Message")) }, onClick = { menu = false; attach(f, model.session(s)) })
                                                }
                                                if (f.isHeic) DropdownMenuItem(text = { Text(tr("Convert to JPG")) }, onClick = { menu = false; convert(f) })
                                                DropdownMenuItem(text = { Text(tr("Share…")) }, onClick = { menu = false; open(f, share = true) })
                                                DropdownMenuItem(text = { Text(tr("Edit…")) }, onClick = { menu = false; editing = f })
                                                DropdownMenuItem(text = { Text(tr("Move to…")) }, onClick = { menu = false; moving = Moving(f, null) })
                                                DropdownMenuItem(text = { Text(tr("Delete"), color = MaterialTheme.colorScheme.error) }, onClick = { menu = false; deleting = f })
                                            }
                                        }
                                    },
                                )
                                HorizontalDivider(Modifier.padding(horizontal = 16.dp))
                            }
                        }
                    }
                    // Pictures being made fit to store (a large photo takes a while): the fire over the list, as on the desktop.
                    model.processing?.let { FireVeil(it) }
                }
            }
        }
    }

    editing?.let { f -> FileEditor(f, { editing = null }) { name, description, tags ->
        editing = null
        model.launch {
            model.perform(tr("Could not change it")) { model.call { it.updateFile(f.id, name, description, tags) } }
            revision++
        }
    } }

    deleting?.let { f ->
        AlertDialog(
            onDismissRequest = { deleting = null },
            title = { Text(tr("Delete “%@”?", f.name)) },
            text = { Text(tr("Apps that use it will not find it any more.")) },
            confirmButton = {
                TextButton(onClick = {
                    deleting = null
                    model.launch {
                        runCatching { model.call { it.deleteFile(f.id) } }
                        revision++
                    }
                }) { Text(tr("Delete"), color = MaterialTheme.colorScheme.error) }
            },
            dismissButton = { TextButton(onClick = { deleting = null }) { Text(tr("Cancel")) } },
        )
    }

    deletingFolder?.let { f ->
        AlertDialog(
            onDismissRequest = { deletingFolder = null },
            title = { Text(tr("Delete “%@” and everything in it?", f.name)) },
            text = { Text(tr("The folders and files in it are deleted too. Apps that use them will not find them any more.")) },
            confirmButton = {
                TextButton(onClick = {
                    deletingFolder = null
                    model.launch {
                        model.perform(tr("Could not change it")) {
                            model.call { it.deleteFolder(f.id) }
                            if ((current ?: -1) in folders.subtree(f.id)) current = f.parent
                        }
                        revision++
                    }
                }) { Text(tr("Delete"), color = MaterialTheme.colorScheme.error) }
            },
            dismissButton = { TextButton(onClick = { deletingFolder = null }) { Text(tr("Cancel")) } },
        )
    }

    naming?.let { task ->
        var name by remember(task) { mutableStateOf(task.folder?.name ?: "") }
        AlertDialog(
            onDismissRequest = { naming = null },
            title = { Text(if (task.folder == null) tr("New Folder") else tr("Rename")) },
            text = { OutlinedTextField(name, { name = it }, singleLine = true, label = { Text(tr("Name")) }) },
            confirmButton = {
                TextButton(onClick = {
                    val n = name.trim()
                    checkFileName(n)?.let { return@TextButton model.show(it) }
                    naming = null
                    model.launch {
                        model.perform(tr("Could not change it")) {
                            if (task.folder == null) {
                                val here = current
                                val (_, made) = model.call { it.createFolder(here, n) }
                                if (!made) model.show(tr("There is already a folder called %@ there.", n))
                            } else {
                                model.call { it.renameFolder(task.folder.id, n) }
                            }
                        }
                        revision++
                    }
                }) { Text(if (task.folder == null) tr("Create") else tr("Rename")) }
            },
            dismissButton = { TextButton(onClick = { naming = null }) { Text(tr("Cancel")) } },
        )
    }

    moving?.let { item ->
        // A folder cannot go into itself or what is inside it.
        val excluded = item.folder?.let { folders.subtree(it.id) } ?: emptySet()
        var dest by remember(item) { mutableStateOf(current) }
        AlertDialog(
            onDismissRequest = { moving = null },
            title = { Text(tr("Move “%@”", item.name)) },
            text = { FolderTree(folders, dest, Modifier.fillMaxWidth().heightIn(max = 360.dp), excluded) { dest = it } },
            confirmButton = { TextButton(onClick = { moving = null; move(item, dest) }) { Text(tr("Move Here")) } },
            dismissButton = { TextButton(onClick = { moving = null }) { Text(tr("Cancel")) } },
        )
    }

    if (jumping) {
        AlertDialog(
            onDismissRequest = { jumping = false },
            title = { Text(tr("Folders")) },
            text = { FolderTree(folders, current, Modifier.fillMaxWidth().heightIn(max = 420.dp)) { current = it; jumping = false } },
            confirmButton = {},
            dismissButton = { TextButton(onClick = { jumping = false }) { Text(tr("Cancel")) } },
        )
    }
}

/** A folder from the device, with its subfolders, stored as a folder of the same name in `parent`. */
private suspend fun importFolder(model: AppModel, context: Context, tree: Uri, parent: Int?) {
    var count = 0
    var failed = 0
    // "Processing images…" from the first picture on, as pictures are made fit to store.
    val before = model.processing
    val resolver = context.contentResolver
    /** A folder's entries: id, name, whether it is a folder (hidden ones left out). */
    fun entries(id: String): List<Triple<String, String, Boolean>> = runCatching {
        resolver.query(
            DocumentsContract.buildChildDocumentsUriUsingTree(tree, id),
            arrayOf(DocumentsContract.Document.COLUMN_DOCUMENT_ID, DocumentsContract.Document.COLUMN_DISPLAY_NAME,
                DocumentsContract.Document.COLUMN_MIME_TYPE), null, null, null,
        )?.use { c ->
            buildList {
                while (c.moveToNext()) {
                    val name = c.getString(1) ?: continue
                    if (name.startsWith(".")) continue
                    add(Triple(c.getString(0), name, c.getString(2) == DocumentsContract.Document.MIME_TYPE_DIR))
                }
            }
        } ?: emptyList()
    }.getOrDefault(emptyList())

    suspend fun walk(id: String, folder: Int) {
        for ((child, name, dir) in withContext(Dispatchers.IO) { entries(id) }.sortedBy { it.second }) {
            if (dir) {
                val sub = runCatching { model.call { it.createFolder(folder, name) }.first }.getOrNull()
                if (sub == null) failed++ else walk(child, sub.id)
            } else if (count < MAX_IMPORT) {
                try {
                    val uri = DocumentsContract.buildDocumentUriUsingTree(tree, child)
                    val data = withContext(Dispatchers.IO) { resolver.openInputStream(uri)?.use { it.readBytes() } }
                        ?: throw ApiError.Server(tr("Could not read it."))
                    if (isFittablePicture(name)) model.processing = tr("Processing images…")
                    val (stored, bytes) = model.fitPicture(name, data)
                    model.saveFile(stored, bytes, null, "", emptyList(), "added by you", folderId = folder)
                    count++
                } catch (e: ApiError) {
                    failed++
                } catch (e: java.io.IOException) {
                    failed++
                }
            }
        }
    }

    try {
        val root = DocumentsContract.getTreeDocumentId(tree)
        val name = runCatching { model.folders.placeOf(tree) }.getOrNull()?.ifEmpty { null } ?: root.substringAfterLast(':').substringAfterLast('/')
        val top = model.call { it.createFolder(parent, name) }.first
        walk(root, top.id)
    } catch (e: ApiError) {
        model.show(e.message ?: "")
    } finally {
        model.processing = before
    }
    if (count > 0) model.show(if (count == 1) tr("Added 1 file.") else tr("Added %lld files.", count))
    if (failed > 0) model.show(tr("%lld files could not be added.", failed))
}

/** The types a person may add themselves (the store's `UPLOAD_EXTENSIONS`): what else is in a zip stays out.
 *  Camera raw photos count too: they are stored as the JPEG in them (`fitPicture`). */
private val UPLOAD_EXTENSIONS by lazy {
    setOf("png", "jpg", "jpeg", "gif", "webp", "bmp", "svg", "tif", "tiff", "ico", "heic", "avif", "txt",
        "md", "csv", "xls", "xlsx", "xlsm") + rawPhotoExtensions().map { it.lowercase() }
}

/** Most bytes one zip unpacks to, so a small zip cannot fill the library. */
private const val MAX_UNZIPPED = 4L shl 30

fun isZip(name: String) = name.lowercase().endsWith(".zip")

/** A zip picked in /files or attached to the message box (the desktop's `vfile_drop_zip`): what is in
 *  it is stored, with its subfolders, in a folder named after it in `parent`. Hidden entries
 *  (".git", "__MACOSX") are left out, and so are types a person may not add; when everything is in
 *  one folder, that folder's contents go straight into the new one. Says how it went. */
suspend fun unpackZip(model: AppModel, name: String, data: ByteArray, parent: Int?) {
    class Entry(val path: List<String>, val dir: Boolean, val data: ByteArray?)
    val hidden = { p: List<String> -> p.any { it.startsWith(".") || it == "__MACOSX" } }
    val entries = try {
        withContext(Dispatchers.IO) {
            val out = mutableListOf<Entry>()
            var total = 0L
            java.util.zip.ZipInputStream(data.inputStream()).use { zip ->
                while (true) {
                    val e = zip.nextEntry ?: break
                    // Nothing outside the folder: no "..", no absolute paths.
                    val path = e.name.replace('\\', '/').split('/').filter { it.isNotEmpty() && it != "." }
                    if (path.isEmpty() || ".." in path || hidden(path)) continue
                    val keep = e.isDirectory || path.last().substringAfterLast('.', "").lowercase() in UPLOAD_EXTENSIONS
                    val bytes = if (!e.isDirectory && keep) zip.readBytes().also { total += it.size } else null
                    if (total > MAX_UNZIPPED) return@withContext null
                    out += Entry(path, e.isDirectory, bytes)
                }
            }
            out
        } ?: return model.show(tr("The zip unpacks to too much."))
    } catch (e: java.io.IOException) {
        return model.show(tr("This is not a zip file, or it is damaged."))
    }
    var list = entries.toList()
    val first = list.firstOrNull()?.path?.first()
    if (first != null && list.all { (it.path.size > 1 || it.dir) && it.path.first() == first }) {
        list = list.map { Entry(it.path.drop(1), it.dir, it.data) }.filter { it.path.isNotEmpty() }
    }
    val stem = name.substringAfterLast('/').substringBeforeLast('.').trim().ifEmpty { tr("Unzipped") }
    var added = 0
    var skipped = 0
    var failed = 0
    try {
        val top = model.call { it.createFolder(parent, stem) }.first.id
        val folders = mutableMapOf<List<String>, Int>(emptyList<String>() to top)
        suspend fun folderOf(dirs: List<String>): Int {
            for (n in 1..dirs.size) {
                val key = dirs.take(n)
                if (key !in folders) folders[key] = model.call { it.createFolder(folders[dirs.take(n - 1)], dirs[n - 1]) }.first.id
            }
            return folders[dirs]!!
        }
        model.processingPictures(list.count { !it.dir && it.data != null && isFittablePicture(it.path.last()) }) {
            for (e in list) {
                if (e.dir) { folderOf(e.path); continue }
                val bytes = e.data
                if (bytes == null || added >= MAX_IMPORT) { skipped++; continue }
                try {
                    val (stored, data) = model.fitPicture(e.path.last(), bytes)
                    model.saveFile(stored, data, null, "", emptyList(), "added by you", folderId = folderOf(e.path.dropLast(1)))
                    added++
                } catch (x: ApiError) {
                    failed++
                }
            }
        }
    } catch (e: ApiError) {
        return model.show(e.message ?: "")
    }
    model.show(
        listOfNotNull(
            tr("Unpacked “%@” into the folder “%@” in your files.", name, stem),
            if (added == 1) tr("Added 1 file.") else tr("Added %lld files.", added),
            if (skipped > 0) tr("%lld left out (only images, text and Excel files can be added).", skipped) else null,
            if (failed > 0) tr("%lld files could not be added.", failed) else null,
        ).joinToString(" "),
    )
}

/** The folders as a tree, with the root first: pick one (beside the list on a wide screen,
 *  the jump and move dialogs elsewhere). Folders in `excluded` cannot be picked. */
@Composable
private fun FolderTree(
    folders: List<StoredFolder>, selection: Int?, modifier: Modifier = Modifier,
    excluded: Set<Int> = emptySet(), select: (Int?) -> Unit,
) {
    // The folders on the way to the one shown are open.
    var expanded by remember { mutableStateOf(folders.trail(selection).dropLast(1).map { it.id }.toSet()) }
    LaunchedEffect(selection, folders) { expanded = expanded + folders.trail(selection).dropLast(1).map { it.id } }
    val rows = buildList {
        fun add(parent: Int?, depth: Int) {
            for (f in folders.children(parent)) {
                add(f to depth)
                if (f.id in expanded) add(f.id, depth + 1)
            }
        }
        add(null, 0)
    }
    val picked = MaterialTheme.colorScheme.primary.copy(alpha = 0.15f)
    LazyColumn(modifier) {
        item(key = "root") {
            Row(
                Modifier.fillMaxWidth().background(if (selection == null) picked else androidx.compose.ui.graphics.Color.Transparent)
                    .clickable { select(null) }.padding(horizontal = 12.dp, vertical = 10.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Icon(FolderIcon, contentDescription = null, Modifier.size(20.dp), tint = MaterialTheme.colorScheme.primary)
                Text(tr("Stored Files"), Modifier.padding(start = 10.dp), maxLines = 1, overflow = TextOverflow.Ellipsis)
            }
        }
        items(rows, key = { it.first.id }) { (f, depth) ->
            val enabled = f.id !in excluded
            val kids = folders.any { it.parent == f.id }
            Row(
                Modifier.fillMaxWidth().background(if (selection == f.id) picked else androidx.compose.ui.graphics.Color.Transparent)
                    .clickable(enabled = enabled) { select(f.id) }.padding(start = (12 + depth * 16).dp, end = 12.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                if (kids) {
                    IconButton(onClick = { expanded = if (f.id in expanded) expanded - f.id else expanded + f.id }, Modifier.size(32.dp)) {
                        Icon(
                            if (f.id in expanded) Icons.Default.KeyboardArrowDown else Icons.AutoMirrored.Filled.KeyboardArrowRight,
                            contentDescription = null, Modifier.size(18.dp),
                        )
                    }
                } else {
                    Spacer(Modifier.size(32.dp))
                }
                Icon(FolderIcon, contentDescription = null, Modifier.size(20.dp),
                    tint = if (enabled) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.onSurfaceVariant)
                Text(
                    f.name, Modifier.padding(start = 10.dp, top = 8.dp, bottom = 8.dp), maxLines = 1, overflow = TextOverflow.Ellipsis,
                    color = if (enabled) MaterialTheme.colorScheme.onSurface else MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
        }
    }
}

/** Material's folder icon (not in the core icon set). */
private val FolderIcon: ImageVector by lazy {
    ImageVector.Builder("Folder", 24.dp, 24.dp, 24f, 24f).addPath(
        addPathNodes("M10,4H4c-1.1,0 -1.99,0.9 -1.99,2L2,18c0,1.1 0.9,2 2,2h16c1.1,0 2,-0.9 2,-2V8c0,-1.1 -0.9,-2 -2,-2h-8l-2,-2z"),
        fill = SolidColor(androidx.compose.ui.graphics.Color.Black),
    ).build()
}

/** A file's name, description and tags. */
@Composable
private fun FileEditor(file: StoredFile, dismiss: () -> Unit, save: (String, String, List<String>) -> Unit) {
    val context = LocalContext.current
    var name by remember { mutableStateOf(file.name) }
    var description by remember { mutableStateOf(file.description) }
    var tags by remember { mutableStateOf(file.tags.joinToString(", ")) }
    AlertDialog(
        onDismissRequest = dismiss,
        title = { Text(tr("Edit File")) },
        text = {
            Column {
                OutlinedTextField(name, { name = it }, Modifier.fillMaxWidth(), singleLine = true, label = { Text(tr("Name")) })
                OutlinedTextField(description, { description = it }, Modifier.fillMaxWidth().padding(top = 8.dp), label = { Text(tr("Description")) }, maxLines = 5)
                OutlinedTextField(tags, { tags = it }, Modifier.fillMaxWidth().padding(top = 8.dp), singleLine = true, label = { Text(tr("Tags, separated by commas")) })
                Text(
                    tr("%@ · %@. The file itself does not change.", file.mime, Formatter.formatShortFileSize(context, file.size)),
                    Modifier.padding(top = 8.dp), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
        },
        confirmButton = {
            TextButton(enabled = name.isNotBlank() && (name.trim() == file.name || checkFileName(name.trim()) == null), onClick = {
                save(name.trim(), description, tags.split(",").map { it.trim() }.filter { it.isNotEmpty() })
            }) { Text(tr("Save")) }
        },
        dismissButton = { TextButton(onClick = dismiss) { Text(tr("Cancel")) } },
    )
}

/** What the picker calls a document. */
fun displayName(context: Context, uri: Uri): String? = runCatching {
    context.contentResolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)?.use { c ->
        if (c.moveToFirst()) c.getString(0) else null
    }
}.getOrNull()

/** How many files and folders are stored (Settings > Files, the desktop's `count_files`). */
data class FileCount(val files: Int, val folders: Int)

/** Every stored file's id, and every folder. */
private suspend fun ApiClient.allFiles(): Pair<List<Int>, List<StoredFolder>> {
    val folders = folders()
    val ids = mutableListOf<Int>()
    for (folder in listOf<Int?>(null) + folders.map { it.id }) {
        val a = files(folder)
        for (i in 0 until a.length()) a.optJSONObject(i)?.optInt("id")?.let(ids::add)
    }
    return ids to folders
}

suspend fun ApiClient.countFiles(): FileCount = allFiles().let { (ids, folders) -> FileCount(ids.size, folders.size) }

/** Delete every stored file and folder, for good (the desktop's `clear_files`). Says what is left
 *  (nothing, unless a deletion failed part way). */
suspend fun ApiClient.clearFiles(): FileCount {
    val (_, folders) = allFiles()
    // A top folder takes its subfolders and their files with it.
    for (f in folders.filter { it.parent == null }) deleteFolder(f.id)
    val root = files(null)
    for (i in 0 until root.length()) root.optJSONObject(i)?.optInt("id")?.let { deleteFile(it) }
    return countFiles()
}
