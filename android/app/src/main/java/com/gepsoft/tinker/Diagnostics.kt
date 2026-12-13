package com.gepsoft.tinker

import android.content.Context
import android.os.Build
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.ListItem
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlinx.coroutines.delay
import org.json.JSONObject
import uniffi.tinker_ffi.DebugEntry
import uniffi.tinker_ffi.debugClear
import uniffi.tinker_ffi.debugEntries
import uniffi.tinker_ffi.debugIsRecording
import uniffi.tinker_ffi.debugNote
import uniffi.tinker_ffi.debugSetRecording
import uniffi.tinker_ffi.takeEngineReports
import java.io.File
import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale

// What helps find problems, as on the desktop (Diagnostics.swift): error reports
// sent to the server (src-tauri/src/report.rs, `POST /v1/errors`) and the debug
// log (/debug) of what the engine did. Reports carry only the error, where it
// happened, the app's version and the system; Settings can turn them off.

/** Errors waiting to be sent. Anything may add one (from any thread); the app sends them when a request ends. */
object ErrorReports {
    /** A run sends at most this many, each distinct one once. */
    private const val MAX_PER_RUN = 20
    private data class Report(val kind: String, val message: String, val context: String)
    private val queue = mutableListOf<Report>()
    private val seen = mutableSetOf<String>()

    fun enabled(context: Context) = context.getSharedPreferences("tinker", Context.MODE_PRIVATE).getBoolean("errorReports", true)

    fun setEnabled(context: Context, on: Boolean) =
        context.getSharedPreferences("tinker", Context.MODE_PRIVATE).edit().putBoolean("errorReports", on).apply()

    @Synchronized
    fun add(kind: String, message: String, context: String = "") {
        if (message.isEmpty()) return
        val key = "$kind|$message"
        if (key in seen || seen.size >= MAX_PER_RUN) return
        seen += key
        queue += Report(kind, message, context)
    }

    @Synchronized
    private fun take(): List<Report> = queue.toList().also { queue.clear() }

    /** Send what is waiting, with what the engine reported. */
    suspend fun flush(model: AppModel) {
        for (r in takeEngineReports()) add(r.kind, r.message, r.context)
        val batch = take()
        if (batch.isEmpty() || !enabled(model.getApplication())) return
        val client = model.client ?: return
        val os = "Android ${Build.VERSION.RELEASE} (${Build.MANUFACTURER} ${Build.MODEL})"
        for (r in batch) {
            debugNote("error", "${r.kind}: ${r.message}", r.context)
            val body = JSONObject().put("kind", r.kind).put("message", r.message.take(4000)).put("context", r.context.take(4000))
                .put("stack", "").put("app_version", BuildConfigVersion.name).put("os", os)
            runCatching { client.request("v1/errors", "POST", body.toString(), auth = true) }
        }
    }
}

// MARK: the debug log

/** Settings → Debug log. */
@Composable
fun DebugLogView() {
    val context = LocalContext.current
    var entries by remember { mutableStateOf(debugEntries(0u)) }
    var recording by remember { mutableStateOf(debugIsRecording()) }
    var open by remember { mutableStateOf<DebugEntry?>(null) }
    // Keep up while it is open.
    LaunchedEffect(Unit) {
        while (true) {
            val more = debugEntries(entries.lastOrNull()?.id ?: 0u)
            if (more.isNotEmpty()) entries = entries + more
            delay(1000)
        }
    }
    open?.let { e ->
        Column(Modifier.fillMaxSize()) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                TextButton(onClick = { open = null }) { Text("‹ Log") }
                Text(e.kind, fontWeight = FontWeight.SemiBold)
            }
            SelectionContainer {
                Text(
                    e.detail.ifEmpty { e.summary },
                    Modifier.fillMaxSize().verticalScroll(rememberScrollState()).horizontalScroll(rememberScrollState()).padding(16.dp),
                    fontFamily = FontFamily.Monospace, fontSize = 12.sp,
                )
            }
        }
        return
    }
    LazyColumn(Modifier.fillMaxSize()) {
        item {
            ListItem(
                modifier = Modifier.clickable { recording = !recording; debugSetRecording(recording) },
                headlineContent = { Text(tr("Record model requests")) },
                trailingContent = { Switch(recording, { recording = it; debugSetRecording(it) }) },
            )
            Text(
                tr("While on, every request to the model and everything it streams back is kept here (in memory, the last 2000 entries) until the app quits. Errors are always kept."),
                Modifier.padding(horizontal = 16.dp), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
            Row(Modifier.padding(horizontal = 8.dp)) {
                TextButton(onClick = { share(context, entries) }, enabled = entries.isNotEmpty()) { Text(tr("Share the log")) }
                TextButton(onClick = { debugClear(); entries = emptyList() }, enabled = entries.isNotEmpty()) { Text(tr("Clear the log")) }
            }
            HorizontalDivider()
        }
        if (entries.isEmpty()) item {
            Box(Modifier.fillMaxWidth().padding(32.dp), Alignment.Center) {
                Text(tr("Nothing recorded") + ". " + tr("Turn on Record model requests, then send a request."), color = MaterialTheme.colorScheme.onSurfaceVariant)
            }
        }
        items(entries.reversed(), key = { it.id.toLong() }) { e ->
            val bad = e.kind == "error" || e.kind == "report"
            ListItem(
                modifier = Modifier.clickable { open = e },
                overlineContent = {
                    Row {
                        Text(e.kind, Modifier.weight(1f), fontWeight = FontWeight.Bold,
                            color = if (bad) MaterialTheme.colorScheme.error else MaterialTheme.colorScheme.onSurfaceVariant)
                        Text(time.format(Date((e.time * 1000).toLong())))
                    }
                },
                headlineContent = { Text(e.summary, fontFamily = FontFamily.Monospace, fontSize = 12.sp, maxLines = 2, overflow = TextOverflow.Ellipsis) },
            )
        }
    }
}

private val time = SimpleDateFormat("HH:mm:ss", Locale.getDefault())

private fun share(context: Context, entries: List<DebugEntry>) {
    val iso = SimpleDateFormat("yyyy-MM-dd'T'HH:mm:ssXXX", Locale.ROOT)
    val text = entries.joinToString("\n") { e -> "[${iso.format(Date((e.time * 1000).toLong()))}] ${e.kind}: ${e.summary}\n${e.detail}\n" }
    val dir = File(context.cacheDir, "export").apply { mkdirs() }
    val file = File(dir, "tinker-debug-log.txt").apply { writeText(text) }
    shareFile(context, file, "text/plain")
}
