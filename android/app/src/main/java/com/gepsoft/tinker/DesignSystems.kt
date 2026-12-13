package com.gepsoft.tinker

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Add
import androidx.compose.material.icons.filled.ArrowDropDown
import androidx.compose.material.icons.filled.Close
import androidx.compose.material.icons.filled.Delete
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.ListItem
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Surface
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
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import org.json.JSONObject
import uniffi.tinker_ffi.CoreException
import uniffi.tinker_ffi.DesignChoice
import uniffi.tinker_ffi.DesignColor
import uniffi.tinker_ffi.DesignFont
import uniffi.tinker_ffi.DesignSystem
import uniffi.tinker_ffi.designChoice
import uniffi.tinker_ffi.designCopyBuiltin
import uniffi.tinker_ffi.designCopyPublic
import uniffi.tinker_ffi.designDelete
import uniffi.tinker_ffi.designKeys
import uniffi.tinker_ffi.designList
import uniffi.tinker_ffi.designPromptSection
import uniffi.tinker_ffi.designPublicList
import uniffi.tinker_ffi.designSave
import uniffi.tinker_ffi.designSetChoice
import uniffi.tinker_ffi.designSetPublic
import uniffi.tinker_ffi.designTool

// Design systems (DesignSystems.swift; the desktop's /design-systems): the ones the model
// writes (`create_design_system`, from a website or a picture) and the built-in ones. The
// account keeps its own in the library's meta entries, as the desktop does (so they
// follow it between devices), together with which one new apps use; the rules are the
// engine's (`tinker_core::design`, ffi/src/design.rs). The selected one goes in the
// system prompt of every request, and the composer asks which one to use from the
// person's second app on. On a server the account's own can be made public, and using
// one other people made public gives the account its own copy.

class DesignSystems {
    /** The account's own design systems, then the built-in ones. */
    var systems by mutableStateOf<List<DesignSystem>>(emptyList()); private set
    /** The ones other people on the server made public. */
    var shared by mutableStateOf<List<DesignSystem>>(emptyList()); private set
    /** Which one new apps use, and whether the composer's question was skipped. */
    var choice by mutableStateOf(DesignChoice(null, false)); private set
    /** The question is answered (or cannot be asked): not asked again this launch. */
    var answered by mutableStateOf(false); private set

    private var own: String? = null
    private var choiceRaw: String? = null

    /** Read the account's entries (fresh, so another device's changes show). */
    suspend fun load(client: ApiClient) {
        val keys = designKeys()
        own = client.metaGet(keys[0])
        choiceRaw = client.metaGet(keys[1])
        refresh()
    }

    private fun refresh() {
        systems = designList(own)
        choice = designChoice(own, choiceRaw)
        if (choice.selected != null || choice.skipped) answered = true
    }

    /** Keep a design system edited in the card; returns its id. */
    suspend fun save(spec: DesignSystem, old: String?, client: ApiClient): String {
        load(client)
        val saved = engine { designSave(own, choiceRaw, old, spec) }
        val keys = designKeys()
        client.metaSet(keys[0], saved.store.own)
        if (saved.store.choice != (choiceRaw ?: "")) client.metaSet(keys[1], saved.store.choice)
        own = saved.store.own
        if (saved.store.choice.isNotEmpty()) choiceRaw = saved.store.choice
        refresh()
        return saved.id
    }

    suspend fun delete(id: String, client: ApiClient) {
        load(client)
        own = designDelete(own, id)
        client.metaSet(designKeys()[0], own ?: "[]")
        refresh()
    }

    /** Select the one new apps use (`selected`; null: stop using one), or skip the question. */
    suspend fun choose(selected: String?, client: ApiClient, skipped: Boolean? = null) {
        load(client)
        val raw = engine { designSetChoice(own, choiceRaw, selected, skipped) }
        client.metaSet(designKeys()[1], raw)
        choiceRaw = raw
        refresh()
    }

    /** Copy a built-in one to the account's own under a new name; returns its id. Nothing is written if the name is taken. */
    suspend fun copyBuiltin(id: String, name: String, client: ApiClient): String {
        load(client)
        val copy = engine { designCopyBuiltin(own, choiceRaw, id, name) }
        client.metaSet(designKeys()[0], copy.store.own)
        own = copy.store.own
        refresh()
        return copy.id
    }

    /** Make one of the account's own public, or private again. */
    suspend fun setPublic(id: String, isPublic: Boolean, client: ApiClient) {
        load(client)
        val raw = engine { designSetPublic(own, id, isPublic) }
        client.metaSet(designKeys()[0], raw)
        own = raw
        refresh()
    }

    /** Fetch the ones other people made public. */
    suspend fun loadPublic(client: ApiClient) {
        // Without their guides, which are long: see `loadPublicOne`.
        shared = designPublicList(client.request("v1/public/design-systems?brief=true", auth = true))
    }

    /** One of those with its guide; null when it no longer is public. A server from before
     *  this has only the whole list (and its guides came with it). */
    suspend fun loadPublicOne(id: String, client: ApiClient): DesignSystem? {
        val (text, status) = client.response("v1/public/design-systems/$id", auth = true, allowMissing = true)
        if (status == 404) {
            shared = designPublicList(client.request("v1/public/design-systems", auth = true))
            return shared.firstOrNull { it.id == id }
        }
        val one = designPublicList("[$text]").firstOrNull() ?: return null
        shared = shared.map { if (it.id == id) one else it }
        return one
    }

    /** Use one other people made public: the account gets its own copy, and new apps use it. Returns its id. */
    suspend fun usePublic(id: String, client: ApiClient): String {
        val spec = loadPublicOne(id, client) ?: throw ApiError.Server(tr("That design system is no longer public."))
        load(client)
        val copy = engine { designCopyPublic(own, choiceRaw, spec) }
        val keys = designKeys()
        client.metaSet(keys[0], copy.store.own)
        client.metaSet(keys[1], copy.store.choice)
        own = copy.store.own
        choiceRaw = copy.store.choice
        refresh()
        return copy.id
    }

    /** The selected design system for the system prompt, or nothing. The list is
     *  only read when one is selected. */
    suspend fun promptSection(client: ApiClient): String {
        val keys = designKeys()
        val raw = runCatching { client.metaGet(keys[1]) }.getOrNull() ?: return ""
        if (runCatching { JSONObject(raw).opt("selected") is String }.getOrDefault(false).not()) return ""
        val list = runCatching { client.metaGet(keys[0]) }.getOrNull()
        return designPromptSection(list, raw)
    }

    /** Keep on the app the design system selected for this turn, replacing the last
     *  turn's: only a built-in or public one's name, as the gallery shows it to everyone
     *  (`tinker_core::design::gallery_name`). If the choice cannot be read the app keeps the one it had. */
    suspend fun record(app: Int, client: ApiClient) {
        runCatching {
            val keys = designKeys()
            val own = client.metaGet(keys[0])
            val selected = designChoice(own, client.metaGet(keys[1])).selected
            val ds = designList(own).firstOrNull { it.id == selected }
            client.setAppDesignSystem(app, ds?.takeIf { it.builtin || it.isPublic }?.name)
        }
    }

    /** The model's `create_design_system` and `get_design_system`. */
    suspend fun runTool(name: String, input: String, client: ApiClient): String {
        val keys = designKeys()
        val result = designTool(client.metaGet(keys[0]), name, input)
        if (result.isError) throw ApiError.Server(result.content)
        result.own?.let { list ->
            client.metaSet(keys[0], list)
            runCatching { load(client) }
        }
        return result.content
    }

    private fun <T> engine(work: () -> T): T = try { work() } catch (e: CoreException) { throw ApiError.Server(e.describe()) }

    companion object {
        /** The model's tools that reach them. */
        val TOOLS = listOf("create_design_system", "get_design_system")
    }
}

/** `create_design_system` and `get_design_system`, for the model. */
suspend fun StageSession.designSystemTool(name: String, args: JSONObject): Any? {
    val text = model.call { model.designs.runTool(name, args.toString(), it) }
    if (name == "create_design_system") model.show(tr("Saved a design system. See /design-systems."))
    return text
}

// MARK: /design-systems

/** The list of design systems, and one of them in the editor. */
@Composable
fun DesignSystemsView(model: AppModel, dismiss: () -> Unit) {
    val designs = model.designs
    var loaded by remember { mutableStateOf(false) }
    var editing by remember { mutableStateOf<String?>(null) }
    var filter by remember { mutableStateOf(DesignFilter.Standard) }
    val showShared = filter == DesignFilter.Shared
    var sharedLoaded by remember { mutableStateOf(false) }
    var sharedFailed by remember { mutableStateOf(false) }
    LaunchedEffect(Unit) {
        runCatching { model.call { designs.load(it) } }
        // Opens where the selected one is.
        if (designs.systems.firstOrNull { it.id == designs.choice.selected }?.builtin == false) filter = DesignFilter.Mine
        loaded = true
    }
    // Fetched afresh each time.
    LaunchedEffect(showShared) {
        if (!showShared) return@LaunchedEffect
        sharedLoaded = false
        sharedFailed = runCatching { model.call { designs.loadPublic(it) } }.isFailure
        sharedLoaded = true
    }
    editing?.let { id ->
        if (id.startsWith("public-")) {
            SharedDesignSystemView(model, id, back = { editing = null }, copied = { copy -> filter = DesignFilter.Mine; editing = copy }, dismiss)
        } else if (designs.systems.firstOrNull { it.id == id }?.builtin == true) {
            BuiltinDesignSystemView(model, id, back = { editing = null }, copied = { copy -> filter = DesignFilter.Mine; editing = copy }, dismiss)
        } else {
            DesignSystemEditor(model, id, back = { editing = null }, dismiss)
        }
        return
    }
    CommandDialog(tr("Design systems"), dismiss) {
        if (loaded) CurrentDesign(designs)
        DesignListPicker(filter, showPublic = !model.onDevice) { filter = it }
        val list = when (filter) {
            DesignFilter.Shared -> designs.shared
            DesignFilter.Standard -> designs.systems.filter { it.builtin }
            DesignFilter.Mine -> designs.systems.filter { !it.builtin }
        }
        Box(Modifier.weight(1f).fillMaxWidth()) {
            when {
                !loaded || (showShared && !sharedLoaded) -> CircularProgressIndicator(Modifier.align(Alignment.Center))
                list.isEmpty() -> Text(
                    when {
                        !showShared -> tr("No design systems")
                        sharedFailed -> tr("The design systems other people shared could not be loaded.")
                        else -> tr("Nobody has made a design system public yet.")
                    },
                    Modifier.align(Alignment.Center).padding(32.dp),
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
                else -> LazyColumn(Modifier.fillMaxSize()) {
                    items(list, key = { it.id }) { ds ->
                        ListItem(
                            modifier = Modifier.clickable { editing = ds.id },
                            headlineContent = {
                                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                                    Text(ds.name, fontWeight = FontWeight.SemiBold, maxLines = 1, overflow = TextOverflow.Ellipsis,
                                        modifier = Modifier.weight(1f, fill = false))
                                    if (ds.id == designs.choice.selected) InUseTag()
                                    if (ds.isPublic) {
                                        Text(
                                            tr("Public"),
                                            Modifier.border(1.dp, MaterialTheme.colorScheme.primary, CircleShape)
                                                .padding(horizontal = 6.dp, vertical = 1.dp),
                                            style = MaterialTheme.typography.labelSmall,
                                        )
                                    }
                                }
                            },
                            supportingContent = {
                                val about = ds.about.ifEmpty { ds.source }
                                // The owner first: the text is cut short when it does not fit.
                                Text(
                                    listOfNotNull(ds.owner?.let { tr("By %@", it) }, about).filter { it.isNotEmpty() }.joinToString(" · "),
                                    maxLines = 2, overflow = TextOverflow.Ellipsis,
                                )
                            },
                            trailingContent = {
                                Row(verticalAlignment = Alignment.CenterVertically) {
                                    Swatches(ds.colors, count = 5)
                                    if (!ds.builtin && !showShared) {
                                        IconButton(onClick = {
                                            model.launch {
                                                try {
                                                    model.call { designs.delete(ds.id, it) }
                                                    model.show(tr("Deleted “%@”.", ds.name))
                                                } catch (e: ApiError) {
                                                    model.show(e.message ?: "")
                                                }
                                            }
                                        }) { Icon(Icons.Default.Delete, contentDescription = tr("Delete"), Modifier.size(20.dp)) }
                                    }
                                }
                            },
                        )
                        HorizontalDivider(Modifier.padding(horizontal = 16.dp))
                    }
                }
            }
        }
        Text(
            tr("Ask the assistant to write one from a website or a picture. The one you select is used for the apps you make."),
            Modifier.fillMaxWidth().padding(horizontal = 24.dp, vertical = 8.dp),
            style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant, textAlign = TextAlign.Center,
        )
    }
}

/** What the list shows: the built-in ones, the account's own, or other people's public ones. */
private enum class DesignFilter {
    Standard, Mine, Shared;

    val label: String
        get() = when (this) {
            Standard -> tr("Default")
            Mine -> tr("My own")
            Shared -> tr("Public")
        }
}

/** Which list shows; other people's are there on a server only (`showPublic`). */
@Composable
private fun DesignListPicker(filter: DesignFilter, showPublic: Boolean, pick: (DesignFilter) -> Unit) {
    var open by remember { mutableStateOf(false) }
    Box(Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 4.dp)) {
        OutlinedButton(onClick = { open = true }, Modifier.fillMaxWidth()) {
            Text(filter.label, Modifier.weight(1f))
            Icon(Icons.Default.ArrowDropDown, contentDescription = tr("Which design systems to show"))
        }
        DropdownMenu(open, { open = false }) {
            for (f in DesignFilter.entries) {
                if (f != DesignFilter.Shared || showPublic) {
                    DropdownMenuItem(text = { Text(f.label) }, onClick = { open = false; pick(f) })
                }
            }
        }
    }
}

/** The one new apps use, at the top so it shows however long the list is, and whichever list shows. */
@Composable
private fun CurrentDesign(designs: DesignSystems) {
    val ds = designs.systems.firstOrNull { it.id == designs.choice.selected }
    Row(
        Modifier.fillMaxWidth().padding(horizontal = 24.dp, vertical = 4.dp),
        verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        if (ds == null) {
            Text(tr("New apps will not use a design system."), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
        } else {
            InUseTag()
            Text(ds.name, Modifier.weight(1f), fontWeight = FontWeight.SemiBold, maxLines = 1, overflow = TextOverflow.Ellipsis)
            Swatches(ds.colors, count = 5)
        }
    }
}

@Composable
private fun InUseTag() {
    Text(
        tr("In use"),
        Modifier.background(MaterialTheme.colorScheme.primary.copy(alpha = 0.18f), CircleShape).padding(horizontal = 6.dp, vertical = 1.dp),
        style = MaterialTheme.typography.labelSmall,
    )
}

/** One design system someone else made public: to read, and to use as a copy of your own. */
@Composable
private fun SharedDesignSystemView(model: AppModel, id: String, back: () -> Unit, copied: (String) -> Unit, dismiss: () -> Unit) {
    val designs = model.designs
    val ds = designs.shared.firstOrNull { it.id == id }
    var error by remember(id) { mutableStateOf<String?>(null) }
    // The list has no guides: only the one being read is fetched.
    LaunchedEffect(id) { runCatching { model.call { designs.loadPublicOne(id, it) } } }

    fun use() {
        model.launch {
            try {
                val copy = model.call { designs.usePublic(id, it) }
                model.show(tr("“%@” is now yours, and new apps use it.", designs.systems.firstOrNull { it.id == copy }?.name ?: ""))
                copied(copy)
            } catch (e: ApiError) {
                error = e.message
            }
        }
    }

    CommandDialog(ds?.name ?: "", dismiss, actions = {
        TextButton(onClick = back) { Text(tr("Back")) }
    }) {
        BackHandler(onBack = back)
        if (ds == null) return@CommandDialog
        Column(
            Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(horizontal = 16.dp, vertical = 8.dp),
            verticalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            Text(tr("Shared by %@. Using it gives you your own copy, which you can change and share.", ds.owner ?: ""), style = MaterialTheme.typography.bodyMedium)
            OutlinedButton(onClick = { use() }) { Text(tr("Use it for new apps")) }
            error?.let { Text(it, color = MaterialTheme.colorScheme.error) }
            DesignDetails(ds)
        }
    }
}

/** One built-in design system: to read, to use, and to copy under a new name. */
@Composable
private fun BuiltinDesignSystemView(model: AppModel, id: String, back: () -> Unit, copied: (String) -> Unit, dismiss: () -> Unit) {
    val designs = model.designs
    val ds = remember(id) { designs.systems.firstOrNull { it.id == id } }
    var error by remember(id) { mutableStateOf<String?>(null) }
    var copyName by remember(id) { mutableStateOf<String?>(null) } // asking for the copy's name
    var copyError by remember(id) { mutableStateOf<String?>(null) }

    fun select() {
        val on = designs.choice.selected != id
        model.launch {
            try {
                model.call { designs.choose(if (on) id else null, it) }
                model.show(if (on) tr("New apps will use “%@”.", ds?.name ?: "") else tr("New apps will not use a design system."))
            } catch (e: ApiError) {
                error = e.message
            }
        }
    }

    fun copy(name: String) {
        copyError = null
        model.launch {
            try {
                val made = model.call { designs.copyBuiltin(id, name, it) }
                model.show(tr("“%@” is now in your list. You can change and share it.", designs.systems.firstOrNull { it.id == made }?.name ?: name))
                copyName = null
                copied(made)
            } catch (e: ApiError) {
                copyError = e.message
            }
        }
    }

    CommandDialog(ds?.name ?: "", dismiss, actions = {
        TextButton(onClick = back) { Text(tr("Back")) }
    }) {
        BackHandler(onBack = back)
        if (ds == null) return@CommandDialog
        Column(
            Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(horizontal = 16.dp, vertical = 8.dp),
            verticalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            Text(tr("This design system comes with Tinker and cannot be changed or shared. Copy it to make your own."), style = MaterialTheme.typography.bodyMedium)
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                OutlinedButton(onClick = { select() }) {
                    Text(if (designs.choice.selected == id) tr("Stop using it for new apps") else tr("Use it for new apps"))
                }
                if (model.role.createsApps) {
                    OutlinedButton(onClick = { copyError = null; copyName = tr("%@ copy", ds.name) }) { Text(tr("Copy…")) }
                }
            }
            error?.let { Text(it, color = MaterialTheme.colorScheme.error) }
            DesignDetails(ds)
        }
    }

    copyName?.let { name ->
        AlertDialog(
            onDismissRequest = { copyName = null },
            title = { Text(tr("Name for your copy")) },
            text = {
                Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    OutlinedTextField(name, { copyName = it; copyError = null }, Modifier.fillMaxWidth(), singleLine = true)
                    copyError?.let { Text(it, color = MaterialTheme.colorScheme.error) }
                }
            },
            confirmButton = { TextButton(onClick = { copy(name) }) { Text(tr("Make a copy")) } },
            dismissButton = { TextButton(onClick = { copyName = null }) { Text(tr("Cancel")) } },
        )
    }
}

/** What a design system holds, to read. */
@Composable
private fun DesignDetails(ds: DesignSystem) {
    if (ds.about.isNotEmpty()) Text(ds.about)
    if (ds.source.isNotEmpty()) DesignNote(ds.source)
    Heading(tr("Colors"), Modifier.padding(top = 12.dp))
    for (c in ds.colors) {
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            Dot(c.value, 22)
            Column {
                Text("${c.name}  ${c.value}", style = MaterialTheme.typography.bodyMedium)
                if (c.usage.isNotEmpty()) DesignNote(c.usage)
            }
        }
    }
    if (ds.fonts.isNotEmpty()) {
        Heading(tr("Fonts"), Modifier.padding(top = 12.dp))
        for (f in ds.fonts) {
            Column {
                Text(f.role, style = MaterialTheme.typography.bodyMedium)
                Text(f.family, style = MaterialTheme.typography.bodySmall.copy(fontFamily = FontFamily.Monospace))
                if (f.usage.isNotEmpty()) DesignNote(f.usage)
            }
        }
    }
    if (ds.guide.isNotEmpty()) {
        Heading(tr("Guide"), Modifier.padding(top = 12.dp))
        Text(ds.guide, style = MaterialTheme.typography.bodySmall.copy(fontFamily = FontFamily.Monospace))
    }
    Spacer(Modifier.padding(bottom = 24.dp))
}

/** Little dots of a design system's first colours. */
@Composable
fun Swatches(colors: List<DesignColor>, count: Int = 8, size: Int = 12) {
    Row(horizontalArrangement = Arrangement.spacedBy(3.dp)) {
        for (c in colors.take(count)) Dot(c.value, size)
    }
}

@Composable
private fun Dot(css: String, size: Int) {
    Box(
        Modifier.size(size.dp).background(cssColor(css) ?: Color.Transparent, CircleShape)
            .border(0.5.dp, MaterialTheme.colorScheme.onSurface.copy(alpha = 0.18f), CircleShape),
    )
}

/** One design system: Use / Delete first, then its name, colours, fonts and guide. */
@Composable
private fun DesignSystemEditor(model: AppModel, id: String, back: () -> Unit, dismiss: () -> Unit) {
    val designs = model.designs
    var original by remember(id) { mutableStateOf(designs.systems.firstOrNull { it.id == id }) }
    var draft by remember(id) { mutableStateOf(original) }
    var error by remember(id) { mutableStateOf<String?>(null) }
    val dirty = draft != null && draft != original

    fun edit(change: (DesignSystem) -> DesignSystem) { draft = draft?.let(change) }

    fun save() {
        val spec = draft ?: return
        error = null
        model.launch {
            try {
                val saved = model.call { designs.save(spec, id, it) }
                model.show(tr("Saved “%@”.", spec.name))
                if (saved != id) back() else {
                    original = designs.systems.firstOrNull { it.id == id } ?: spec
                    draft = original
                }
            } catch (e: ApiError) {
                error = e.message
            }
        }
    }

    fun select() {
        val on = designs.choice.selected != id
        model.launch {
            try {
                model.call { designs.choose(if (on) id else null, it) }
                val name = draft?.name ?: ""
                model.show(if (on) tr("New apps will use “%@”.", name) else tr("New apps will not use a design system."))
            } catch (e: ApiError) {
                error = e.message
            }
        }
    }

    fun setPublic(on: Boolean) {
        model.launch {
            try {
                model.call { designs.setPublic(id, on, it) }
                val name = original?.name ?: ""
                model.show(if (on) tr("%@ is public. Other people on this server can use it.", name) else tr("%@ is private again.", name))
                original = designs.systems.firstOrNull { it.id == id } ?: original
                draft = original
            } catch (e: ApiError) {
                error = e.message
            }
        }
    }

    fun delete() {
        model.launch {
            try {
                model.call { designs.delete(id, it) }
                back()
            } catch (e: ApiError) {
                error = e.message
            }
        }
    }

    CommandDialog(draft?.name ?: "", dismiss, actions = {
        TextButton(onClick = back) { Text(tr("Back")) }
        TextButton(onClick = { save() }, enabled = dirty) { Text(tr("Save")) }
    }) {
        BackHandler(onBack = back)
        val ds = draft ?: return@CommandDialog
        Column(
            Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(horizontal = 16.dp, vertical = 8.dp),
            verticalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            // First, not after the long guide: it is the main thing to do here.
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                OutlinedButton(onClick = { select() }) {
                    Text(if (designs.choice.selected == id) tr("Stop using it for new apps") else tr("Use it for new apps"))
                }
                if (!ds.builtin) {
                    TextButton(onClick = { delete() }) { Text(tr("Delete"), color = MaterialTheme.colorScheme.error) }
                }
            }
            if (!ds.builtin && !model.onDevice && model.role.createsApps) {
                // What goes out is what was saved.
                OutlinedButton(onClick = { setPublic(!ds.isPublic) }, enabled = !dirty) {
                    Text(if (ds.isPublic) tr("Make private") else tr("Make public"))
                }
            }
            OutlinedTextField(ds.name, { v -> edit { it.copy(name = v) } }, Modifier.fillMaxWidth(), singleLine = true, label = { Text(tr("Name")) })
            OutlinedTextField(ds.about, { v -> edit { it.copy(about = v) } }, Modifier.fillMaxWidth(), maxLines = 5, label = { Text(tr("Description")) })
            OutlinedTextField(ds.source, { v -> edit { it.copy(source = v) } }, Modifier.fillMaxWidth(), singleLine = true, label = { Text(tr("Based on")) })

            Row(Modifier.padding(top = 12.dp), verticalAlignment = Alignment.CenterVertically) {
                Heading(tr("Colors"), Modifier.weight(1f))
                Swatches(ds.colors, count = 12)
            }
            ds.colors.forEachIndexed { i, c ->
                fun set(change: (DesignColor) -> DesignColor) = edit { d -> d.copy(colors = d.colors.mapIndexed { j, x -> if (j == i) change(x) else x }) }
                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    Dot(c.value, 22)
                    Column(Modifier.weight(1f)) {
                        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                            OutlinedTextField(c.name, { v -> set { it.copy(name = v) } }, Modifier.weight(1f), singleLine = true, label = { Text(tr("Name")) })
                            OutlinedTextField(c.value, { v -> set { it.copy(value = v) } }, Modifier.width(120.dp), singleLine = true,
                                textStyle = MaterialTheme.typography.bodyMedium.copy(fontFamily = FontFamily.Monospace), placeholder = { Text("#rrggbb") })
                        }
                        OutlinedTextField(c.usage, { v -> set { it.copy(usage = v) } }, Modifier.fillMaxWidth(), singleLine = true,
                            textStyle = MaterialTheme.typography.bodySmall, placeholder = { Text(tr("Where it is used")) })
                    }
                    IconButton(onClick = { edit { d -> d.copy(colors = d.colors.filterIndexed { j, _ -> j != i }) } }) {
                        Icon(Icons.Default.Close, contentDescription = tr("Delete"), Modifier.size(18.dp))
                    }
                }
            }
            TextButton(onClick = { edit { it.copy(colors = it.colors + DesignColor("", "#", "")) } }) {
                Icon(Icons.Default.Add, contentDescription = null, Modifier.size(18.dp))
                Spacer(Modifier.width(6.dp))
                Text(tr("Add a color"))
            }
            DesignNote(tr("Hex values like #e61a27."))

            Heading(tr("Fonts"), Modifier.padding(top = 12.dp))
            ds.fonts.forEachIndexed { i, f ->
                fun set(change: (DesignFont) -> DesignFont) = edit { d -> d.copy(fonts = d.fonts.mapIndexed { j, x -> if (j == i) change(x) else x }) }
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Column(Modifier.weight(1f)) {
                        OutlinedTextField(f.role, { v -> set { it.copy(role = v) } }, Modifier.fillMaxWidth(), singleLine = true,
                            placeholder = { Text(tr("Role (Headings, Body…)")) })
                        OutlinedTextField(f.family, { v -> set { it.copy(family = v) } }, Modifier.fillMaxWidth(), singleLine = true,
                            textStyle = MaterialTheme.typography.bodyMedium.copy(fontFamily = FontFamily.Monospace), placeholder = { Text(tr("Font family")) })
                        OutlinedTextField(f.usage, { v -> set { it.copy(usage = v) } }, Modifier.fillMaxWidth(), singleLine = true,
                            textStyle = MaterialTheme.typography.bodySmall, placeholder = { Text(tr("Where it is used")) })
                    }
                    IconButton(onClick = { edit { d -> d.copy(fonts = d.fonts.filterIndexed { j, _ -> j != i }) } }) {
                        Icon(Icons.Default.Close, contentDescription = tr("Delete"), Modifier.size(18.dp))
                    }
                }
            }
            TextButton(onClick = { edit { it.copy(fonts = it.fonts + DesignFont("", "", "")) } }) {
                Icon(Icons.Default.Add, contentDescription = null, Modifier.size(18.dp))
                Spacer(Modifier.width(6.dp))
                Text(tr("Add a font"))
            }

            Heading(tr("Guide"), Modifier.padding(top = 12.dp))
            OutlinedTextField(
                ds.guide, { v -> edit { it.copy(guide = v) } }, Modifier.fillMaxWidth().heightIn(min = 260.dp),
                textStyle = MaterialTheme.typography.bodySmall.copy(fontFamily = FontFamily.Monospace),
            )
            error?.let { Text(it, color = MaterialTheme.colorScheme.error) }
            Spacer(Modifier.padding(bottom = 24.dp))
        }
    }
}

@Composable
private fun Heading(text: String, modifier: Modifier = Modifier) {
    Text(text.uppercase(), modifier, style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
}

@Composable
private fun DesignNote(text: String) {
    Text(text, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
}

// MARK: the composer's question

/** "Pick a design system for your apps": above the message box, from the person's
 *  second app on, while the stage is empty and nothing was picked or skipped. It
 *  never holds a request back; the answer is kept with the account. */
@Composable
fun DesignAsk(model: AppModel, session: StageSession) {
    val designs = model.designs
    val show = !designs.answered && session.shown == null && session.answer.isEmpty() && !session.busy &&
        model.apps.isNotEmpty() && model.role.createsApps && designs.systems.isNotEmpty()
    if (!show) return

    fun pick(ds: DesignSystem) = model.launch {
        try {
            model.call { designs.choose(ds.id, it) }
            model.show(tr("New apps will use “%@”.", ds.name))
        } catch (e: ApiError) { model.show(e.message ?: "") }
    }

    fun skip() = model.launch {
        try {
            model.call { designs.choose(designs.choice.selected, it, skipped = true) }
            model.show(tr("OK. You can pick one any time with /design-systems."))
        } catch (e: ApiError) { model.show(e.message ?: "") }
    }

    Surface(Modifier.fillMaxWidth().padding(bottom = 8.dp), shape = RoundedCornerShape(18.dp), tonalElevation = 3.dp) {
        Column(Modifier.padding(12.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            Text(tr("Pick a design system for your apps"), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
            Row(Modifier.horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                for (ds in designs.systems.take(8)) {
                    Row(
                        Modifier.clip(CircleShape).background(MaterialTheme.colorScheme.surfaceVariant).clickable { pick(ds) }
                            .padding(horizontal = 12.dp, vertical = 6.dp),
                        verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp),
                    ) {
                        Dot(ds.colors.firstOrNull()?.value ?: "", 10)
                        Text(ds.name, style = MaterialTheme.typography.bodyMedium)
                    }
                }
            }
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                OutlinedButton(onClick = { model.workbench.commandSheet = CommandSheet.DesignSystems }) { Text(tr("More…")) }
                OutlinedButton(onClick = { skip() }) { Text(tr("Skip it")) }
            }
        }
    }
}
