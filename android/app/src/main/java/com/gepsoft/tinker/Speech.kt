package com.gepsoft.tinker

import android.content.Context
import android.net.ConnectivityManager
import android.net.Uri
import android.provider.OpenableColumns
import android.text.format.Formatter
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
import androidx.compose.foundation.text.KeyboardOptions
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
import uniffi.tinker_ffi.SpeechModelInfo
import uniffi.tinker_ffi.SpeechShelf
import java.io.File
import java.io.FileOutputStream
import java.net.HttpURLConnection
import java.net.URL
import java.util.UUID

// Speech recognition (Speech.swift; the desktop's /speech): the Whisper models apps dictate with
// (`SpeechRecognition`, `tk.speech.listen`). None ships with the app: each is downloaded from the
// catalog (`tinker_core::speech`, pinned to a commit and checked against a size and checksum by the
// engine), kept in the app's data folder (never backed up), chosen here, and deleted here.
// The page records the microphone itself and sends each utterance as `speech_transcribe`;
// everything is transcribed on the device. The person may add a Whisper model of their own, from a
// link (downloaded like the catalog's, its size learned when it has come) or a file on the device;
// the engine checks it is one, and removing it takes it off the list.

object SpeechStore {
    private lateinit var context: Context

    fun init(context: Context) {
        if (::context.isInitialized) return
        this.context = context.applicationContext
        refresh()
    }

    /** The models' folder (large files: kept out of backups). */
    val shelf: SpeechShelf by lazy {
        val folder = File(context.noBackupFilesDir, "speech").apply { mkdirs() }
        SpeechShelf.open(folder.path)
    }

    var models by mutableStateOf<List<SpeechModelInfo>>(emptyList()); private set
    /** Bytes the folder holds (models and interrupted downloads). */
    var diskUsed by mutableStateOf(0L); private set
    /** Models being downloaded, with how far along (null: not known yet). */
    val downloading = mutableStateMapOf<String, Float?>()
    private val transfers = mutableMapOf<String, Deferred<Unit>>()
    /** A `speech_offer` is under way: another one waits for it, not a second question. */
    var offering = false
    /** What `speech_offer` downloads: the smallest that knows many languages (commands/speech.rs). */
    const val OFFERED = "whisper-tiny"
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main)
    private val prefs get() = context.getSharedPreferences("tinker", Context.MODE_PRIVATE)

    /** The model chosen in the screen (`speech_model`, as in the desktop's config); none until one is installed. */
    private var chosen: String?
        get() = prefs.getString("speech_model", null)
        set(value) { prefs.edit().apply { if (value == null) remove("speech_model") else putString("speech_model", value) }.apply() }

    /** The model in use, for Settings (follows `models`). */
    val currentName: String? get() = models.firstOrNull { it.current }?.name

    fun refresh() {
        models = shelf.list(chosen)
        diskUsed = shelf.diskUsed().toLong()
    }

    fun use(id: String) {
        chosen = id
        refresh()
    }

    /** True on a mobile or otherwise metered connection, where a large download may cost money. */
    fun metered(): Boolean {
        val manager = context.getSystemService(Context.CONNECTIVITY_SERVICE) as? ConnectivityManager ?: return false
        return runCatching { manager.isActiveNetworkMetered }.getOrDefault(false)
    }

    // MARK: what a page's speech_status and speech_transcribe ask for

    /** `speech_status`: `{ready, model, models: [{id, name, size, languages, installed}]}`. */
    fun status(): JSONObject = JSONObject(shelf.statusJson(chosen))

    /** `status()`'s `ready`: the chosen model is installed. */
    fun ready(): Boolean = status().optBoolean("ready")

    /** `speech_transcribe`: `{pcm: base64, lang?, prompt?}` → `{text, lang}`. The engine blocks while the
     *  model works (and loads it the first time), so it runs off the main thread. Its errors are plain
     *  sentences ("No speech model is installed. Download one in /speech.", "Busy"). */
    suspend fun transcribe(args: JSONObject): JSONObject = withContext(Dispatchers.Default) {
        val lang = (args.opt("lang") as? String)?.trim()?.takeIf { it.isNotEmpty() && !it.equals("auto", ignoreCase = true) }
        val prompt = (args.opt("prompt") as? String)?.takeIf { it.isNotEmpty() }
        val t = shelf.transcribe(chosen, args.opt("pcm") as? String ?: "", lang, prompt)
        JSONObject().put("text", t.text).put("lang", t.lang)
    }

    // MARK: downloading

    /** Download a model from the catalog, or go on with what an interrupted download kept. */
    suspend fun download(model: SpeechModelInfo) {
        val id = model.id
        if (downloading.containsKey(id)) return
        downloading[id] = if (model.partial > 0uL) model.partial.toFloat() / model.size.toFloat() else null
        val transfer = scope.async(Dispatchers.IO) { fetch(model) }
        transfers[id] = transfer
        try {
            try {
                transfer.await()
            } catch (e: CancellationException) {
                if (transfer.isCancelled) throw ApiError.Server(tr("Download cancelled.")) else throw e
            } catch (e: CoreException) {
                throw ApiError.Server(friendly(e.describe()))
            }
            chosen = shelf.chosenAfterInstall(chosen, id)
        } finally {
            transfers.remove(id)
            downloading.remove(id)
            // What was kept of an interrupted download shows as a Resume button.
            refresh()
        }
    }

    fun cancel(id: String) { transfers[id]?.cancel() }

    /** Add a model to download from a link; answers it. */
    fun add(link: String): SpeechModelInfo {
        val id = try { shelf.addLink(link) } catch (e: CoreException) { throw ApiError.Server(friendly(e.describe())) }
        refresh()
        return models.firstOrNull { it.id == id } ?: throw ApiError.Server("No speech model by that name.")
    }

    /** Add the model in a file on the device (a whisper.cpp `.bin`): checked and put in place. Answers its name. */
    suspend fun add(file: Uri): String {
        // The engine reads a plain path and names the model after the file: a copy under the file's own name.
        val folder = File(context.cacheDir, "speech-${UUID.randomUUID()}")
        val id = try {
            withContext(Dispatchers.IO) {
                folder.mkdirs()
                val copy = File(folder, displayName(file))
                val input = context.contentResolver.openInputStream(file) ?: throw ApiError.Server(tr("Could not read it."))
                input.use { i -> copy.outputStream().use { i.copyTo(it) } }
                shelf.importFile(copy.path)
            }
        } catch (e: CoreException) {
            throw ApiError.Server(friendly(e.describe()))
        } catch (e: java.io.IOException) {
            throw ApiError.Server(e.message ?: tr("Could not read it."))
        } finally {
            folder.deleteRecursively()
        }
        chosen = shelf.chosenAfterInstall(chosen, id)
        refresh()
        return models.firstOrNull { it.id == id }?.name ?: ""
    }

    /** The file's name as the picker tells it (a content URI's last segment is often a number). */
    private fun displayName(uri: Uri): String {
        val name = runCatching {
            context.contentResolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)?.use { c ->
                if (c.moveToFirst()) c.getString(0) else null
            }
        }.getOrNull() ?: uri.lastPathSegment ?: ""
        // A file name, not a path.
        return name.substringAfterLast('/').ifBlank { "Whisper.bin" }
    }

    /** The engine's words that have words of their own here (as the desktop's `sp.err_*`). */
    private fun friendly(message: String): String = when {
        message.startsWith("The downloaded file is not the one expected") ->
            tr("The downloaded file is not the expected one; it may have changed at its source. Nothing was kept.")
        message == "Download cancelled." -> tr("Download cancelled.")
        message == "This file is not a Whisper model (a whisper.cpp .bin file)." -> tr("This file is not a Whisper model: use a whisper.cpp .bin file.")
        message == "This speech model is larger than 4 GB." -> tr("This model is larger than 4 GB.")
        message.startsWith("Not a valid address: ") -> tr("That is not a web link (http or https).")
        else -> message
    }

    private fun failed(why: String) = ApiError.Server(tr("Could not download the speech model: %@", why))

    /** The model's file, into the engine's partial file (added to when the server resumes it), then checked and put in place. */
    private suspend fun fetch(model: SpeechModelInfo) {
        val id = model.id
        val size = model.size.toLong()
        var offset = shelf.resumeOffset(id).toLong()
        var restarted = false
        while (true) {
            kotlin.coroutines.coroutineContext.ensureActive()
            val connection = connect(URL(shelf.url(id)), offset)
            try {
                val status = try { connection.responseCode } catch (e: java.io.IOException) { throw failed(e.message ?: "") }
                val plan = RangeReply.plan(size, offset, status, connection.getHeaderField("Content-Range"))
                when (plan) {
                    RangeReply.Plan.Failed -> throw failed("HTTP $status")
                    RangeReply.Plan.Complete -> { shelf.finishPart(id); return }
                    RangeReply.Plan.Restart -> {
                        if (restarted || offset == 0L) {
                            shelf.discardPart(id)
                            throw ApiError.Server(friendly("The downloaded file is not the one expected; it may have changed at its source."))
                        }
                        shelf.discardPart(id)
                        offset = 0
                        restarted = true
                        continue
                    }
                    RangeReply.Plan.Fresh -> offset = 0
                    RangeReply.Plan.Append -> {}
                }
                val done = copy(id, size, connection, offset, append = plan == RangeReply.Plan.Append)
                // An added model's size (0) is learned from what came.
                if (size > 0 && done != size) throw failed(tr("the connection ended after %lld of %lld bytes.", done, size))
            } finally {
                connection.disconnect()
            }
            shelf.finishPart(id)
            return
        }
    }

    /** A request for `url` from byte `offset`, following redirects (including from http to https, which
     *  HttpURLConnection does not do itself) and keeping the Range header on each hop. */
    private fun connect(url: URL, offset: Long): HttpURLConnection {
        var address = url
        var hops = 0
        while (true) {
            val connection = address.openConnection() as HttpURLConnection
            connection.connectTimeout = 30_000
            connection.readTimeout = 60_000
            connection.instanceFollowRedirects = false
            // The bytes are counted, so they must not be compressed in transit.
            connection.setRequestProperty("Accept-Encoding", "identity")
            RangeReply.header(offset)?.let { connection.setRequestProperty("Range", it) }
            val status = try {
                connection.responseCode
            } catch (e: java.io.IOException) {
                connection.disconnect()
                throw failed(e.message ?: "")
            }
            if (status in 300..399 && hops++ < 8) {
                val next = connection.getHeaderField("Location")
                if (next != null) {
                    connection.disconnect()
                    address = URL(address, next)
                    continue
                }
            }
            return connection
        }
    }

    /** The body into the partial file; answers the file's size afterwards. An interruption keeps what came.
     *  With no `size` (a model the person added) there is no progress to tell, and no more than 4 GB is taken. */
    private suspend fun copy(id: String, size: Long, connection: HttpURLConnection, offset: Long, append: Boolean): Long {
        val part = File(shelf.partPath(id)).also { it.parentFile?.mkdirs() }
        var have = offset
        var shown = -1
        try {
            connection.inputStream.use { input ->
                FileOutputStream(part, append).use { out ->
                    val buffer = ByteArray(1 shl 16)
                    while (true) {
                        kotlin.coroutines.coroutineContext.ensureActive()
                        val n = input.read(buffer)
                        if (n < 0) break
                        out.write(buffer, 0, n)
                        have += n
                        if (size <= 0) {
                            if (have > MAX_ADDED) throw ApiError.Server(friendly("This speech model is larger than 4 GB."))
                        } else {
                            val percent = (have * 100 / size).toInt().coerceAtMost(100)
                            if (percent != shown) {
                                shown = percent
                                scope.launch { if (downloading.containsKey(id)) downloading[id] = percent / 100f }
                            }
                        }
                    }
                }
            }
        } catch (e: java.io.IOException) {
            throw failed(e.message ?: "")
        }
        return have
    }

    fun delete(id: String) {
        try { shelf.delete(id) } catch (e: CoreException) { throw ApiError.Server(e.describe()) }
        // The chosen one gives way to another installed model (the engine's `current`), or to none.
        if (chosen == id) chosen = null
        refresh()
    }

    /** The largest model the person may add (the engine's `MAX_BYTES`). */
    private const val MAX_ADDED = 4L shl 30

    /** The catalog's description in the interface language (the engine's is English); a model the person
     *  added says where it came from. */
    fun about(model: SpeechModelInfo): String {
        if (!model.added) return ABOUT[model.id]?.let { tr(it) } ?: model.about
        val host = runCatching { URL(model.url).host }.getOrNull()
        return if (host.isNullOrEmpty()) tr("Added from a file.") else tr("Added from %@.", host)
    }

    private val ABOUT = mapOf(
        "whisper-tiny" to "The smallest: quick on any device, fine for clear speech, many languages.",
        "whisper-base" to "A good balance of speed and accuracy, many languages.",
        "whisper-small" to "The most accurate on offer, and slower; best on a recent computer or phone.",
        "whisper-tiny-en" to "Tiny and English only: a little more accurate in English than the multilingual one.",
        "whisper-base-en" to "Base size and English only: the best choice for English at a small download.",
    )
}

// MARK: the screen

/** Downloads over this size ask first (as the desktop's). */
private const val LARGE = 100L * 1024 * 1024

/** Settings → Speech recognition: the models, to download, use and delete (the desktop's Speech card). */
@Composable
fun SpeechPage(model: AppModel) {
    val store = SpeechStore
    val context = LocalContext.current
    var deleting by remember { mutableStateOf<SpeechModelInfo?>(null) }
    var asking by remember { mutableStateOf<SpeechModelInfo?>(null) }
    var addingLink by remember { mutableStateOf(false) }
    var importing by remember { mutableStateOf(false) }
    LaunchedEffect(Unit) { store.refresh() }

    fun download(m: SpeechModelInfo) = model.launch {
        try {
            store.download(m)
            model.show(tr("%@ downloaded.", m.name))
        } catch (e: ApiError) {
            // Stopping it is the person's own doing; the rest is told.
            if (e.message != tr("Download cancelled.")) model.show(e.message ?: "")
        }
    }
    // A download on a mobile connection, or a large one, asks first.
    fun start(m: SpeechModelInfo) {
        if (store.metered() || m.size.toLong() - m.partial.toLong() > LARGE) asking = m else download(m)
    }
    val addFile = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri ->
        if (uri != null) model.launch {
            importing = true
            try {
                model.show(tr("%@ added.", store.add(uri)))
            } catch (e: ApiError) {
                model.show(e.message ?: "")
            } finally {
                importing = false
            }
        }
    }

    LazyColumn(Modifier.fillMaxSize()) {
        item {
            Text(
                tr("The model that turns what you say into text for apps that listen through the microphone. Models are downloaded on demand and run on this device: nothing you say leaves it."),
                Modifier.padding(horizontal = 16.dp, vertical = 8.dp), style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
        items(store.models, key = { it.id }) { m ->
            ModelRow(context, m, store.downloading.containsKey(m.id), store.downloading[m.id],
                use = { store.use(m.id) }, download = { start(m) }, stop = { store.cancel(m.id) }, delete = { deleting = m })
            HorizontalDivider(Modifier.padding(horizontal = 16.dp))
        }
        item {
            ListItem(modifier = Modifier.clickable { addingLink = true }, leadingContent = { Icon(Icons.Default.Add, contentDescription = null) },
                headlineContent = { Text(tr("Add from a link…")) })
            ListItem(modifier = Modifier.clickable(enabled = !importing) { addFile.launch(arrayOf("*/*")) },
                leadingContent = { Icon(Icons.Default.Add, contentDescription = null) },
                headlineContent = { Text(tr("Add from a file…")) },
                supportingContent = if (importing) ({ LinearProgressIndicator(Modifier.fillMaxWidth()) }) else null)
            Text(
                if (store.diskUsed > 0) tr("%@ used on this device", Formatter.formatShortFileSize(context, store.diskUsed)) else tr("No models downloaded."),
                Modifier.padding(horizontal = 16.dp, vertical = 8.dp), style = MaterialTheme.typography.bodyMedium,
            )
            Text(
                tr("Spoken voices (apps that talk) come from your system, not from here. The models are OpenAI's Whisper, under the MIT license."),
                Modifier.padding(horizontal = 16.dp, vertical = 4.dp), style = MaterialTheme.typography.bodySmall,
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
                    Text(tr("The address of a Whisper model: a whisper.cpp .bin file."))
                    OutlinedTextField(
                        link, { link = it }, Modifier.padding(top = 12.dp), singleLine = true, placeholder = { Text("https://…") },
                        keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Uri, autoCorrectEnabled = false),
                    )
                }
            },
            confirmButton = {
                TextButton(onClick = {
                    addingLink = false
                    // A link's model is downloaded at once.
                    try {
                        val m = store.add(link)
                        if (!m.installed && !store.downloading.containsKey(m.id)) start(m)
                    } catch (e: ApiError) {
                        model.show(e.message ?: "")
                    }
                }) { Text(tr("Add")) }
            },
            dismissButton = { TextButton(onClick = { addingLink = false }) { Text(tr("Cancel")) } },
        )
    }

    asking?.let { m ->
        val left = Formatter.formatShortFileSize(context, m.size.toLong() - m.partial.toLong())
        AlertDialog(
            onDismissRequest = { asking = null },
            title = { Text(tr("Download “%@”?", m.name)) },
            text = {
                // An added model's size is not known before it has come.
                Text(when {
                    !store.metered() -> tr("%@ is %@. Download it?", m.name, left)
                    m.size > 0uL -> tr("You are on a mobile or metered connection. %@ may use your data plan. Download anyway?", left)
                    else -> tr("You are on a mobile or metered connection. This download may use your data plan. Download anyway?")
                })
            },
            confirmButton = { TextButton(onClick = { asking = null; download(m) }) { Text(tr("Download")) } },
            dismissButton = { TextButton(onClick = { asking = null }) { Text(tr("Cancel")) } },
        )
    }

    deleting?.let { m ->
        // A model the person added leaves the list; one from the catalog only leaves the device.
        AlertDialog(
            onDismissRequest = { deleting = null },
            title = { Text(if (m.added) tr("Remove %@ from the list and delete its files?", m.name) else tr("Delete “%@”?", m.name)) },
            text = if (m.added) null else ({ Text(tr("The file is removed from this device; you can download it again.")) }),
            confirmButton = {
                TextButton(onClick = {
                    deleting = null
                    try { store.delete(m.id) } catch (e: ApiError) { model.show(e.message ?: "") }
                }) { Text(if (m.added) tr("Remove") else tr("Delete"), color = MaterialTheme.colorScheme.error) }
            },
            dismissButton = { TextButton(onClick = { deleting = null }) { Text(tr("Cancel")) } },
        )
    }
}

@Composable
private fun ModelRow(
    context: Context, m: SpeechModelInfo, downloading: Boolean, fraction: Float?,
    use: () -> Unit, download: () -> Unit, stop: () -> Unit, delete: () -> Unit,
) {
    Column(Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 10.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Text(m.name, style = MaterialTheme.typography.titleMedium)
            if (m.current) {
                Text(tr("In use"), Modifier.padding(start = 8.dp), style = MaterialTheme.typography.labelMedium,
                    fontWeight = FontWeight.SemiBold, color = MaterialTheme.colorScheme.primary)
            }
            Spacer(Modifier.weight(1f).width(8.dp))
            when {
                downloading -> OutlinedButton(onClick = stop) { Text(tr("Cancel")) }
                m.current -> {}
                m.installed -> Button(onClick = use) { Text(tr("Use")) }
                m.url.isEmpty() -> {}
                m.partial > 0uL && m.size > 0uL -> OutlinedButton(onClick = download) {
                    Text(tr("Resume (%lld%%)", (m.partial.toLong() * 100 / m.size.toLong()).coerceIn(0, 99)))
                }
                // An added model's size is not known before it has come.
                m.size == 0uL -> OutlinedButton(onClick = download) { Text(tr("Download")) }
                else -> OutlinedButton(onClick = download) { Text(tr("Download (%@)", Formatter.formatShortFileSize(context, m.size.toLong()))) }
            }
            if ((m.installed || m.partial > 0uL || m.added) && !downloading) {
                IconButton(onClick = delete) { Icon(Icons.Default.Delete, contentDescription = if (m.added) tr("Remove") else tr("Delete")) }
            }
        }
        val detail = listOf(
            if (m.size > 0uL) Formatter.formatShortFileSize(context, m.size.toLong()) else "",
            when (m.languages) { "" -> ""; "en" -> tr("English only"); else -> tr("Multilingual") },
            m.license,
        ).filter { it.isNotEmpty() }.joinToString(" · ")
        Text(SpeechStore.about(m), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
        if (detail.isNotEmpty()) Text(detail, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
        if (downloading) {
            if (fraction != null) LinearProgressIndicator(progress = { fraction }, Modifier.fillMaxWidth())
            else LinearProgressIndicator(Modifier.fillMaxWidth())
        }
    }
}
