package com.gepsoft.tinker

import android.content.Context
import android.net.Uri
import android.text.format.Formatter
import android.util.Base64
import android.webkit.WebResourceResponse
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Add
import androidx.compose.material.icons.filled.Delete
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.ListItem
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Deferred
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.async
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import org.json.JSONObject
import uniffi.tinker_ffi.CoreException
import uniffi.tinker_ffi.SoundFontInfo
import uniffi.tinker_ffi.SoundFontShelf
import uniffi.tinker_ffi.builtinSoundfont
import uniffi.tinker_ffi.builtinSoundfontId
import java.io.File
import java.io.FileInputStream
import java.net.HttpURLConnection
import java.net.URL
import java.util.UUID

// SoundFonts (SoundFonts.swift; the desktop's /soundfonts): the instruments music apps play
// through `tk.synth`. The built-in font is in the app; larger ones are downloaded from their
// authors (checked against a pinned size and checksum by the engine, `tinker_core::soundfonts`)
// or added from a link or a file, and stay on the device. The page loads the synthesizer and
// the chosen font from its own origin (`serve`, through the web view's request interception),
// only when an app first makes a sound.

object SoundFontStore {
    private lateinit var context: Context

    fun init(context: Context) {
        if (::context.isInitialized) return
        this.context = context.applicationContext
        refresh()
    }

    /** The fonts' folder (fonts can be large: kept out of backups). */
    val shelf: SoundFontShelf by lazy {
        val folder = File(context.noBackupFilesDir, "SoundFonts").apply { mkdirs() }
        SoundFontShelf.open(folder.path)
    }

    var fonts by mutableStateOf<List<SoundFontInfo>>(emptyList()); private set
    /** Fonts being downloaded, with how far along (null: not known yet). */
    val downloading = mutableStateMapOf<String, Float?>()
    private val transfers = mutableMapOf<String, Deferred<File>>()
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main)
    private val prefs get() = context.getSharedPreferences("tinker", Context.MODE_PRIVATE)

    /** The font chosen in the screen; the built-in one when none (or when it is gone). */
    private var chosen: String?
        get() = prefs.getString("soundfont", null)
        set(value) { prefs.edit().apply { if (value == null) remove("soundfont") else putString("soundfont", value) }.apply() }

    val current: SoundFontInfo get() = shelf.current(chosen)

    /** The current font's name, for Settings (follows `fonts`). */
    val currentName: String get() = fonts.firstOrNull { it.current }?.name ?: current.name

    fun refresh() { fonts = shelf.list(chosen) }

    // MARK: open pages switch fonts at once

    private val watchers = mutableSetOf<() -> Unit>()

    /** Call `changed` whenever the person picks another font (on the main thread); answers how to stop. */
    fun watch(changed: () -> Unit): () -> Unit {
        watchers += changed
        return { watchers -= changed }
    }

    private fun changed() = watchers.toList().forEach { it() }

    fun use(id: String) {
        chosen = if (id == builtinSoundfontId()) null else id
        refresh()
        changed()
    }

    /** Download a font from the catalog, or one added from a link. */
    suspend fun download(font: SoundFontInfo) {
        val url = font.url ?: return
        if (downloading.containsKey(font.id)) return
        downloading[font.id] = null
        val transfer = scope.async(Dispatchers.IO) { fetch(font.id, url) }
        transfers[font.id] = transfer
        try {
            val file = try {
                transfer.await()
            } catch (e: CancellationException) {
                if (transfer.isCancelled) throw ApiError.Server(tr("Download cancelled.")) else throw e
            }
            try {
                withContext(Dispatchers.IO) { shelf.installDownload(font.id, file.path) }
            } catch (e: CoreException) {
                throw ApiError.Server(e.describe())
            } finally {
                file.delete()
            }
            refresh()
        } finally {
            transfers.remove(font.id)
            downloading.remove(font.id)
        }
    }

    fun cancel(id: String) { transfers[id]?.cancel() }

    /** The bytes at `link`, in a cache file the caller removes. */
    private suspend fun fetch(id: String, link: String): File {
        var address = URL(link)
        var connection: HttpURLConnection
        // Redirects, including from http to https (which HttpURLConnection does not follow itself).
        var hops = 0
        while (true) {
            connection = address.openConnection() as HttpURLConnection
            connection.connectTimeout = 30_000
            connection.readTimeout = 60_000
            val status = try {
                connection.responseCode
            } catch (e: java.io.IOException) {
                throw ApiError.Server(tr("Could not download the SoundFont: %@", e.message ?: ""))
            }
            if (status in 300..399 && hops++ < 8) {
                val next = connection.getHeaderField("Location") ?: break
                connection.disconnect()
                address = URL(address, next)
                continue
            }
            if (status !in 200..299) {
                connection.disconnect()
                throw ApiError.Server(tr("Could not download the SoundFont: the server answered %lld.", status))
            }
            break
        }
        val total = connection.contentLengthLong
        val file = File(context.cacheDir, "font-${UUID.randomUUID()}")
        try {
            connection.inputStream.use { input ->
                file.outputStream().use { out ->
                    val buffer = ByteArray(1 shl 16)
                    var done = 0L
                    var shown = -1
                    while (true) {
                        kotlin.coroutines.coroutineContext.ensureActive()
                        val n = input.read(buffer)
                        if (n < 0) break
                        out.write(buffer, 0, n)
                        done += n
                        val percent = if (total > 0) (done * 100 / total).toInt() else -1
                        if (percent != shown) {
                            shown = percent
                            scope.launch { if (downloading.containsKey(id)) downloading[id] = if (percent >= 0) percent / 100f else null }
                        }
                    }
                }
            }
        } catch (e: java.io.IOException) {
            file.delete()
            throw ApiError.Server(tr("Could not download the SoundFont: %@", e.message ?: ""))
        } catch (e: CancellationException) {
            file.delete()
            throw e
        } finally {
            connection.disconnect()
        }
        return file
    }

    fun delete(id: String) {
        try { shelf.delete(id) } catch (e: CoreException) { throw ApiError.Server(e.describe()) }
        refresh()
        // The current one gives way to the built-in font.
        if (chosen == id) {
            chosen = null
            refresh()
            changed()
        }
    }

    /** Add a font to download from a link; answers it. */
    fun add(link: String): SoundFontInfo {
        val id = try { shelf.addUrl(link.trim(), null) } catch (e: CoreException) { throw ApiError.Server(e.describe()) }
        refresh()
        return fonts.firstOrNull { it.id == id } ?: throw ApiError.Server("Could not add the SoundFont.")
    }

    /** Add a font from a file on the device (`.sf2`, `.sf3`, `.dls` or a zip). */
    suspend fun add(file: Uri) {
        // The engine reads a plain path: a copy in the app's cache.
        val copy = File(context.cacheDir, "font-${UUID.randomUUID()}")
        try {
            withContext(Dispatchers.IO) {
                val input = context.contentResolver.openInputStream(file) ?: throw ApiError.Server(tr("Could not read it."))
                input.use { i -> copy.outputStream().use { i.copyTo(it) } }
                shelf.addFile(copy.path)
            }
        } catch (e: CoreException) {
            throw ApiError.Server(e.describe())
        } catch (e: java.io.IOException) {
            throw ApiError.Server(e.message ?: tr("Could not read it."))
        } finally {
            copy.delete()
        }
        refresh()
    }

    // MARK: what a page's tk.synth asks for

    /** The pages' origin (WidgetWebView.kt loads them with it as their base URL): the synthesizer
     *  and the fonts are served from it, so they are the page's own (and an https origin is a
     *  secure context, which audio worklets need). */
    const val HOST = "widget.tenkts.invalid"
    const val ORIGIN = "https://$HOST"
    private const val FONT_PREFIX = "/_soundfont/"
    private val build get() = BuildConfig.VERSION_CODE

    /** Where to load the synthesizer and the current font from, and the font's credits (`tinker.soundfont()`). */
    fun pageInfo(): JSONObject {
        val font = current
        return JSONObject().put("id", font.id)
            .put("url", "$ORIGIN$FONT_PREFIX${Uri.encode(font.id)}?v=${shelf.version(font.id)}")
            .put("synth", "$ORIGIN/_synth.js?v=$build")
            .put("worklet", "$ORIGIN/_synth_worklet.js?v=$build")
            .put("name", font.name).put("author", font.author).put("license", font.license)
            .put("license_url", font.licenseUrl ?: JSONObject.NULL).put("homepage", font.homepage ?: JSONObject.NULL)
    }

    /** A saved page that plays instruments carries the built-in font inline, so it works without Tinker
     *  (the synthesizer comes from a CDN there). Empty for other pages. */
    fun standaloneScript(html: String): String {
        if (!html.contains("tk.synth") || !::context.isInitialized) return ""
        val font = shelf.list(null).firstOrNull { it.kind == "builtin" } ?: return ""
        val info = JSONObject()
            .put("url", "data:application/octet-stream;base64," + Base64.encodeToString(builtinSoundfont(), Base64.NO_WRAP))
            .put("name", font.name).put("author", font.author).put("license", font.license)
            .put("license_url", font.licenseUrl ?: JSONObject.NULL).put("homepage", font.homepage ?: JSONObject.NULL)
        return "<script>window.__tkSoundfont=${info.toString().replace("</", "<\\/")}</script>"
    }

    /**
     * The synthesizer, its audio worklet and the font, for a page's request (the only things
     * besides the app's own code an app may fetch: the page's CSP allows nothing else). Null for
     * anything else, which the web view then loads as before. The font is streamed off the disk:
     * it can be hundreds of megabytes. Called on the web view's own thread.
     */
    fun serve(url: Uri): WebResourceResponse? {
        if (url.scheme != "https" || url.host != HOST || !::context.isInitialized) return null
        val path = url.path ?: return null
        val scripts = mapOf("/_synth.js" to "spessasynth.js", "/_synth_worklet.js" to "spessasynth_worklet.js")
        scripts[path]?.let { name ->
            val data = runCatching { context.assets.open("runtime/$name").use { it.readBytes() } }.getOrNull() ?: return missing()
            return respond("text/javascript", "utf-8", data.inputStream(), data.size.toLong())
        }
        if (!path.startsWith(FONT_PREFIX)) return null
        val id = Uri.decode(path.removePrefix(FONT_PREFIX))
        if (id == builtinSoundfontId()) {
            val data = builtinSoundfont()
            return respond("application/octet-stream", null, data.inputStream(), data.size.toLong())
        }
        val file = shelf.filePath(id)?.let(::File)?.takeIf { it.isFile } ?: return missing()
        return respond("application/octet-stream", null, FileInputStream(file), file.length())
    }

    private fun respond(type: String, encoding: String?, data: java.io.InputStream, length: Long, status: Int = 200) =
        WebResourceResponse(
            type, encoding, status, if (status == 200) "OK" else "Not Found",
            mapOf("Access-Control-Allow-Origin" to "*", "Cache-Control" to "no-store", "X-Content-Type-Options" to "nosniff",
                "Content-Length" to length.toString()),
            data,
        )

    private fun missing() = respond("text/plain", "utf-8", ByteArray(0).inputStream(), 0, 404)
}

// MARK: the screen

/** Settings → SoundFonts: the fonts, to download, use, add and delete (the desktop's Soundfonts card). */
@Composable
fun SoundFontsPage(model: AppModel) {
    val store = SoundFontStore
    val context = LocalContext.current
    var addingLink by remember { mutableStateOf(false) }
    var deleting by remember { mutableStateOf<SoundFontInfo?>(null) }
    LaunchedEffect(Unit) { store.refresh() }

    fun download(font: SoundFontInfo) = model.launch {
        try { store.download(font) } catch (e: ApiError) { model.show(e.message ?: "") }
    }
    val addFile = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri ->
        if (uri != null) model.launch {
            try { store.add(uri) } catch (e: ApiError) { model.show(e.message ?: "") }
        }
    }

    LazyColumn(Modifier.fillMaxSize()) {
        items(store.fonts, key = { it.id }) { font ->
            FontRow(context, font, store.downloading.containsKey(font.id), store.downloading[font.id],
                use = { store.use(font.id) }, download = { download(font) }, stop = { store.cancel(font.id) },
                delete = { deleting = font })
            HorizontalDivider(Modifier.padding(horizontal = 16.dp))
        }
        item {
            ListItem(modifier = Modifier.clickable { addingLink = true }, leadingContent = { Icon(Icons.Default.Add, contentDescription = null) },
                headlineContent = { Text(tr("Add from a link…")) })
            ListItem(modifier = Modifier.clickable { addFile.launch(arrayOf("*/*")) }, leadingContent = { Icon(Icons.Default.Add, contentDescription = null) },
                headlineContent = { Text(tr("Add from a file…")) })
            Text(
                tr("Music apps play through the font in use. Fonts stay on this device; a larger font sounds better and takes longer to load."),
                Modifier.padding(horizontal = 16.dp, vertical = 8.dp), style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
    }

    if (addingLink) {
        var link by remember { mutableStateOf("") }
        AlertDialog(
            onDismissRequest = { addingLink = false },
            title = { Text(tr("Add from a link…")) },
            text = {
                Column {
                    Text(tr("The address of an .sf2, .sf3 or .dls file, or a zip that holds one."))
                    OutlinedTextField(
                        link, { link = it }, Modifier.padding(top = 12.dp), singleLine = true, placeholder = { Text("https://…") },
                        keyboardOptions = androidx.compose.foundation.text.KeyboardOptions(keyboardType = KeyboardType.Uri, autoCorrectEnabled = false),
                    )
                }
            },
            confirmButton = {
                TextButton(onClick = {
                    addingLink = false
                    try { download(store.add(link)) } catch (e: ApiError) { model.show(e.message ?: "") }
                }) { Text(tr("Add")) }
            },
            dismissButton = { TextButton(onClick = { addingLink = false }) { Text(tr("Cancel")) } },
        )
    }

    deleting?.let { font ->
        AlertDialog(
            onDismissRequest = { deleting = null },
            title = { Text(tr("Delete “%@”?", font.name)) },
            text = {
                Text(if (font.kind == "added") tr("It leaves your list; add it again to get it back.")
                    else tr("The file is removed from this device; you can download it again."))
            },
            confirmButton = {
                TextButton(onClick = {
                    deleting = null
                    try { store.delete(font.id) } catch (e: ApiError) { model.show(e.message ?: "") }
                }) { Text(tr("Delete"), color = MaterialTheme.colorScheme.error) }
            },
            dismissButton = { TextButton(onClick = { deleting = null }) { Text(tr("Cancel")) } },
        )
    }
}

@Composable
private fun FontRow(
    context: Context, font: SoundFontInfo, downloading: Boolean, fraction: Float?,
    use: () -> Unit, download: () -> Unit, stop: () -> Unit, delete: () -> Unit,
) {
    Column(Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 10.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Text(font.name, style = MaterialTheme.typography.titleMedium)
            if (font.current) {
                Text(tr("In use"), Modifier.padding(start = 8.dp), style = MaterialTheme.typography.labelMedium,
                    fontWeight = FontWeight.SemiBold, color = MaterialTheme.colorScheme.primary)
            }
            Spacer(Modifier.weight(1f).width(8.dp))
            when {
                downloading -> OutlinedButton(onClick = stop) { Text(tr("Stop")) }
                font.current -> {}
                font.downloaded -> Button(onClick = use) { Text(tr("Use")) }
                else -> OutlinedButton(onClick = download) { Text(tr("Download")) }
            }
            if (font.kind != "builtin" && (font.downloaded || font.kind == "added") && !downloading) {
                IconButton(onClick = delete) { Icon(Icons.Default.Delete, contentDescription = tr("Delete")) }
            }
        }
        val detail = listOfNotNull(
            font.author.ifEmpty { null },
            font.size.toLong().takeIf { it > 0 }?.let { Formatter.formatShortFileSize(context, it) },
            tr("Added by you").takeIf { font.kind == "added" },
            tr("Built in").takeIf { font.kind == "builtin" },
        ).joinToString(" · ")
        if (detail.isNotEmpty()) Text(detail, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
        if (font.about.isNotEmpty()) Text(font.about, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
        if (downloading) {
            if (fraction != null) LinearProgressIndicator(progress = { fraction }, Modifier.fillMaxWidth())
            else LinearProgressIndicator(Modifier.fillMaxWidth())
        }
        font.homepage?.let { home ->
            val link = Uri.parse(font.licenseUrl ?: home)
            Text(
                font.license.ifEmpty { Uri.parse(home).host ?: home },
                Modifier.clickable { openPage(context, link) },
                style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.primary,
            )
        }
    }
}
