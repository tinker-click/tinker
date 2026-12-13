package com.gepsoft.tinker

import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.text.format.Formatter
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Check
import androidx.compose.material.icons.filled.Share
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Checkbox
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.ListItem
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.RadioButton
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Surface
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TopAppBar
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import org.json.JSONObject
import uniffi.tinker_ffi.CoreException
import uniffi.tinker_ffi.PublishPicture
import uniffi.tinker_ffi.ReadyPicture
import uniffi.tinker_ffi.publishBuildPage
import uniffi.tinker_ffi.publishHandleFrom
import uniffi.tinker_ffi.publishNamedFiles
import uniffi.tinker_ffi.publishOffers
import uniffi.tinker_ffi.publishPageKey
import uniffi.tinker_ffi.publishPageTitle
import uniffi.tinker_ffi.publishPicturePreview
import uniffi.tinker_ffi.publishPreparePage
import uniffi.tinker_ffi.publishNamesFiles
import uniffi.tinker_ffi.publishReadsFiles
import uniffi.tinker_ffi.publishSlug
import uniffi.tinker_ffi.sharedManifest
import uniffi.tinker_ffi.shownPictures
import uniffi.tinker_ffi.shownRecordKey
import java.io.ByteArrayOutputStream
import java.io.IOException
import java.net.HttpURLConnection
import java.net.URL

// The Share menu of a saved app and the screens behind it, as the desktop's (Sharing.swift):
// make it public in Discover (choosing its gallery category), publish it as a web page at
// tinker.click/<handle>/<name>, the list of what you have published, and sending an app to
// someone on the server with the inbox of what people sent you. All of it needs a server;
// the pages are built by `tinker_core::publish` (`publish*` in the ffi).

/** What the Share menu opened. */
sealed interface SharingSheet {
    data class MakePublic(val app: AppSummary) : SharingSheet
    data class Publish(val app: AppSummary) : SharingSheet
    /** `share`: "Share its data too" starts ticked (from Who has its data…). */
    data class Send(val app: AppSummary, val share: Boolean = false) : SharingSheet
    data class People(val app: AppSummary) : SharingSheet
    data class Email(val app: AppSummary) : SharingSheet
    data object Published : SharingSheet
    data object Inbox : SharingSheet
}

// MARK: the menu

/** Share this app: as a file, with the other people on the server, on the web, to a person.
 *  `close` closes the menu. */
@Composable
fun ShareMenuItems(model: AppModel, app: AppSummary, close: () -> Unit) {
    val workbench = model.workbench
    val context = LocalContext.current
    fun open(sheet: SharingSheet) { close(); workbench.sharing = sheet }
    DropdownMenuItem(text = { Text(tr("Share as a file…")) }, onClick = { close(); share(context, model, app) })
    DropdownMenuItem(text = { Text(tr("Send by email…")) }, onClick = { open(SharingSheet.Email(app)) })
    if (!model.onDevice) {
        HorizontalDivider()
        if (app.isPublic) {
            DropdownMenuItem(text = { Text(tr("Make private…")) }, onClick = { close(); workbench.publishing = app })
        } else if (model.role.createsApps) {
            DropdownMenuItem(text = { Text(tr("Make public…")) }, onClick = { open(SharingSheet.MakePublic(app)) })
        }
        DropdownMenuItem(text = { Text(tr("Publish as a web page…")) }, onClick = { open(SharingSheet.Publish(app)) })
        if (model.role.createsApps) {
            DropdownMenuItem(text = { Text(tr("Make this app interactive…")) }, onClick = { close(); askInteractive(model, app) })
        }
        DropdownMenuItem(text = { Text(tr("My published apps")) }, onClick = { open(SharingSheet.Published) })
        if (model.role.createsApps) {
            HorizontalDivider()
            DropdownMenuItem(text = { Text(tr("Send to…")) }, onClick = { open(SharingSheet.Send(app)) })
            DropdownMenuItem(text = { Text(tr("Who has its data…")) }, onClick = { open(SharingSheet.People(app)) })
            DropdownMenuItem(text = { Text(tr("Share this app with a group…")) }, onClick = { close(); workbench.groupSheet = GroupSheet.ShareApp(app) })
            DropdownMenuItem(text = { Text(tr("View Inbox")) }, onClick = { open(SharingSheet.Inbox) })
        }
    }
}

/** Open `app` on the stage with a request for shared data (a tinker-shared block) in its message
 *  box, for the owner to send as it is or change first: an app without one keeps its data on the
 *  device, so its published page takes nothing from visitors (the desktop's /app-make-interactive). */
fun askInteractive(model: AppModel, app: AppSummary) {
    val workbench = model.workbench
    workbench.sharing = null
    workbench.open(app.id)
    model.session(Workbench.Destination.App(app.id)).draft = tr(
        "Make this app interactive on the web: when I publish it, the people who open the page should see its data live and be able to send their own (sign-ups, answers, bookings, whatever fits this app). What only I should change stays mine. Use shared data (a tinker-shared block)."
    )
    model.show(tr("The request is in the message box: change it if you like, then send it."))
}

/** The Share sheets, attached with the library's (`LibraryChrome`). */
@Composable
fun SharingChrome(model: AppModel) {
    val workbench = model.workbench
    val close = { workbench.sharing = null }
    when (val sheet = workbench.sharing) {
        is SharingSheet.MakePublic -> MakePublicDialog(model, sheet.app, close)
        is SharingSheet.Publish -> PublishDialog(model, sheet.app, close)
        is SharingSheet.Send -> SendAppDialog(model, sheet.app, sheet.share, close)
        is SharingSheet.People -> PeopleDialog(model, sheet.app, close)
        is SharingSheet.Email -> EmailAppDialog(model, sheet.app, close)
        SharingSheet.Published -> PublishedAppsDialog(model, close)
        SharingSheet.Inbox -> InboxDialog(model, close)
        null -> {}
    }
}

/** A dialog the width of a form, with a title, the way out (`dismissLabel`) and perhaps a confirming action. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun SharingDialog(
    title: String, dismiss: () -> Unit, dismissLabel: String = tr("Done"),
    confirm: (@Composable () -> Unit)? = null, content: @Composable ColumnScope.() -> Unit,
) {
    Dialog(onDismissRequest = dismiss, properties = DialogProperties(usePlatformDefaultWidth = false)) {
        Surface(Modifier.widthIn(max = 640.dp).fillMaxWidth(0.96f).fillMaxSize(0.9f), shape = RoundedCornerShape(22.dp)) {
            BackHandler(onBack = dismiss)
            Scaffold(
                topBar = {
                    TopAppBar(
                        title = { Text(title, maxLines = 1, overflow = TextOverflow.Ellipsis) },
                        navigationIcon = { if (confirm != null) TextButton(onClick = dismiss) { Text(dismissLabel) } },
                        actions = { if (confirm != null) confirm() else TextButton(onClick = dismiss) { Text(dismissLabel) } },
                    )
                },
            ) { padding -> Column(Modifier.padding(padding).fillMaxSize(), content = content) }
        }
    }
}

@Composable
private fun Heading(text: String) {
    Text(
        text.uppercase(), Modifier.padding(start = 20.dp, end = 20.dp, top = 16.dp, bottom = 6.dp),
        style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant,
    )
}

@Composable
private fun Footer(text: String, error: Boolean = false) {
    Text(
        text, Modifier.padding(horizontal = 20.dp, vertical = 4.dp), style = MaterialTheme.typography.bodySmall,
        color = if (error) MaterialTheme.colorScheme.error else MaterialTheme.colorScheme.onSurfaceVariant,
    )
}

@Composable
internal fun ErrorText(text: String?) {
    if (text != null) Text(text, Modifier.padding(horizontal = 20.dp, vertical = 8.dp), color = MaterialTheme.colorScheme.error)
}

private fun openUrl(context: Context, url: String) {
    runCatching { context.startActivity(Intent(Intent.ACTION_VIEW, Uri.parse(url)).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)) }
}

private fun shareText(context: Context, text: String) {
    val send = Intent(Intent.ACTION_SEND).setType("text/plain").putExtra(Intent.EXTRA_TEXT, text)
    context.startActivity(Intent.createChooser(send, null).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
}

private fun copyText(context: Context, text: String) {
    (context.getSystemService(Context.CLIPBOARD_SERVICE) as ClipboardManager).setPrimaryClip(ClipData.newPlainText("Tinker", text))
}

private val Throwable.reason get() = (this as? CoreException)?.describe() ?: message ?: toString()

// MARK: making it public

/** The category picker of the desktop's confirm card: the app as the gallery will show it, and
 *  the category it goes under (picked before it can be made public). */
@Composable
private fun MakePublicDialog(model: AppModel, app: AppSummary, dismiss: () -> Unit) {
    var category by remember(app.id) { mutableStateOf(app.category) }
    // Off unless asked for: the requests that made the app are the owner's to share.
    var prompts by remember(app.id) { mutableStateOf(false) }
    // What the gallery says about it: its first request until the one it was given before arrives.
    var description by remember(app.id) { mutableStateOf(app.prompt.split(" → ").first().trim()) }
    androidx.compose.runtime.LaunchedEffect(app.id) {
        runCatching { model.call { it.appDescription(app.id) } }.getOrNull()?.takeIf { it.isNotEmpty() }?.let { description = it }
    }
    var working by remember(app.id) { mutableStateOf(false) }
    SharingDialog(
        tr("Make %@ public?", app.title), dismiss, tr("Cancel"),
        confirm = {
            TextButton(
                onClick = {
                    val chosen = category ?: return@TextButton
                    working = true
                    model.launch {
                        // The category first, so the app reaches the gallery already in it.
                        model.setCategory(app, chosen)
                        model.setPublic(app, true, prompts, description.take(500))
                        dismiss()
                    }
                },
                enabled = category != null && !working,
            ) { Text(tr("Make public")) }
        },
    ) {
        LazyColumn(Modifier.fillMaxSize()) {
            item {
                Heading(tr("In the gallery"))
                Row(Modifier.padding(horizontal = 20.dp), verticalAlignment = Alignment.CenterVertically) {
                    AppPicture(app.title, model.thumbs[app.id], Modifier.width(96.dp), corner = 8.dp)
                    Column(Modifier.padding(start = 12.dp)) {
                        Text(app.title, style = MaterialTheme.typography.titleMedium, maxLines = 2)
                        Text(
                            category?.let(Category::name) ?: tr("No category yet"), style = MaterialTheme.typography.bodySmall,
                            color = if (category == null) MaterialTheme.colorScheme.onSurfaceVariant else MaterialTheme.colorScheme.primary,
                        )
                    }
                }
                androidx.compose.material3.OutlinedTextField(
                    description, { description = it },
                    Modifier.fillMaxWidth().padding(horizontal = 20.dp, vertical = 8.dp),
                    label = { Text(tr("Description")) }, minLines = 2, maxLines = 6,
                )
                // A switch under the preview, as on the desktop's card.
                Row(
                    Modifier.fillMaxWidth().clickable { prompts = !prompts }.padding(horizontal = 20.dp, vertical = 6.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    androidx.compose.material3.Switch(prompts, { prompts = it })
                    Text(tr("Also make its prompts public"), Modifier.padding(start = 12.dp), style = MaterialTheme.typography.bodyMedium)
                }
                Footer(tr("Everyone signed in to this server can see it in Discover and open a copy of it. They cannot change yours. You can make it private again at any time."))
                Heading(tr("Pick a category"))
            }
            items(Category.byName) { id ->
                ListItem(
                    modifier = Modifier.clickable { category = id },
                    headlineContent = { Text(Category.name(id)) },
                    trailingContent = {
                        if (category == id) Icon(Icons.Default.Check, contentDescription = null, tint = MaterialTheme.colorScheme.primary)
                    },
                )
            }
        }
    }
}

// MARK: publishing as a web page

/** What the Publish card needs to know, and what it does. */
class PublishModel(val app: AppSummary, val model: AppModel) {
    /** Where a picture of the page comes from: a stored picture, one in a shared folder, one from the web. */
    sealed interface Source {
        data class File(val file: StoredFile) : Source
        data class Folder(val folder: String, val path: String) : Source
        data class Web(val url: String) : Source

        /** What the card calls it. */
        val label: String
            get() = when (this) {
                is File -> file.name
                is Folder -> "$folder/$path"
                is Web -> url
            }
    }

    class Picture(val source: Source, on: Boolean, size: Long?) {
        var on by mutableStateOf(on)
        var preview by mutableStateOf<ImageBitmap?>(null)
        /** Its size; a picture from the web has none until it is fetched (for its thumbnail). */
        var size by mutableStateOf(size)
    }

    sealed interface Stage {
        data object Loading : Stage
        data object Handle : Stage
        data object Page : Stage
        data class Done(val page: SitePage) : Stage
    }

    var stage by mutableStateOf<Stage>(Stage.Loading)
    var info by mutableStateOf<SiteInfo?>(null)
    var error by mutableStateOf<String?>(null)
    var busy by mutableStateOf(false)
    var handle by mutableStateOf("")
    var title by mutableStateOf(app.title)
    var slug by mutableStateOf(publishSlug(app.title))
    var pictures by mutableStateOf<List<Picture>>(emptyList())
    /** The app reads stored pictures without naming any: the person ticks the ones it needs. */
    var choosing by mutableStateOf(false)
    /** The server keeps pictures apart from the pages (`siteFilesMissing`); an older one gets them inside the page. */
    var keeps by mutableStateOf(false)
    /** Pictures this version of the app showed from shared folders or the web that an older server cannot carry. */
    var leftOut by mutableStateOf(0)
    private var html = ""
    /** Pictures from shared folders and the web, once read: the thumbnail and the publish both need them. */
    private val ready = mutableMapOf<Source, Pair<ByteArray, Long>>()

    /** What the app lets visitors send back (its `tinker-shared` block), when it has one. */
    class Shared(val collections: List<Collection> = emptyList(), val error: String? = null) {
        class Collection(val name: String, val write: String, val read: String, val perVisitor: Int)
    }

    var shared by mutableStateOf<Shared?>(null)
    /** The access code visitors need (empty for none) and whether they may send answers now. */
    var code by mutableStateOf("")
    var open by mutableStateOf(true)
    /** The app's lasting id, once it has one. */
    private var appTag by mutableStateOf<String?>(null)
    /** The access code of the page just published, to show with its address. */
    var publishedCode by mutableStateOf("")
    private var settingsFor: String? = null
    /** The owner changed the code or the switch since the page's settings were asked for. */
    var touched = false

    companion object {
        /** What the pictures of one page may add up to (the ffi checks again, on the cleaned files):
         *  inside the page, and on a server that keeps them apart from it. */
        const val PICTURE_LIMIT = 5L * 1024 * 1024
        const val KEPT_PICTURE_LIMIT = 50L * 1024 * 1024
        /** The most read from a shared folder or the web for one picture (the ffi refuses one over the server's limit). */
        private const val MAX_READ = 30L * 1024 * 1024
    }

    val existing: SitePage? get() = info?.pages?.firstOrNull { it.slug.lowercase() == slug.trim().lowercase() }
    val pictureLimit get() = if (keeps) KEPT_PICTURE_LIMIT else PICTURE_LIMIT
    val pictureBytes: Long get() = pictures.filter { it.on }.sumOf { it.size ?: 0 }
    val tooMany get() = pictureBytes > pictureLimit
    val slugOk: Boolean
        get() {
            val s = slug.trim()
            return s.length in 1..60 && s.all { it.code < 128 && (it.isLetterOrDigit() || it == '-' || it == '_') }
        }
    val badCode: Boolean get() = code.trim().let { it.isNotEmpty() && it.length !in 4..40 }
    /** The page's settings are kept when it is published again: when its name is typed they come
     *  from its space (this account's), unless the owner changed them meanwhile. */
    fun loadSettings() {
        val key = existing?.slug?.lowercase() ?: ""
        if (shared == null || settingsFor == key) return
        settingsFor = key
        touched = false
        code = ""
        open = true
        val space = existing?.gun ?: return
        model.launch {
            val got = runCatching { if (space.owner == DataHost.ownerPub(model)) DataHost.settings(model, space.uid) else null }.getOrNull()
            if (got == null || settingsFor != key || touched) return@launch
            code = got.optString("code")
            open = got.optBoolean("open", true)
        }
    }

    /** A code easy to read out in a class (no 0/O, 1/l). */
    fun suggestCode() {
        code = (1..6).map { "abcdefghjkmnpqrstuvwxyz23456789".random() }.joinToString("")
    }

    private fun readShared(json: String): Shared? {
        val o = runCatching { JSONObject(json) }.getOrNull() ?: return null
        val all = o.optJSONObject("collections") ?: JSONObject()
        val collections = all.keys().asSequence().sorted().map { name ->
            val c = all.optJSONObject(name) ?: JSONObject()
            Shared.Collection(name, c.optString("write"), c.optString("read"), c.optInt("perVisitor"))
        }.toList()
        return Shared(collections, o.optStringOrNull("error"))
    }

    suspend fun load() {
        try {
            html = model.load(app).html
            shared = sharedManifest(html)?.let(::readShared)
            appTag = runCatching { model.appTag(app.id, make = false) }.getOrNull()
            val info = model.call { it.siteInfo() }
            this.info = info
            handle = info.handleSuggestion ?: publishHandleFrom(model.user?.name ?: "", model.user?.email ?: "")
            stage = if (info.handle == null) Stage.Handle else Stage.Page
            // Whether the server keeps pictures apart from the pages: an older one answers 404.
            keeps = runCatching { model.call { it.siteFilesMissing(emptyList()) } }.getOrNull() != null
            loadPictures()
        } catch (e: Exception) {
            error = e.reason
        }
    }

    suspend fun claimHandle() {
        busy = true
        error = null
        try {
            model.call { it.setHandle(handle) }
            info = model.call { it.siteInfo() }
            stage = Stage.Page
        } catch (e: Exception) {
            error = e.reason
        } finally {
            busy = false
        }
    }

    /** The pictures the page needs, ticked: the stored ones the app's code names (by id or by name) and the ones this
     *  version of the app showed while it ran here (`ShownPictures`), stored ones and, when the
     *  server keeps pictures, ones from shared folders and the web; an older server cannot carry
     *  those, and the card says how many will be missing. Or, when the app reads stored files
     *  without either, all of them, unticked. */
    private suspend fun loadPictures() {
        val a = runCatching { model.call { it.fileList("", "image/", "", 500) } }.getOrNull()
        val all = a?.let { (0 until it.length()).mapNotNull { i -> it.optJSONObject(i)?.let(StoredFile::from) } }
            ?.filter { publishOffers(it.mime) } ?: emptyList()
        val named = publishNamedFiles(html).map { it.toInt() }.toSet()
        val sources = all.filter { it.id in named }.map<StoredFile, Source> { Source.File(it) }.toMutableList()
        // An app that finds its picture with files.list and picks it by name ('logo.jpg') names no id.
        val byName = publishNamesFiles(html, all.map { it.name })
        all.filterIndexed { i, f -> byName.getOrElse(i) { false } && f.id !in named }.forEach { sources += Source.File(it) }
        val record = runCatching { model.call { it.metaGet(shownRecordKey(app.id.toLong())) } }.getOrNull()
        var missing = 0
        for (s in shownPictures(record, html)) {
            val source: Source? = when (s.kind) {
                "file" -> (all.firstOrNull { it.id.toLong() == s.id }
                    ?: runCatching { model.call { it.fileInfo(s.id.toInt()) } }.getOrNull()?.let(StoredFile::from))
                    ?.takeIf { publishOffers(it.mime) }?.let { Source.File(it) }
                "folder" -> if (keeps) Source.Folder(s.folder, s.path) else null.also { missing++ }
                "web" -> if (keeps) Source.Web(s.url) else null.also { missing++ }
                else -> null
            }
            if (source != null && sources.none { it.same(source) }) sources += source
        }
        leftOut = missing
        var chosen = sources.map { Picture(it, true, knownSize(it)) }
        choosing = chosen.isEmpty() && publishReadsFiles(html)
        if (choosing) chosen = all.map { Picture(Source.File(it), false, it.size) }
        pictures = chosen
        for (p in chosen) {
            val data = runCatching { bytes(p.source).first }.getOrNull() ?: continue
            if (p.size == null) p.size = data.size.toLong()
            p.preview = runCatching { publishPicturePreview(data) }.getOrNull()?.let(::pictureFromDataUrl)
        }
    }

    /** The same picture: a stored one by its id. */
    private fun Source.same(other: Source) =
        if (this is Source.File && other is Source.File) file.id == other.file.id else this == other

    /** Its size when that is known without reading it. */
    private suspend fun knownSize(source: Source): Long? = when (source) {
        is Source.File -> source.file.size
        is Source.Folder -> model.folders.sizeOf(source.folder, source.path)
        is Source.Web -> null
    }

    /** A picture as the page carries it (Android has no HEIC conversion: a HEIC photo goes as it is),
     *  and when it was stored or last changed (seconds; 0 when unknown). */
    private suspend fun bytes(source: Source): Pair<ByteArray, Long> = when (source) {
        is Source.File -> model.call { it.fileData(source.file.id) } to source.file.created
        is Source.Folder -> ready.getOrPut(source) { model.folders.readWhole(source.folder, source.path, MAX_READ) }
        is Source.Web -> ready[source] ?: (fetchPicture(source.url) to 0L).also { ready[source] = it }
    }

    /** A picture from the web, as the app got it: a plain GET, within `MAX_READ`. */
    private suspend fun fetchPicture(url: String): ByteArray = withContext(Dispatchers.IO) {
        fun failed(why: String): Nothing = throw ApiError.Server("“$url”: $why.")
        val conn = runCatching { URL(url).openConnection() as HttpURLConnection }.getOrElse { failed(it.message ?: "bad address") }
        try {
            conn.connectTimeout = 30_000
            conn.readTimeout = 30_000
            val code = conn.responseCode
            if (code !in 200..299) failed("the web answered $code")
            if (conn.contentLengthLong > MAX_READ) failed("it is too large")
            conn.inputStream.use { input ->
                val out = ByteArrayOutputStream()
                val buf = ByteArray(64 * 1024)
                while (true) {
                    val n = input.read(buf)
                    if (n < 0) break
                    out.write(buf, 0, n)
                    if (out.size() > MAX_READ) failed("it is too large")
                }
                out.toByteArray()
            }
        } catch (e: IOException) {
            failed(e.message ?: "no response")
        } finally {
            conn.disconnect()
        }
    }

    /** The ticked pictures, made ready as the page carries them. */
    private suspend fun readyPictures(): List<ReadyPicture> = pictures.filter { it.on }.map { p ->
        val (data, time) = bytes(p.source)
        when (val s = p.source) {
            is Source.File -> ReadyPicture("file", s.file.id.toLong(), s.file.name, time, "", "", 0, "", data)
            is Source.Folder -> ReadyPicture("folder", 0, "", 0, s.folder, s.path, time, "", data)
            is Source.Web -> ReadyPicture("web", 0, "", 0, "", "", 0, s.url, data)
        }
    }

    /** The page to send and the pictures it lists by hash: a server that keeps pictures is sent
     *  the ones it does not have yet; an older one gets the stored pictures inside the page. */
    private suspend fun pageFor(c: ApiClient): Pair<String, List<String>> {
        val chosen = readyPictures()
        if (keeps) {
            val prepared = publishPreparePage(html, chosen)
            val missing = c.siteFilesMissing(prepared.files)
            if (missing != null) {
                for (u in prepared.uploads) if (u.sha256 in missing) c.putSiteFile(u.sha256, u.data)
                return prepared.html to prepared.files
            }
        }
        // An older server: pictures from shared folders or the web cannot go.
        chosen.firstOrNull { it.kind != "file" }?.let { p ->
            val label = if (p.kind == "web") p.url else "${p.folder}/${p.path}"
            throw ApiError.Server(tr("“%@”: this server cannot carry pictures from shared folders or the web. Untick it.", label))
        }
        return publishBuildPage(html, chosen.map { PublishPicture(it.id, it.name, it.createdAt, it.data) }) to emptyList()
    }

    suspend fun publish() {
        busy = true
        error = null
        try {
            val name = slug.trim()
            val shown = publishPageTitle(title, app.title)
            val tag = runCatching { model.appTag(app.id, make = true) }.getOrNull()
            val sentCode = if (shared == null) null else code.trim()
            val sentOpen = if (shared == null) null else open
            // Shared data on GUN, when the server keeps it there: the server pins the space under
            // this account's key, then the page's rules go into it from here (DataHost.kt).
            val collections = sharedManifest(html)?.let { runCatching { org.json.JSONObject(it).optJSONObject("collections") }.getOrNull() }
            val gunOwner = if (shared != null && collections != null && tag != null && model.gunRelay != null) DataHost.ownerPub(model) else null
            val done = model.call { c ->
                val (page, files) = pageFor(c)
                val published = c.publish(name, shown, page, tag, gunOwner, files)
                // So My published apps can open the app a page came from, and the app finds its page's shared data.
                runCatching { c.setMeta(publishPageKey(name), "${app.id}") }
                runCatching { c.setMeta(appPageKey(app.id), published.slug) }
                if (gunOwner != null) runCatching { c.setMeta(gunPageKey(published.slug), "$gunOwner/$tag") }
                else runCatching { c.metaDelete(gunPageKey(published.slug)) }
                published
            }
            if (gunOwner != null && tag != null && collections != null) {
                DataHost.publish(model, tag, collections, sentOpen != false, sentCode ?: "")
            }
            publishedCode = sentCode ?: ""
            if (tag != null) appTag = tag
            info = runCatching { model.call { it.siteInfo() } }.getOrNull()
            stage = Stage.Done(done)
        } catch (e: Exception) {
            error = e.reason
        } finally {
            busy = false
        }
    }

    /** Take the page down. Answers whether it went (the card then closes, as the desktop's does). */
    suspend fun unpublish(deleteData: Boolean = false): Boolean {
        val page = existing ?: return false
        busy = true
        return try {
            model.call { it.unpublish(page.slug, deleteData) }
            model.forgetPage(page.slug, app.id)
            model.show(tr("The page is no longer published."))
            true
        } catch (e: Exception) {
            error = e.reason
            false
        } finally {
            busy = false
        }
    }
}

/** A page is down: the library forgets it and, when the app's last page was this one, that too. */
private suspend fun AppModel.forgetPage(slug: String, app: Int?) {
    runCatching { call { it.metaDelete(publishPageKey(slug)) } }
    runCatching { call { it.metaDelete(gunPageKey(slug)) } }
    if (app == null) return
    val last = runCatching { call { it.metaGet(appPageKey(app)) } }.getOrNull() ?: return
    if (last.equals(slug, ignoreCase = true)) runCatching { call { it.metaDelete(appPageKey(app)) } }
}

@Composable
private fun PublishDialog(model: AppModel, app: AppSummary, dismiss: () -> Unit) {
    val publisher = remember(app.id) { PublishModel(app, model) }
    LaunchedEffect(app.id) { publisher.load() }
    SharingDialog(tr("Publish “%@” on the web", app.title), dismiss, tr("Close")) {
        Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(bottom = 24.dp)) {
            when (val stage = publisher.stage) {
                PublishModel.Stage.Loading ->
                    if (publisher.error != null) ErrorText(publisher.error)
                    else Box(Modifier.fillMaxWidth().padding(32.dp), Alignment.Center) { CircularProgressIndicator() }
                PublishModel.Stage.Handle -> HandleSection(publisher)
                PublishModel.Stage.Page -> PageSections(publisher, dismiss)
                is PublishModel.Stage.Done -> DoneSection(stage.page, publisher.publishedCode)
            }
        }
    }
}

private fun PublishModel.site() = (info?.site ?: "").replace("https://", "").replace("http://", "")

/** First time: the name your pages live under. */
@Composable
private fun HandleSection(publisher: PublishModel) {
    Heading(tr("Choose your name on the web"))
    OutlinedTextField(
        publisher.handle, { publisher.handle = it }, Modifier.fillMaxWidth().padding(horizontal = 20.dp), singleLine = true,
        placeholder = { Text(tr("your-name")) },
        keyboardOptions = KeyboardOptions(capitalization = KeyboardCapitalization.None, autoCorrectEnabled = false),
    )
    Footer("${publisher.site()}/${publisher.handle.trim().lowercase()}/")
    Footer(tr("Your pages will live under this name. Pick one you are happy to keep: it cannot be changed while you have pages published."))
    ErrorText(publisher.error)
    val scope = rememberCoroutineScope()
    TextButton(
        onClick = { scope.launch { publisher.claimHandle() } },
        enabled = !publisher.busy && publisher.handle.isNotBlank(), modifier = Modifier.padding(horizontal = 12.dp),
    ) { Text(tr("Continue")) }
}

@Composable
private fun PageSections(publisher: PublishModel, dismiss: () -> Unit) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    var asking by remember { mutableStateOf(false) }
    LaunchedEffect(publisher.slug, publisher.info) { publisher.loadSettings() }
    Heading(tr("Page title (shown in the browser tab)"))
    OutlinedTextField(
        publisher.title, { publisher.title = it }, Modifier.fillMaxWidth().padding(horizontal = 20.dp), singleLine = true,
        placeholder = { Text(tr("Page title")) },
    )
    Footer(tr("Anyone on the internet will be able to open this page, without signing in. It is a snapshot of the app as it is now: publish again to update it."))
    Heading(tr("Page name"))
    OutlinedTextField(
        publisher.slug, { publisher.slug = it }, Modifier.fillMaxWidth().padding(horizontal = 20.dp), singleLine = true,
        placeholder = { Text(tr("Page name")) },
        prefix = { Text("${publisher.site()}/${publisher.info?.handle ?: ""}/", color = MaterialTheme.colorScheme.onSurfaceVariant) },
        keyboardOptions = KeyboardOptions(capitalization = KeyboardCapitalization.None, autoCorrectEnabled = false),
    )
    when {
        !publisher.slugOk -> Footer(tr("Use letters, digits, hyphens and underscores only (up to 60)."), error = true)
        publisher.existing != null -> Footer(tr("A page with this name is already published. Publishing replaces it."))
    }
    if (publisher.pictures.isEmpty() && publisher.leftOut > 0) Heading(tr("Pictures"))
    if (publisher.pictures.isNotEmpty()) {
        Heading(tr("Pictures"))
        for (p in publisher.pictures) {
            ListItem(
                modifier = Modifier.clickable { p.on = !p.on },
                leadingContent = {
                    val image = p.preview
                    Box(Modifier.size(44.dp).clip(RoundedCornerShape(6.dp))) {
                        if (image != null) androidx.compose.foundation.Image(image, null, Modifier.fillMaxSize(), contentScale = ContentScale.Crop)
                        else Surface(Modifier.fillMaxSize(), color = MaterialTheme.colorScheme.surfaceVariant) {}
                    }
                },
                headlineContent = { Text(p.source.label, maxLines = 1, overflow = TextOverflow.Ellipsis) },
                supportingContent = { Text(p.size?.let { Formatter.formatShortFileSize(context, it) } ?: tr("from the web")) },
                trailingContent = { Checkbox(p.on, { p.on = it }) },
            )
        }
        Footer(
            if (publisher.choosing) tr("This app reads stored pictures, but its code does not say which. Tick the ones it needs, or they will not appear on the page. Anyone who opens the page can see and save them.")
            else tr("The pictures this app uses are copied into the page, without their location and other hidden details. Anyone who opens the page can see and save them. Untick any you do not want to publish."),
        )
        if (publisher.pictures.any { it.on }) {
            val size = Formatter.formatShortFileSize(context, publisher.pictureBytes)
            if (publisher.tooMany) {
                Footer(tr("The pictures add up to %1\$@; a page can carry %2\$@. Untick some.", size, Formatter.formatShortFileSize(context, publisher.pictureLimit)), error = true)
            } else {
                Footer(tr("%lld selected, %@.", publisher.pictures.count { it.on }, size))
            }
        }
    }
    // Pictures the app showed from shared folders or the web, which an older server cannot carry.
    when (val n = publisher.leftOut) {
        0 -> {}
        1 -> Footer(tr("One picture this app showed comes from a shared folder or the web. A page cannot carry those yet, so it will be missing there."))
        else -> Footer(tr("%lld pictures this app showed come from shared folders or the web. A page cannot carry those yet, so they will be missing there.", n))
    }
    SharedSections(publisher, dismiss)
    ErrorText(publisher.error)
    Row(Modifier.padding(horizontal = 12.dp, vertical = 8.dp)) {
        TextButton(
            onClick = { scope.launch { publisher.publish() } },
            enabled = !publisher.busy && publisher.slugOk && !publisher.tooMany && !publisher.badCode &&
                publisher.shared?.error == null,
        ) { Text(if (publisher.existing == null) tr("Publish") else tr("Update")) }
        if (publisher.existing != null) {
            Spacer(Modifier.weight(1f))
            TextButton(
                onClick = {
                    // Shared data: ask whether it goes too.
                    if (publisher.existing?.gun != null) asking = true
                    else scope.launch { if (publisher.unpublish()) dismiss() }
                },
                enabled = !publisher.busy,
            ) {
                Text(tr("Unpublish"), color = MaterialTheme.colorScheme.error)
            }
        }
    }
    val page = publisher.existing
    if (asking && page != null) {
        fun go(deleteData: Boolean) {
            asking = false
            scope.launch { if (publisher.unpublish(deleteData)) dismiss() }
        }
        AlertDialog(
            onDismissRequest = { asking = false },
            title = { Text(tr("Unpublish “%@”?", page.title.ifEmpty { page.slug })) },
            text = { Text(tr("The page has shared data.")) },
            confirmButton = {
                Column(horizontalAlignment = Alignment.End) {
                    TextButton(onClick = { go(true) }) { Text(tr("Unpublish and delete its data"), color = MaterialTheme.colorScheme.error) }
                    TextButton(onClick = { go(false) }) { Text(tr("Unpublish, keep its data for 30 days")) }
                    TextButton(onClick = { asking = false }) { Text(tr("Cancel")) }
                }
            },
        )
    }
}

/** An app that takes answers from its visitors (its tinker-shared block): what each collection
 *  lets them do, whether they may send any now, and an optional access code. */
@Composable
private fun SharedSections(publisher: PublishModel, dismiss: () -> Unit) {
    if (publisher.shared == null && publisher.model.role.createsApps) {
        // No shared data: the page can't take answers until the app asks for some.
        Heading(tr("Answers from visitors"))
        Footer(tr("This app keeps its data on your device only, so visitors can't send anything back. Ask Tinker to make it interactive, then publish it again to choose whether it takes answers and set an access code."))
        TextButton(onClick = { dismiss(); askInteractive(publisher.model, publisher.app) }, Modifier.padding(horizontal = 8.dp)) {
            Text(tr("Make this app interactive"))
        }
    }
    publisher.shared?.let { shared ->
        Heading(tr("Answers from visitors"))
        if (shared.error != null) {
            Footer(tr("The app's tinker-shared block is wrong: %@", shared.error), error = true)
        } else {
            Footer(tr("This app lets the people who open the page send answers back. You see them in the app. With an access code, only visitors who have it can send."))
            for (c in shared.collections) {
                Text(sharedKind(c), Modifier.padding(horizontal = 20.dp, vertical = 2.dp), style = MaterialTheme.typography.bodyMedium)
            }
            // The rules are the app's: changing them is a request like any other.
            Footer(tr("To change who can see or send what, ask Tinker in the message box, for example: “Let visitors see each other's sign-ups.” Then publish again."))
            Row(
                Modifier.fillMaxWidth().clickable { publisher.open = !publisher.open; publisher.touched = true }.padding(horizontal = 20.dp, vertical = 6.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Text(tr("Visitors may send answers now"), Modifier.weight(1f), style = MaterialTheme.typography.bodyMedium)
                Switch(publisher.open, { publisher.open = it; publisher.touched = true })
            }
            Row(Modifier.padding(start = 20.dp, end = 12.dp), verticalAlignment = Alignment.CenterVertically) {
                OutlinedTextField(
                    publisher.code, { publisher.code = it.take(40); publisher.touched = true }, Modifier.weight(1f), singleLine = true,
                    placeholder = { Text(tr("Access code (optional)")) }, isError = publisher.badCode,
                    keyboardOptions = KeyboardOptions(capitalization = KeyboardCapitalization.None, autoCorrectEnabled = false),
                )
                TextButton(onClick = { publisher.suggestCode() }) { Text(tr("Suggest a code")) }
            }
            if (publisher.badCode) Footer(tr("A code is 4 to 40 characters."), error = true)
        }
    }
}

private fun sharedKind(c: PublishModel.Shared.Collection): String {
    val publicRead = c.read == "public"
    return if (c.write == "owner") {
        if (publicRead) tr("“%@”: you write it, everyone sees it.", c.name)
        else tr("“%@”: you write it, visitors see only their own.", c.name)
    } else {
        if (publicRead) tr("“%@”: visitors add up to %lld each, everyone sees them.", c.name, c.perVisitor)
        else tr("“%@”: visitors add up to %lld each, only you and the sender see them.", c.name, c.perVisitor)
    }
}

@Composable
private fun DoneSection(page: SitePage, code: String) {
    val context = LocalContext.current
    var copied by remember { mutableStateOf(false) }
    Heading(tr("Published"))
    Text(page.shownAddress, Modifier.padding(horizontal = 20.dp), style = MaterialTheme.typography.titleMedium)
    Footer(tr("Your app is on the web at this address."))
    if (code.isNotEmpty()) {
        Heading(tr("Access code"))
        SelectionContainer {
            Text(code, Modifier.padding(horizontal = 20.dp), style = MaterialTheme.typography.bodyLarge.copy(fontFamily = FontFamily.Monospace))
        }
        Footer(tr("Visitors need this code to send answers."))
    }
    Column(Modifier.padding(horizontal = 12.dp, vertical = 8.dp)) {
        TextButton(onClick = { page.url?.let { copyText(context, it) }; copied = true }) {
            Text(if (copied) tr("Link copied.") else tr("Copy link"))
        }
        page.url?.let { url ->
            TextButton(onClick = { openUrl(context, url) }) { Text(tr("Open in the browser")) }
            TextButton(onClick = { shareText(context, url) }) { Text(tr("Share link")) }
        }
    }
}

// MARK: my published apps

/** Everything you have published, each page with its address and the app it came from. */
@Composable
private fun PublishedAppsDialog(model: AppModel, dismiss: () -> Unit) {
    val context = LocalContext.current
    var pages by remember { mutableStateOf<List<SitePage>?>(null) }
    var origins by remember { mutableStateOf<Map<String, Int>>(emptyMap()) }
    var error by remember { mutableStateOf<String?>(null) }
    var unpublishing by remember { mutableStateOf<SitePage?>(null) }
    LaunchedEffect(Unit) {
        try {
            val info = model.call { it.siteInfo() }
            pages = info.pages
            for (page in info.pages) {
                val id = runCatching { model.call { it.metaGet(publishPageKey(page.slug)) } }.getOrNull()?.toIntOrNull() ?: continue
                origins = origins + (page.slug to id)
            }
        } catch (e: Exception) {
            error = e.reason
        }
    }
    fun origin(page: SitePage) = origins[page.slug]?.let { id -> model.apps.firstOrNull { it.id == id } }

    SharingDialog(tr("My published apps"), dismiss) {
        val l = pages
        when {
            error != null -> Message(tr("Could not load your published apps"), error!!, warning = true)
            l == null -> Box(Modifier.fillMaxSize(), Alignment.Center) { CircularProgressIndicator() }
            l.isEmpty() -> Message(tr("Nothing published yet"), tr("Apps you publish from the Share menu appear here."))
            else -> LazyColumn(Modifier.fillMaxSize()) {
                items(l, key = { it.slug }) { page ->
                    Column(Modifier.padding(horizontal = 20.dp, vertical = 10.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                        Text(page.title.ifEmpty { page.slug }, style = MaterialTheme.typography.titleMedium)
                        Text(page.shownAddress, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                            OutlinedButton(onClick = { page.url?.let { openUrl(context, it) } }, enabled = page.url != null) { Text(tr("Browser")) }
                            OutlinedButton(
                                onClick = { origin(page)?.let { dismiss(); model.workbench.open(it.id) } },
                                enabled = origin(page) != null,
                            ) { Text(tr("In app")) }
                            Spacer(Modifier.weight(1f))
                            OutlinedButton(onClick = { unpublishing = page }) { Text(tr("Unpublish"), color = MaterialTheme.colorScheme.error) }
                        }
                    }
                    HorizontalDivider()
                }
            }
        }
    }
    unpublishing?.let { page ->
        val hasData = page.gun != null
        fun go(deleteData: Boolean) {
            unpublishing = null
            model.launch {
                try {
                    model.call { it.unpublish(page.slug, deleteData) }
                    model.forgetPage(page.slug, origins[page.slug])
                    pages = pages?.filter { it.slug != page.slug }
                    model.show(tr("The page is no longer published."))
                } catch (e: Exception) {
                    model.show(e.reason)
                }
            }
        }
        AlertDialog(
            onDismissRequest = { unpublishing = null },
            title = { Text(tr("Unpublish “%@”?", page.title.ifEmpty { page.slug })) },
            text = {
                Text(tr(
                    "%@ goes offline at once (the site can keep showing it for up to 30 seconds). The app stays in your library and you can publish it again.%@",
                    page.shownAddress,
                    if (hasData) tr(" Its shared data is kept for 30 days unless you delete it.") else "",
                ))
            },
            confirmButton = {
                Column(horizontalAlignment = Alignment.End) {
                    TextButton(onClick = { go(false) }) { Text(tr("Unpublish"), color = MaterialTheme.colorScheme.error) }
                    if (hasData) {
                        TextButton(onClick = { go(true) }) { Text(tr("Unpublish and delete its data"), color = MaterialTheme.colorScheme.error) }
                    }
                }
            },
            dismissButton = { TextButton(onClick = { unpublishing = null }) { Text(tr("Cancel")) } },
        )
    }
}

// MARK: sending an app, and the inbox

/** An app's shared data, for Send to… and Who has its data…: its lasting id, the collections its
 *  tinker-shared block declares, and the space it uses when someone else shared theirs with you. */
private data class AppData(val uid: String?, val collections: JSONObject?, val theirs: Pair<String, String>?)

private suspend fun AppModel.appData(app: AppSummary): AppData {
    val html = runCatching { load(app).html }.getOrDefault("")
    val collections = sharedManifest(html)?.let { runCatching { JSONObject(it).optJSONObject("collections") }.getOrNull() }
    val link = runCatching { call { it.metaGet(gunAppKey(app.id)) } }.getOrNull()?.takeIf { '/' in it }
    val theirs = link?.let { it.substringBefore('/') to it.substringAfter('/') }
    return AppData(if (collections != null || theirs != null) appTag(app.id, make = true) else null, collections, theirs)
}

@Composable
private fun SendAppDialog(model: AppModel, app: AppSummary, shareFirst: Boolean, dismiss: () -> Unit) {
    var address by remember(app.id) { mutableStateOf("") }
    // An app that keeps shared data (its own, on a server that keeps it on GUN) can send it along.
    var data by remember(app.id) { mutableStateOf<AppData?>(null) }
    var share by remember(app.id) { mutableStateOf(shareFirst) }
    LaunchedEffect(app.id) {
        if (model.gunRelay != null) {
            val d = model.appData(app)
            // Its own data only: a copy someone shared with you is theirs to share.
            val mine = d.theirs == null || d.theirs.first == runCatching { DataHost.ownerPub(model) }.getOrNull()
            data = d.takeIf { it.collections != null && mine && it.uid != null }
        }
    }
    var note by remember(app.id) { mutableStateOf("") }
    var error by remember(app.id) { mutableStateOf<String?>(null) }
    var sending by remember(app.id) { mutableStateOf(false) }
    val looksLikeEmail = address.trim().split("@").let { parts ->
        parts.size == 2 && parts[0].isNotEmpty() && parts[1].contains(".") && !parts[1].startsWith(".") && !parts[1].endsWith(".") && !address.contains(" ")
    }
    fun send() {
        sending = true
        error = null
        val to = address.trim()
        model.launch {
            try {
                // They become a member of the app's space first, so the copy they accept reads and writes it.
                val d = data
                val gun = if (d != null && share) DataHost.shareWith(model, d.uid!!, to, d.collections) else null
                model.call { it.sendApp(app.id, to, note, gun) }
                // This app uses that space from now on too, published or not, so the owner sees
                // what the people it was shared with write (not a draft on this device).
                if (gun != null) runCatching { model.call { it.setMeta(gunAppKey(app.id), gun) } }
                model.show(tr("Sent “%1\$@” to %2\$@.", app.title, to))
                dismiss()
            } catch (e: Exception) {
                // The card stays open with the server's reason.
                error = e.reason
                sending = false
            }
        }
    }
    SharingDialog(
        tr("Send “%@”", app.title), dismiss, tr("Cancel"),
        confirm = { TextButton(onClick = { send() }, enabled = looksLikeEmail && !sending) { Text(tr("Send")) } },
    ) {
        Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState())) {
            Heading(tr("To"))
            OutlinedTextField(
                address, { address = it }, Modifier.fillMaxWidth().padding(horizontal = 20.dp), singleLine = true,
                placeholder = { Text(tr("name@example.com")) },
                keyboardOptions = KeyboardOptions(capitalization = KeyboardCapitalization.None, autoCorrectEnabled = false, keyboardType = KeyboardType.Email),
            )
            Footer(tr("They get a copy in their inbox. It joins their library only if they accept it."))
            Heading(tr("Note (optional)"))
            OutlinedTextField(
                note, { note = it.take(500) }, Modifier.fillMaxWidth().padding(horizontal = 20.dp), minLines = 2, maxLines = 5,
                placeholder = { Text(tr("Why they might like it")) },
            )
            if (data != null) {
                Row(Modifier.fillMaxWidth().clickable { share = !share }.padding(horizontal = 8.dp, vertical = 4.dp), verticalAlignment = Alignment.CenterVertically) {
                    Checkbox(share, { share = it })
                    Text(tr("Share its data too"))
                }
                Footer(tr("They can see and change what the app keeps, and you both see each other's changes as they happen. If you stop sharing, what they already saw stays with them."))
            }
            ErrorText(error)
        }
    }
}

/** Share > Who has its data…: the people an app's shared data is shared with. The owner changes what
 *  each may do or stops sharing with them, and adds someone through Send to… with the data; someone it
 *  was shared with sees the list only. */
@Composable
private fun PeopleDialog(model: AppModel, app: AppSummary, dismiss: () -> Unit) {
    var people by remember(app.id) { mutableStateOf<DataPeople?>(null) }
    var error by remember(app.id) { mutableStateOf<String?>(null) }
    var busy by remember(app.id) { mutableStateOf<String?>(null) } // the pub being changed
    var removing by remember(app.id) { mutableStateOf<DataMember?>(null) }
    LaunchedEffect(app.id) {
        try {
            if (model.gunRelay == null) throw ApiError.Server(tr("Your Tinker server does not keep shared data yet."))
            val d = model.appData(app)
            val uid = d.theirs?.second ?: d.uid
            if (uid == null) {
                model.show(tr("This app keeps no shared data."))
                dismiss()
                return@LaunchedEffect
            }
            people = DataHost.people(model, d.theirs?.first, uid)
        } catch (e: Exception) {
            error = e.reason
        }
    }
    val roleName = { role: String -> if (role == "viewer") tr("Can only look") else tr("Can change") }
    val nameOf = { m: DataMember -> m.name.ifEmpty { tr("Someone") } }
    SharingDialog(tr("Who has the data of “%@”", app.title), dismiss) {
        val p = people
        Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState())) {
            if (p == null) {
                if (error == null) Box(Modifier.fillMaxWidth().padding(24.dp), contentAlignment = Alignment.Center) { CircularProgressIndicator() }
                ErrorText(error)
                return@Column
            }
            Footer(if (p.mine) tr("The people you shared this app's data with. Everyone sees the others' changes as they happen.")
                else tr("This app's data was shared with you. Only its owner chooses who has it."))
            if (p.members.isEmpty()) {
                Footer(if (p.mine) tr("Nobody else has this app's data yet. Share with someone to send them the app with its data.")
                    else tr("Nobody else has this app's data."))
            }
            for (m in p.members) {
                var picking by remember(m.pub) { mutableStateOf(false) }
                ListItem(
                    headlineContent = { Text(nameOf(m)) },
                    supportingContent = { Text(tr("key %@…", m.pub.take(10))) },
                    trailingContent = {
                        if (!p.mine) Text(roleName(m.role), color = MaterialTheme.colorScheme.onSurfaceVariant)
                        else Row(verticalAlignment = Alignment.CenterVertically) {
                            Box {
                                TextButton(onClick = { picking = true }, enabled = busy == null) { Text(roleName(m.role)) }
                                DropdownMenu(picking, { picking = false }) {
                                    for (role in listOf("member", "viewer")) {
                                        DropdownMenuItem(text = { Text(roleName(role)) }, onClick = {
                                            picking = false
                                            if (role == m.role) return@DropdownMenuItem
                                            busy = m.pub
                                            model.launch {
                                                try {
                                                    DataHost.setRole(model, p.uid, m, role)
                                                    people = p.copy(members = p.members.map { if (it.pub == m.pub) it.copy(role = role) else it })
                                                    model.show(tr("Changed what %@ may do.", nameOf(m)))
                                                } catch (e: Exception) {
                                                    error = e.reason
                                                } finally {
                                                    busy = null
                                                }
                                            }
                                        })
                                    }
                                }
                            }
                            TextButton(onClick = { removing = m }, enabled = busy == null) { Text(tr("Stop sharing"), color = MaterialTheme.colorScheme.error) }
                        }
                    },
                )
            }
            if (p.mine) {
                OutlinedButton(
                    onClick = { model.workbench.sharing = SharingSheet.Send(app, share = true) },
                    modifier = Modifier.padding(horizontal = 20.dp, vertical = 12.dp),
                ) { Text(tr("Share with someone…")) }
            }
            if (people != null) ErrorText(error)
        }
    }
    removing?.let { m ->
        AlertDialog(
            onDismissRequest = { removing = null },
            title = { Text(tr("Stop sharing")) },
            text = { Text(tr("They keep what they already saw, but see nothing new and can change nothing.")) },
            confirmButton = {
                TextButton(onClick = {
                    removing = null
                    val p = people ?: return@TextButton
                    busy = m.pub
                    model.launch {
                        try {
                            DataHost.unshare(model, p.uid, m.pub)
                            people = p.copy(members = p.members.filter { it.pub != m.pub })
                        } catch (e: Exception) {
                            error = e.reason
                        } finally {
                            busy = null
                        }
                    }
                }) { Text(tr("Stop sharing"), color = MaterialTheme.colorScheme.error) }
            },
            dismissButton = { TextButton(onClick = { removing = null }) { Text(tr("Cancel")) } },
        )
    }
}

/** Share > Send by email…: an email about an app. When the server sends email it goes from there in
 *  your name and the server keeps a copy; otherwise it opens in the email app, to send from there.
 *  A published app's message carries the page's address. */
@Composable
private fun EmailAppDialog(model: AppModel, app: AppSummary, dismiss: () -> Unit) {
    val context = LocalContext.current
    var to by remember(app.id) { mutableStateOf("") }
    var subject by remember(app.id) { mutableStateOf(app.title) }
    var message by remember(app.id) { mutableStateOf(tr("I made “%@” with Tinker and thought you might like it.", app.title)) }
    var edited by remember(app.id) { mutableStateOf(false) }
    var linked by remember(app.id) { mutableStateOf(false) }
    var error by remember(app.id) { mutableStateOf<String?>(null) }
    var sending by remember(app.id) { mutableStateOf(false) }
    val viaServer = model.mailOn && !model.onDevice
    val addresses = to.split(',', ';', ' ', '\n').filter { it.isNotEmpty() }
    fun looksLikeEmail(a: String) = a.split("@").let { parts ->
        parts.size == 2 && parts[0].isNotEmpty() && parts[1].contains(".") && !parts[1].startsWith(".") && !parts[1].endsWith(".")
    }
    val ready = !sending && addresses.all(::looksLikeEmail) &&
        (!viaServer || (addresses.isNotEmpty() && subject.isNotBlank() && message.isNotBlank()))
    LaunchedEffect(app.id) {
        // A published app: its page's address goes in the message, unless it was edited already.
        if (model.onDevice) return@LaunchedEffect
        val info = runCatching { model.call { it.siteInfo() } }.getOrNull() ?: return@LaunchedEffect
        val url = info.pages.firstOrNull { it.slug.equals(publishSlug(app.title), ignoreCase = true) }?.url ?: return@LaunchedEffect
        if (edited) return@LaunchedEffect
        message = tr("I made “%@” with Tinker and thought you might like it:\n\n%@", app.title, url)
        linked = true
    }
    fun go() {
        error = null
        if (viaServer) {
            sending = true
            val list = addresses
            model.launch {
                try {
                    model.call { it.sendMail(list, subject.trim(), message) }
                    model.show(tr("Emailed “%@” to %@.", app.title, list.joinToString(", ")))
                    dismiss()
                } catch (e: Exception) {
                    error = e.reason
                    sending = false
                }
            }
        } else {
            val mail = Intent(Intent.ACTION_SENDTO, Uri.parse("mailto:" + addresses.joinToString(",")))
                .putExtra(Intent.EXTRA_EMAIL, addresses.toTypedArray())
                .putExtra(Intent.EXTRA_SUBJECT, subject)
                .putExtra(Intent.EXTRA_TEXT, message)
            try {
                context.startActivity(Intent.createChooser(mail, null).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
                model.show(tr("Opened the email in your email app."))
                dismiss()
            } catch (e: Exception) {
                error = e.reason
            }
        }
    }
    SharingDialog(
        tr("Email “%@”", app.title), dismiss, tr("Cancel"),
        confirm = { TextButton(onClick = { go() }, enabled = ready) { Text(if (viaServer) tr("Send") else tr("Open in email app")) } },
    ) {
        Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState())) {
            Heading(if (viaServer) tr("To") else tr("To (optional)"))
            OutlinedTextField(
                to, { to = it }, Modifier.fillMaxWidth().padding(horizontal = 20.dp), singleLine = true,
                placeholder = { Text(tr("name@example.com")) },
                keyboardOptions = KeyboardOptions(capitalization = KeyboardCapitalization.None, autoCorrectEnabled = false, keyboardType = KeyboardType.Email),
            )
            Footer(
                (if (viaServer) tr("The server sends it in your name and keeps a copy; replies come to your address.")
                else tr("Your email app opens with this message, to send from there.")) +
                    (if (linked) " " + tr("The address of the app's web page is in the message.") else ""),
            )
            Heading(tr("Subject"))
            OutlinedTextField(subject, { subject = it }, Modifier.fillMaxWidth().padding(horizontal = 20.dp), singleLine = true)
            Heading(tr("Message"))
            OutlinedTextField(
                message, { message = it; edited = true }, Modifier.fillMaxWidth().padding(horizontal = 20.dp), minLines = 5, maxLines = 12,
            )
            ErrorText(error)
        }
    }
}

/** Copy an app of the inbox into the library (it starts private; an app already there is kept),
 *  then take it out of the inbox. Returns the app in the library. */
suspend fun AppModel.acceptInbox(item: InboxItem): AppSummary {
    val id = call { c ->
        val sent = c.inboxApp(item.id) ?: throw ApiError.Server(tr("That app is no longer in your inbox."))
        val mine = c.findByHtml(sent.html) ?: run {
            val prompt = sent.prompt.trim().ifEmpty { item.title }
            val made = c.insertApp(prompt, item.title, sent.html, "shared", "", "")
            sent.windows?.takeIf { it != org.json.JSONObject.NULL }?.let { runCatching { c.setWindows(made, it) } }
            (sent.thumb ?: item.thumb)?.takeIf { it.startsWith("data:image/") }?.let { runCatching { c.setAppThumb(made, it) } }
            made
        }
        // Its data was shared with you: your copy reads and writes the sender's space.
        (sent.gun ?: item.gun)?.takeIf { '/' in it }?.let { link -> runCatching { c.setMeta(gunAppKey(mine), link) } }
        // The copy is made: a failure to tidy the inbox only leaves the item to decline later.
        runCatching { c.removeInbox(item.id) }
        mine
    }
    refreshNow()
    return apps.firstOrNull { it.id == id } ?: throw ApiError.Server(tr("That app is no longer in the library."))
}

@Composable
private fun InboxDialog(model: AppModel, dismiss: () -> Unit) {
    var items by remember { mutableStateOf<List<InboxItem>?>(null) }
    /** Accepted while the screen is open: inbox id → the app in the library. */
    var accepted by remember { mutableStateOf<Map<Int, AppSummary>>(emptyMap()) }
    var error by remember { mutableStateOf<String?>(null) }
    var busy by remember { mutableStateOf<Set<Int>>(emptySet()) }
    /** Invitations to groups and requests to join yours, above the apps (Groups.kt). */
    var groups by remember { mutableStateOf(GroupInbox.empty) }
    LaunchedEffect(Unit) {
        groups = runCatching { model.call { it.groupInbox() } }.getOrDefault(GroupInbox.empty)
        try { items = model.call { it.inbox(pictures = false) } } catch (e: Exception) { error = e.reason }
    }
    // Count again what is left for the message box (InboxWatch).
    androidx.compose.runtime.DisposableEffect(Unit) { onDispose { model.recountInbox() } }
    fun accept(item: InboxItem) {
        busy = busy + item.id
        model.launch {
            try {
                accepted = accepted + (item.id to model.acceptInbox(item))
                model.show(tr("“%@” is in your library now.", item.title))
            } catch (e: Exception) {
                model.show(e.reason)
            } finally {
                busy = busy - item.id
            }
        }
    }
    fun decline(item: InboxItem) {
        busy = busy + item.id
        model.launch {
            try {
                model.call { it.removeInbox(item.id) }
                items = items?.filter { it.id != item.id }
            } catch (e: Exception) {
                model.show(e.reason)
            } finally {
                busy = busy - item.id
            }
        }
    }

    SharingDialog(tr("Inbox"), dismiss) {
        val l = items
        when {
            error != null -> Message(tr("Could not load your inbox"), error!!, warning = true)
            l == null -> Box(Modifier.fillMaxSize(), Alignment.Center) { CircularProgressIndicator() }
            l.isEmpty() && groups.count == 0 -> Message(
                tr("Nothing waiting"),
                tr("When someone sends you an app with Share > Send to…, it shows up here. It joins your library only when you accept it."),
            )
            else -> LazyColumn(Modifier.fillMaxSize()) {
                if (groups.count > 0) {
                    item { Heading(tr("Invitations and requests")) }
                    item { GroupInboxRows(model, groups) {} }
                    if (l.isNotEmpty()) item { Heading(tr("Apps sent to you")) }
                }
                items(l, key = { it.id }) { item ->
                    Column(Modifier.padding(horizontal = 20.dp, vertical = 10.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                        Row(verticalAlignment = Alignment.CenterVertically) {
                            // The list comes without pictures: a row asks for its own when it comes into view.
                            var picture by remember(item.id) { mutableStateOf(item.thumb?.let(::pictureFromDataUrl)) }
                            LaunchedEffect(item.id) {
                                if (picture == null) picture = runCatching { model.call { it.inboxThumb(item.id) } }.getOrNull()?.let(::pictureFromDataUrl)
                            }
                            AppPicture(item.title, picture, Modifier.width(80.dp), corner = 6.dp)
                            Column(Modifier.padding(start = 12.dp)) {
                                Text(item.title, style = MaterialTheme.typography.titleMedium, fontWeight = FontWeight.SemiBold, maxLines = 2)
                                Text(
                                    tr("From %1\$@ · %2\$@", item.sender, relative(item.sentAt)),
                                    style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant,
                                )
                            }
                        }
                        if (item.note.isNotEmpty()) Text(item.note, color = MaterialTheme.colorScheme.onSurfaceVariant)
                        Row(verticalAlignment = Alignment.CenterVertically) {
                            val app = accepted[item.id]
                            val enabled = item.id !in busy
                            if (app != null) {
                                Text(tr("In your library"), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                                Spacer(Modifier.weight(1f))
                                OutlinedButton(onClick = { dismiss(); model.workbench.open(app.id) }, enabled = enabled) { Text(tr("Open")) }
                            } else {
                                OutlinedButton(onClick = { decline(item) }, enabled = enabled) { Text(tr("Decline"), color = MaterialTheme.colorScheme.error) }
                                Spacer(Modifier.weight(1f))
                                OutlinedButton(onClick = { accept(item) }, enabled = enabled) { Text(tr("Accept")) }
                            }
                        }
                    }
                    HorizontalDivider()
                }
            }
        }
    }
}

/** The Share menu as a button, on the wide stage's bar. */
@Composable
fun ShareButton(model: AppModel, app: AppSummary) {
    var menu by remember { mutableStateOf(false) }
    Box {
        IconButton(onClick = { menu = true }) { Icon(Icons.Default.Share, contentDescription = tr("Share this app")) }
        DropdownMenu(menu, { menu = false }) { ShareMenuItems(model, app) { menu = false } }
    }
}
