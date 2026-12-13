package com.gepsoft.tinker

import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Add
import androidx.compose.material.icons.filled.Check
import androidx.compose.material.icons.filled.Close
import androidx.compose.material.icons.filled.MoreVert
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.ListItem
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.unit.dp
import uniffi.tinker_ffi.CoreException
import uniffi.tinker_ffi.PromptBlock
import uniffi.tinker_ffi.PromptEntry
import uniffi.tinker_ffi.PromptPart
import uniffi.tinker_ffi.environmentSection
import uniffi.tinker_ffi.promptMarkers

// The system prompt library (Prompts.swift, the desktop's `/prompt-select-system`): the
// built-in guides and the person's own prompts. The default one starts every request;
// the section about the device is always added after it. A prompt is never edited as a
// whole: it is put together on every request from its parts (`tinker_core::blocks`),
// each a block as it is, a block with the person's own text, or text of their own.
// Settings shows these screens (its `Page`s).

/** The library: the checked one is sent with every request; tap one to read or edit
 *  it; its menu sets it in use, copies, renames or deletes it. */
@Composable
internal fun PromptList(model: AppModel, open: (Page) -> Unit) {
    val config = model.config
    val entries = remember(config.promptRevision) { config.prompts.list() }
    var creating by remember { mutableStateOf(false) }
    var copying by remember { mutableStateOf<PromptEntry?>(null) }
    var renaming by remember { mutableStateOf<PromptEntry?>(null) }
    var name by remember { mutableStateOf("") }
    // The prompt mode: only the parts a request needs (experimental), or all of them.
    var auto by remember { mutableStateOf(false) }
    // With the automatic prompt: review the parts it picked before each request.
    var reviewParts by remember { mutableStateOf(false) }
    LaunchedEffect(Unit) {
        auto = model.autoPrompt()
        reviewParts = model.reviewParts()
    }
    val change = { work: () -> Unit ->
        try {
            config.changePrompts { work() }
        } catch (e: CoreException) {
            model.show(e.describe())
        }
    }
    // A new prompt or a copy, opened in the editor.
    val create = { make: () -> String ->
        try {
            open(Page.Prompt(config.changePrompts { make() }))
        } catch (e: CoreException) {
            model.show(e.describe())
        }
    }
    LazyColumn(Modifier.fillMaxSize().padding(horizontal = 12.dp)) {
        item(key = "mode") {
            ListItem(
                modifier = Modifier.clickable { auto = !auto; model.launch { model.setAutoPrompt(auto) } },
                headlineContent = { Text(tr("Automatic prompt")) },
                trailingContent = { Switch(auto, { on -> auto = on; model.launch { model.setAutoPrompt(on) } }) },
            )
            Note(tr("The prompt clarifier composes each request's prompt from only the parts and tools it needs. Off: the whole prompt is sent with every request."))
            if (auto) {
                ListItem(
                    modifier = Modifier.clickable { reviewParts = !reviewParts; model.launch { model.setReviewParts(reviewParts) } },
                    headlineContent = { Text(tr("Review the prompt parts before each request")) },
                    supportingContent = { Text(tr("Off by default, and only with the automatic prompt. When on, every request you send first shows the parts of the prompt the prompt clarifier picked for it, then the ones it left out, and you can turn any of them on or off for that request.")) },
                    trailingContent = { Switch(reviewParts, { on -> reviewParts = on; model.launch { model.setReviewParts(on) } }) },
                )
            }
            HorizontalDivider(Modifier.padding(horizontal = 16.dp, vertical = 8.dp))
        }
        items(entries, key = { it.id }) { e ->
            var menu by remember { mutableStateOf(false) }
            ListItem(
                modifier = Modifier.clip(RoundedCornerShape(12.dp)).clickable { open(Page.Prompt(e.id)) },
                leadingContent = {
                    Box(Modifier.width(24.dp)) {
                        if (e.isDefault) Icon(Icons.Default.Check, contentDescription = tr("In use"), tint = MaterialTheme.colorScheme.primary)
                    }
                },
                headlineContent = { Text(e.name) },
                supportingContent = {
                    Text(
                        listOfNotNull(if (e.builtin) tr("Built in") else tr("Yours"), tr("edited").takeIf { e.edited }, tr("%u characters", e.chars)).joinToString(" · "),
                        style = MaterialTheme.typography.bodySmall,
                    )
                },
                trailingContent = {
                    Box {
                        IconButton(onClick = { menu = true }) { Icon(Icons.Default.MoreVert, contentDescription = tr("More")) }
                        DropdownMenu(menu, { menu = false }) {
                            if (!e.isDefault) DropdownMenuItem(text = { Text(tr("Use")) }, onClick = { menu = false; change { config.prompts.setDefault(e.id) } })
                            DropdownMenuItem(text = { Text(tr("Duplicate…")) }, onClick = { menu = false; name = ""; copying = e })
                            if (!e.builtin) {
                                DropdownMenuItem(text = { Text(tr("Rename…")) }, onClick = { menu = false; name = e.name; renaming = e })
                                DropdownMenuItem(
                                    text = { Text(tr("Delete"), color = MaterialTheme.colorScheme.error) },
                                    onClick = { menu = false; change { config.prompts.delete(e.id) } },
                                )
                            }
                        }
                    }
                },
            )
        }
        item {
            TextButton(onClick = { name = ""; creating = true }, Modifier.padding(top = 8.dp)) {
                Icon(Icons.Default.Add, contentDescription = null)
                Spacer(Modifier.width(6.dp))
                Text(tr("New prompt"))
            }
            Note(tr("The checked prompt is sent with every request. Tap one to read or edit it."))
            Header(tr("Added after it"))
            Text(
                environmentSection(device(model)),
                Modifier.padding(horizontal = 16.dp), style = MaterialTheme.typography.bodySmall.copy(fontFamily = FontFamily.Monospace),
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
    }
    if (creating) {
        NameDialog(
            tr("New prompt"),
            tr("It starts with the usual parts: who the assistant is, how it responds and builds, its tools, themes and design systems. Add, change or take out parts as you like."),
            name, { name = it }, { creating = false },
        ) { create { config.prompts.createNew(name) } }
    }
    copying?.let { from ->
        NameDialog(tr("Copy"), tr("It starts as a copy of %@.", from.name), name, { name = it }, { copying = null }) {
            create { config.prompts.copy(from.id, name) }
        }
    }
    renaming?.let { e ->
        AlertDialog(
            onDismissRequest = { renaming = null },
            title = { Text(tr("Rename")) },
            text = { OutlinedTextField(name, { name = it }, singleLine = true, label = { Text(tr("Name")) }) },
            confirmButton = { TextButton(onClick = { renaming = null; change { config.prompts.rename(e.id, name) } }) { Text(tr("Rename")) } },
            dismissButton = { TextButton(onClick = { renaming = null }) { Text(tr("Cancel")) } },
        )
    }
}

/** Naming a new prompt: `about` says what it starts with. */
@Composable
private fun NameDialog(title: String, about: String, name: String, setName: (String) -> Unit, close: () -> Unit, create: () -> Unit) {
    AlertDialog(
        onDismissRequest = close,
        title = { Text(title) },
        text = {
            Column {
                Text(about)
                OutlinedTextField(name, setName, singleLine = true, label = { Text(tr("Name")) }, modifier = Modifier.padding(top = 8.dp))
            }
        },
        confirmButton = { TextButton(onClick = { close(); create() }) { Text(tr("Create")) } },
        dismissButton = { TextButton(onClick = close) { Text(tr("Cancel")) } },
    )
}

private fun device(model: AppModel) = if (model.wideScreen) "Android tablet" else "Android phone"

private fun copyText(context: Context, text: String) {
    (context.getSystemService(Context.CLIPBOARD_SERVICE) as ClipboardManager).setPrimaryClip(ClipData.newPlainText("Tinker", text))
}

// MARK: a prompt as its parts

/** The heading a text starts with, and its level (0 for none), for a part whose text was just changed. */
private fun heading(text: String): Pair<String?, UInt> {
    val first = text.substringBefore('\n')
    val hashes = first.takeWhile { it == '#' }.length
    if (hashes !in 1..6 || first.getOrNull(hashes) != ' ') return null to 0u
    return first.drop(hashes).trim() to hashes.toUInt()
}

/**
 * One prompt being edited, as its parts, kept by its Settings page while the screens
 * of a part, the blocks and the prompt as sent are open over it. Saved when one of
 * them closes; a built-in prompt left as it came follows updates to it.
 */
class PromptDraft(val id: String) {
    /** A part, with an identity of its own for the list. */
    class Row(val key: Long, val part: PromptPart)

    val rows = mutableStateListOf<Row>()
    var blocks by mutableStateOf<List<PromptBlock>>(emptyList()); private set
    private var dirty = false
    private var loaded = false
    private var next = 0L

    /** The parts as saved; `again` reads them even when they are loaded already. */
    fun load(config: ModelConfig, again: Boolean = false) {
        if (loaded && !again) return
        loaded = true
        blocks = config.prompts.blocks()
        rows.clear()
        rows.addAll(config.prompts.parts(id).map { Row(next++, it) })
        dirty = false
    }

    val text get() = rows.joinToString("") { it.part.text }

    fun part(key: Long) = rows.firstOrNull { it.key == key }?.part

    fun blockText(id: String) = blocks.firstOrNull { it.id == id }?.text

    /** A part's text changed: whether it still is its block's, and its heading, follow. */
    fun set(new: String, key: Long) {
        val i = rows.indexOfFirst { it.key == key }
        if (i < 0 || rows[i].part.text == new) return
        val (title, level) = heading(new)
        val edited = rows[i].part.block?.let(::blockText)?.let { it != new } ?: false
        rows[i] = Row(key, rows[i].part.copy(text = new, edited = edited, title = title, level = level))
        dirty = true
    }

    fun move(key: Long, by: Int) {
        val i = rows.indexOfFirst { it.key == key }
        if (i < 0 || i + by !in rows.indices) return
        rows.add(i + by, rows.removeAt(i))
        dirty = true
    }

    fun remove(key: Long) {
        rows.removeAll { it.key == key }
        dirty = true
    }

    fun add(b: PromptBlock) {
        rows.add(Row(next++, PromptPart(b.id, b.text, false, b.title, b.level)))
        dirty = true
    }

    /** A part of the person's own, empty but for its heading; returns its key. */
    fun newPart(): Long {
        val title = tr("New part")
        rows.add(Row(next, PromptPart(null, "# $title\n\n", false, title, 1u)))
        dirty = true
        return next++
    }

    fun save(model: AppModel) {
        if (!dirty) return
        try {
            model.config.changePrompts { it.saveParts(id, rows.map { r -> r.part }) }
            dirty = false
        } catch (e: CoreException) {
            model.show(e.describe())
        }
    }

    /** The title of a part's screen. */
    fun partTitle(key: Long) = tr("Part · %@", part(key)?.let { heading(it.text).first } ?: tr("Text before the first heading"))
}

/** A part's block (or "your own text"), whether it was edited, and its length. */
private fun details(block: String?, edited: Boolean, chars: Int) =
    listOfNotNull(block ?: tr("your own text"), tr("edited").takeIf { edited }, tr("%lld characters", chars)).joinToString(" · ")

/** What the model gets: the parts, then the section about the device. */
private fun sent(model: AppModel, draft: PromptDraft) = draft.text.trim() + "\n\n" + environmentSection(device(model))

/** One prompt as its parts: move, edit, add and take out parts, or bring an edited
 *  block back to the built-in one. Saved when you leave. */
@Composable
internal fun PromptEditor(model: AppModel, draft: PromptDraft, open: (Page) -> Unit) {
    val config = model.config
    val id = draft.id
    remember(id) { draft.load(config); true }
    val builtin = remember(id) { config.prompts.builtinText(id) }
    val isDefault = remember(id, config.promptRevision) { config.prompts.defaultId() == id }
    DisposableEffect(id) { onDispose { draft.save(model) } }
    val text = draft.text
    LazyColumn(Modifier.fillMaxSize().padding(horizontal = 12.dp), contentPadding = PaddingValues(bottom = 24.dp)) {
        items(draft.rows, key = { it.key }) { r ->
            val p = r.part
            var menu by remember { mutableStateOf(false) }
            ListItem(
                modifier = Modifier.clip(RoundedCornerShape(12.dp)).clickable { open(Page.Part(draft, r.key)) },
                headlineContent = {
                    Text(p.title ?: tr("Text before the first heading"), Modifier.padding(start = (14 * (p.level.toInt() - 1).coerceAtLeast(0)).dp))
                },
                supportingContent = {
                    Text(details(p.block, p.edited, p.text.length), Modifier.padding(start = (14 * (p.level.toInt() - 1).coerceAtLeast(0)).dp),
                        style = MaterialTheme.typography.bodySmall)
                },
                trailingContent = {
                    Box {
                        IconButton(onClick = { menu = true }) { Icon(Icons.Default.MoreVert, contentDescription = tr("More")) }
                        DropdownMenu(menu, { menu = false }) {
                            DropdownMenuItem(text = { Text(tr("Edit")) }, onClick = { menu = false; open(Page.Part(draft, r.key)) })
                            val original = p.block?.let(draft::blockText)
                            if (p.edited && original != null) {
                                DropdownMenuItem(text = { Text(tr("Use built-in")) }, onClick = { menu = false; draft.set(original, r.key) })
                            }
                            val i = draft.rows.indexOf(r)
                            if (i > 0) DropdownMenuItem(text = { Text(tr("Move up")) }, onClick = { menu = false; draft.move(r.key, -1) })
                            if (i < draft.rows.size - 1) DropdownMenuItem(text = { Text(tr("Move down")) }, onClick = { menu = false; draft.move(r.key, 1) })
                            DropdownMenuItem(
                                text = { Text(tr("Remove"), color = MaterialTheme.colorScheme.error) },
                                onClick = { menu = false; draft.remove(r.key) },
                            )
                        }
                    }
                },
            )
        }
        item {
            Note(tr("The prompt is put together from these parts, in order, for every request. Blocks you use as they are get the improvements of new versions; edited ones keep your text."))
            ListItem(
                modifier = Modifier.clickable { open(Page.Blocks(draft)) },
                leadingContent = { Icon(Icons.Default.Add, contentDescription = null) },
                headlineContent = { Text(tr("Add block")) },
            )
            ListItem(
                modifier = Modifier.clickable { open(Page.Part(draft, draft.newPart())) },
                leadingContent = { Icon(Icons.Default.Add, contentDescription = null) },
                headlineContent = { Text(tr("New part")) },
            )
            HorizontalDivider(Modifier.padding(horizontal = 16.dp, vertical = 8.dp))
            val whole = sent(model, draft)
            ListItem(
                modifier = Modifier.clickable { open(Page.Sent(draft)) },
                headlineContent = { Text(tr("The prompt as sent")) },
                supportingContent = { Text(tr("%lld characters · ~%lld tokens", whole.length, whole.length / 4), style = MaterialTheme.typography.bodySmall) },
            )
            Row(Modifier.padding(horizontal = 16.dp, vertical = 4.dp), horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
                if (isDefault) {
                    Icon(Icons.Default.Check, contentDescription = null, tint = MaterialTheme.colorScheme.onSurfaceVariant)
                    Text(tr("Sent with every request"), color = MaterialTheme.colorScheme.onSurfaceVariant)
                } else {
                    OutlinedButton(onClick = {
                        draft.save(model)
                        try {
                            config.changePrompts { it.setDefault(id) }
                        } catch (e: CoreException) {
                            model.show(e.describe())
                        }
                    }) { Text(tr("Use this prompt")) }
                }
            }
            if (builtin != null && text != builtin) {
                TextButton(onClick = {
                    try {
                        config.changePrompts { it.save(id, "") }
                        draft.load(config, again = true)
                    } catch (e: CoreException) {
                        model.show(e.describe())
                    }
                }, Modifier.padding(horizontal = 4.dp)) { Text(tr("Reset to built-in"), color = MaterialTheme.colorScheme.error) }
            }
            Note(tr("Tokens are estimated at about 4 characters each; the model's own count differs a little. In the automatic mode a request gets only the parts it needs."))
        }
    }
}

/** One part's text. Use built-in puts a block's own text back. */
@Composable
internal fun PartEditor(model: AppModel, draft: PromptDraft, key: Long) {
    val part = remember(key) { draft.part(key) }
    // The text as typed is kept here, so the field never lags behind the draft.
    var text by remember(key) { mutableStateOf(part?.text ?: "") }
    val block = part?.block?.let(draft::blockText)
    DisposableEffect(key) { onDispose { draft.save(model) } }
    val change = { new: String -> text = new; draft.set(new, key) }
    // A part of the person's own lists the markers it may hold (`<now/>`…); tapping one adds it.
    val markers = remember(key) {
        if (part?.block != null) emptyList()
        else promptMarkers(device(model), (model.config.resolve() as? Resolved.Ready)?.settings?.model ?: "", model.folders.names)
    }
    Column(Modifier.fillMaxSize().padding(16.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
        OutlinedTextField(
            text, change, Modifier.fillMaxWidth().weight(1f),
            textStyle = MaterialTheme.typography.bodySmall.copy(fontFamily = FontFamily.Monospace),
        )
        Text(details(part?.block, block != null && block != text, text.length), style = MaterialTheme.typography.bodySmall,
            color = MaterialTheme.colorScheme.onSurfaceVariant)
        if (block != null) {
            OutlinedButton(onClick = { change(block) }, enabled = text != block) { Text(tr("Use built-in")) }
        }
        if (markers.isNotEmpty()) {
            Header(tr("Markers"))
            Note(tr("Each request replaces these with what they stand for. Tap one to add it at the end."))
            LazyColumn(Modifier.fillMaxWidth().weight(0.8f)) {
                items(markers, key = { it.name }) { m ->
                    ListItem(
                        modifier = Modifier.clip(RoundedCornerShape(12.dp)).clickable { change(text + "<${m.name}/>") },
                        headlineContent = { Text("<${m.name}/>", fontFamily = FontFamily.Monospace) },
                        supportingContent = {
                            Text(markerDescription(m.name) + " · " + (m.value?.let { tr("now: %@", it) } ?: tr("set by each request")),
                                style = MaterialTheme.typography.bodySmall)
                        },
                    )
                }
            }
        }
    }
}

/** What a marker stands for, in the interface's language. */
private fun markerDescription(name: String) = when (name) {
    "now" -> tr("the date and time, to the minute")
    "date" -> tr("today's date")
    "time" -> tr("the time, in hours and minutes")
    "weekday" -> tr("the day of the week")
    "timezone" -> tr("the time zone, as an offset from UTC")
    "window_count" -> tr("how many windows are on screen (0 when nothing is)")
    "language" -> tr("the interface language")
    "theme" -> tr("the theme the user picked")
    "model" -> tr("the model answering")
    "os" -> tr("the operating system")
    "shell" -> tr("the shell run_command uses")
    "home" -> tr("the home directory")
    "folders" -> tr("the shared folders' names")
    "tools" -> tr("the tools offered to the model")
    else -> name
}

/** The blocks a part can be made from: those the prompt does not have yet first. */
@Composable
internal fun BlockPicker(draft: PromptDraft, back: () -> Unit) {
    var search by remember { mutableStateOf("") }
    val q = search.trim()
    val shown = draft.blocks.filter { q.isEmpty() || it.id.contains(q, ignoreCase = true) || (it.title ?: "").contains(q, ignoreCase = true) }
    val used = draft.rows.mapNotNull { it.part.block }.toSet()
    Column(Modifier.fillMaxSize()) {
        OutlinedTextField(
            search, { search = it }, Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 4.dp),
            singleLine = true, placeholder = { Text(tr("Search")) }, shape = RoundedCornerShape(12.dp),
        )
        LazyColumn(Modifier.fillMaxSize().padding(horizontal = 12.dp)) {
            for (alreadyUsed in listOf(false, true)) {
                val list = shown.filter { (it.id in used) == alreadyUsed }
                if (list.isEmpty()) continue
                item(key = "header-$alreadyUsed") { Header(if (alreadyUsed) tr("In this prompt") else tr("Not in this prompt yet")) }
                items(list, key = { "$alreadyUsed-${it.id}" }) { b ->
                    ListItem(
                        modifier = Modifier.clip(RoundedCornerShape(12.dp)).clickable { draft.add(b); back() },
                        headlineContent = { Text(b.title ?: tr("Text before the first heading")) },
                        supportingContent = {
                            Text((listOf(b.id) + listOfNotNull(b.usedBy.takeIf { it.isNotEmpty() }?.joinToString(", ", "(", ")"))).joinToString(" "),
                                style = MaterialTheme.typography.bodySmall)
                        },
                    )
                }
            }
        }
    }
}

/** The prompt as the model gets it, to read and copy. */
@Composable
internal fun SentPrompt(model: AppModel, draft: PromptDraft) {
    val context = LocalContext.current
    val text = sent(model, draft)
    Column(Modifier.fillMaxSize()) {
        TextButton(onClick = { copyText(context, text); model.show(tr("Copied.")) }, Modifier.padding(horizontal = 8.dp)) { Text(tr("Copy")) }
        SelectionContainer(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(horizontal = 16.dp, vertical = 8.dp)) {
            Text(text, style = MaterialTheme.typography.bodySmall.copy(fontFamily = FontFamily.Monospace))
        }
    }
}
