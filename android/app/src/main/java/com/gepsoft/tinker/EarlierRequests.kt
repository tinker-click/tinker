package com.gepsoft.tinker

import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.KeyboardArrowDown
import androidx.compose.material.icons.filled.KeyboardArrowUp
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import org.json.JSONArray
import java.util.Locale
import kotlin.math.roundToInt

// /prompts-show (EarlierRequests in CommandViews.swift): every earlier request as a
// conversation, its first request with its follow-ups, each with what its latest
// turn took; tap one to put it in the message box, hold it to copy or delete it.

/** What the latest turn of a request took, and the model that answered (none for one
 *  served from the library). */
class RequestCost(val ms: Int, val tokens: Int, val model: String?) {
    /** `(1.2 s / 3.4 ttk / model)`, as the desktop's /prompts-show shows it. */
    val summary: String
        get() {
            val s = maxOf(0, ms) / 1000.0
            val r = s.roundToInt()
            val time = when {
                s < 10 -> String.format(Locale.ROOT, "%.1f s", s)
                s < 60 -> "$r s"
                else -> String.format(Locale.ROOT, "%d min %02d s", r / 60, r % 60)
            }
            val ttk = if (tokens < 50) "0 tk" else String.format(Locale.ROOT, "%.1f ttk", tokens / 1000.0)
            return "($time / $ttk${model?.let { " / $it" } ?: ""})"
        }
}

/** A first request, its follow-ups in the order they were asked, and what each cost. */
data class RequestThread(val text: String, val followUps: List<String>, val costs: Map<String, RequestCost>)

/** Every earlier request, newest conversation first (`prompt_threads`). */
suspend fun AppModel.requestThreads(): List<RequestThread> {
    val list = runCatching { call { it.rpcJson("prompt_threads", 500) } as? JSONArray }.getOrNull() ?: return emptyList()
    return List(list.length()) { list.optJSONObject(it) }.mapNotNull { t ->
        val text = t?.optStringOrNull("text") ?: return@mapNotNull null
        val costs = t.optJSONObject("costs")?.let { c ->
            c.keys().asSequence().mapNotNull { k ->
                val o = c.optJSONObject(k) ?: return@mapNotNull null
                k to RequestCost(o.optInt("ms"), o.optInt("tokens"), if (o.isNull("model")) null else o.optString("model"))
            }.toMap()
        } ?: emptyMap()
        val follows = t.optJSONArray("follow_ups")?.let { a -> List(a.length()) { a.optString(it) } } ?: emptyList()
        RequestThread(text, follows, costs)
    }
}

@Composable
internal fun ColumnScope.EarlierRequests(model: AppModel, session: StageSession?) {
    var threads by remember { mutableStateOf<List<RequestThread>?>(null) }
    // First requests whose follow-ups are shown.
    var open by remember { mutableStateOf(emptySet<String>()) }
    var search by remember { mutableStateOf("") }
    LaunchedEffect(Unit) { threads = model.requestThreads() }
    OutlinedTextField(
        search, { search = it }, Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 4.dp),
        singleLine = true, placeholder = { Text(tr("Search")) }, shape = RoundedCornerShape(12.dp),
    )
    val q = search.trim()
    val hit = { s: String -> q.isEmpty() || s.contains(q, ignoreCase = true) }
    // Searching opens the conversations whose follow-ups match.
    data class Shown(val thread: RequestThread, val follows: List<String>, val expanded: Boolean)
    val shown = (threads ?: emptyList()).mapNotNull { t ->
        val rootHit = hit(t.text)
        val follows = if (rootHit) t.followUps else t.followUps.filter(hit)
        if (!rootHit && follows.isEmpty()) null
        else Shown(t, follows, follows.isNotEmpty() && (t.text in open || !rootHit))
    }
    // Forget a request here and in the library (a first request with its follow-ups).
    val forget = { p: String, thread: RequestThread? ->
        model.launch {
            if (runCatching { model.call { it.rpcJson("delete_prompt", p, thread != null) } }.isFailure) return@launch
            val gone = thread?.let { listOf(p) + it.followUps } ?: listOf(p)
            threads = threads?.filter { it.text !in gone }?.map { it.copy(followUps = it.followUps.filter { f -> f !in gone }) }
        }
    }
    val pick = { p: String ->
        session?.draft = p
        model.workbench.commandSheet = null
    }
    Box(Modifier.fillMaxWidth().weight(1f)) {
        when {
            threads == null -> CircularProgressIndicator(Modifier.align(Alignment.Center))
            shown.isEmpty() -> Text(tr("No requests"), Modifier.align(Alignment.Center), color = MaterialTheme.colorScheme.onSurfaceVariant)
            else -> LazyColumn(Modifier.fillMaxSize()) {
                for (item in shown) {
                    val t = item.thread
                    item(key = "t-${t.text}") {
                        RequestRow(model, t.text, t.costs[t.text], t, item.follows.size, item.expanded, pick, forget) {
                            open = if (t.text in open) open - t.text else open + t.text
                        }
                    }
                    if (item.expanded) items(item.follows, key = { "f-${t.text}-$it" }) { f ->
                        Box(Modifier.padding(start = 24.dp)) { RequestRow(model, f, t.costs[f], null, 0, false, pick, forget) {} }
                    }
                }
            }
        }
    }
    Text(
        tr("Tap a request to put it in the message box; hold it to copy or delete it."),
        Modifier.padding(horizontal = 16.dp, vertical = 8.dp), style = MaterialTheme.typography.bodySmall,
        color = MaterialTheme.colorScheme.onSurfaceVariant,
    )
}

/** One request: what its latest turn took and the model that answered, then the text.
 *  A first request shows how many follow-ups it has; tap the arrow for them. */
@OptIn(androidx.compose.foundation.ExperimentalFoundationApi::class)
@Composable
private fun RequestRow(
    model: AppModel, p: String, cost: RequestCost?, thread: RequestThread?, count: Int, expanded: Boolean,
    pick: (String) -> Unit, forget: (String, RequestThread?) -> Unit, toggle: () -> Unit,
) {
    val context = LocalContext.current
    var menu by remember { mutableStateOf(false) }
    Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
        Box(Modifier.weight(1f)) {
            Column(
                Modifier.fillMaxWidth().combinedClickable(onClick = { pick(p) }, onLongClick = { menu = true })
                    .padding(horizontal = 16.dp, vertical = 10.dp),
                verticalArrangement = Arrangement.spacedBy(2.dp),
            ) {
                cost?.let { Text(it.summary, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant) }
                Text(p, maxLines = 3, overflow = TextOverflow.Ellipsis)
            }
            DropdownMenu(menu, { menu = false }) {
                DropdownMenuItem(text = { Text(tr("Copy")) }, onClick = {
                    menu = false
                    (context.getSystemService(Context.CLIPBOARD_SERVICE) as ClipboardManager).setPrimaryClip(ClipData.newPlainText("Tinker", p))
                    model.show(tr("Copied."))
                })
                DropdownMenuItem(
                    text = {
                        Text(if (thread?.followUps?.isNotEmpty() == true) tr("Delete with its follow-ups") else tr("Delete"),
                            color = MaterialTheme.colorScheme.error)
                    },
                    onClick = { menu = false; forget(p, thread) },
                )
            }
        }
        if (count > 0) {
            val label = if (expanded) tr("Hide follow-ups") else tr("Show follow-ups")
            Row(
                Modifier.clickable(onClick = toggle).padding(horizontal = 12.dp, vertical = 10.dp).semantics { contentDescription = label },
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Text("$count", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                Icon(if (expanded) Icons.Default.KeyboardArrowUp else Icons.Default.KeyboardArrowDown, contentDescription = null,
                    tint = MaterialTheme.colorScheme.onSurfaceVariant)
            }
        }
    }
    HorizontalDivider(Modifier.padding(horizontal = 16.dp))
}
