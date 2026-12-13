package com.gepsoft.tinker

import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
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
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.dp
import org.json.JSONObject

// The document button beside the message box (ui/js/commands/prompts-show.js's cmdAppPrompts): the
// prompts that made the app on screen, first to last, to copy or put back in the message box. A copy
// from the gallery whose owner made the prompts public lists theirs first, credited to them.

/** A row of the list: a prompt (indented when it follows another), or a credit line. */
private sealed interface PromptRow {
    data class Prompt(val text: String, val follow: Boolean) : PromptRow
    data class Credit(val text: String) : PromptRow
}

/** The rows for app `id`; empty when it has no prompts. */
private suspend fun AppModel.appPromptRows(id: Int, fallback: String): List<PromptRow> {
    val versions = call { it.versions(id) }
    val shared = runCatching { call { it.metaGet("shared_prompts.$id") } }.getOrNull()?.let { raw ->
        runCatching { JSONObject(raw) }.getOrNull()
    }?.takeIf { (it.optJSONArray("prompts")?.length() ?: 0) > 0 }
    val sharedPrompts = shared?.optJSONArray("prompts")?.let { a -> (0 until a.length()).map { a.optString(it) } } ?: emptyList()
    val prompts = mutableListOf<String>()
    val first = versions.minOfOrNull { it.version }
    for (v in versions.sortedBy { it.version }) {
        // The copy's first version only repeats the owner's first prompt.
        if (shared != null && v.version == first) continue
        val p = v.request.trim().takeIf { v.kind == "created" || v.kind == "refined" }
        if (!p.isNullOrEmpty() && p != prompts.lastOrNull()) prompts += p
    }
    if (shared == null && prompts.isEmpty()) prompts += fallback.split(" → ").map { it.trim() }.filter { it.isNotEmpty() }
    if (shared == null) return prompts.mapIndexed { i, p -> PromptRow.Prompt(p, i > 0) }
    val by = shared.optString("by")
    return buildList {
        add(PromptRow.Credit(if (by.isNotEmpty()) tr("Prompts by %@", by) else tr("Prompts by the app's owner")))
        sharedPrompts.forEachIndexed { i, p -> add(PromptRow.Prompt(p, i > 0)) }
        if (prompts.isNotEmpty()) {
            add(PromptRow.Credit(tr("Your prompts")))
            prompts.forEach { add(PromptRow.Prompt(it, true)) }
        }
    }
}

@Composable
fun AppPromptsView(model: AppModel, session: StageSession?) {
    val shown = session?.shown
    val id = shown?.appId
    var rows by remember(id) { mutableStateOf<List<PromptRow>?>(null) }
    var error by remember(id) { mutableStateOf<String?>(null) }
    LaunchedEffect(id) {
        if (id == null) return@LaunchedEffect
        try {
            rows = model.appPromptRows(id, model.apps.firstOrNull { it.id == id }?.prompt ?: "")
        } catch (e: ApiError) {
            error = e.message
        }
    }
    val context = LocalContext.current
    val l = rows
    when {
        id == null -> Message(tr("Open an app first."), "")
        error != null -> Message(tr("Could not load the prompts"), error!!, warning = true)
        l == null -> Box(Modifier.fillMaxSize(), Alignment.Center) { CircularProgressIndicator() }
        l.isEmpty() -> Message(tr("No prompts are saved with this app."), "")
        else -> Column(Modifier.fillMaxSize()) {
            val count = l.count { it is PromptRow.Prompt }
            Text(
                if (count == 1) tr("1 prompt, first to last") else tr("%lld prompts, first to last", count),
                Modifier.padding(horizontal = 16.dp, vertical = 4.dp),
                style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
            LazyColumn(Modifier.fillMaxSize()) {
                items(l) { row ->
                    when (row) {
                        is PromptRow.Credit -> Text(
                            row.text, Modifier.padding(start = 16.dp, end = 16.dp, top = 12.dp, bottom = 4.dp),
                            style = MaterialTheme.typography.labelLarge, color = MaterialTheme.colorScheme.primary,
                        )
                        is PromptRow.Prompt -> {
                            Row(
                                Modifier.fillMaxWidth().padding(start = if (row.follow) 32.dp else 16.dp, end = 8.dp, top = 6.dp, bottom = 6.dp),
                                verticalAlignment = Alignment.CenterVertically,
                            ) {
                                Text(row.text, Modifier.weight(1f))
                                TextButton(onClick = {
                                    (context.getSystemService(Context.CLIPBOARD_SERVICE) as ClipboardManager)
                                        .setPrimaryClip(ClipData.newPlainText("Tinker", row.text))
                                    model.show(tr("Copied."))
                                }) { Text(tr("Copy")) }
                                TextButton(onClick = {
                                    session.draft = row.text
                                    model.workbench.commandSheet = null
                                }) { Text(tr("Use")) }
                            }
                            HorizontalDivider(Modifier.padding(horizontal = 16.dp))
                        }
                    }
                }
            }
        }
    }
}

/** The desktop's document icon, for this app's prompts beside the message box. */
val DocumentIcon: androidx.compose.ui.graphics.vector.ImageVector by lazy {
    androidx.compose.ui.graphics.vector.ImageVector.Builder("Prompts", 24.dp, 24.dp, 24f, 24f).addPath(
        androidx.compose.ui.graphics.vector.addPathNodes("M14 3H7a2 2 0 0 0-2 2v14a2 2 0 0 0 2 2h10a2 2 0 0 0 2-2V8zM14 3v5h5M9 13h6M9 17h6"),
        stroke = androidx.compose.ui.graphics.SolidColor(androidx.compose.ui.graphics.Color.Black), strokeLineWidth = 1.8f,
        strokeLineCap = androidx.compose.ui.graphics.StrokeCap.Round, strokeLineJoin = androidx.compose.ui.graphics.StrokeJoin.Round,
    ).build()
}
