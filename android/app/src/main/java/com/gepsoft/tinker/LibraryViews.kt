package com.gepsoft.tinker

import android.content.Context
import android.content.Intent
import android.text.format.DateUtils
import androidx.activity.compose.BackHandler
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.slideInVertically
import androidx.compose.animation.slideOutVertically
import androidx.compose.foundation.Image
import androidx.compose.foundation.ScrollState
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material.icons.filled.Delete
import androidx.compose.material.icons.filled.Refresh
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.AssistChip
import androidx.compose.material3.Button
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.ListItem
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.RadioButton
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Snackbar
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TopAppBar
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.Role
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import androidx.core.content.FileProvider
import kotlinx.coroutines.launch

// The library's pieces shared by the tablet's overlays and the phone's tabs
// (LibraryViews.swift): pictures, the app's menu, the sheets and messages,
// versions, Recently Deleted, and Discover with a public app's page.

// MARK: pictures

/** An app's picture, or until it has one a tile coloured from its name, with its initials (16:10). */
@Composable
fun AppPicture(title: String, image: ImageBitmap?, modifier: Modifier = Modifier, corner: Dp = 14.dp) {
    val hue = title.fold(0) { h, c -> (h * 31 + c.code) % 360 }.toFloat()
    Box(
        modifier.aspectRatio(16f / 10f).clip(RoundedCornerShape(corner))
            .background(Brush.linearGradient(listOf(Color.hsv(hue, 0.55f, 0.85f), Color.hsv(hue, 0.75f, 0.6f)))),
        Alignment.Center,
    ) {
        if (image != null) {
            Image(image, contentDescription = null, contentScale = ContentScale.Crop, modifier = Modifier.fillMaxSize())
        } else {
            BoxWithConstraints(Modifier.fillMaxSize(), Alignment.Center) {
                val initials = title.split(Regex("[^\\p{L}\\p{N}]+")).filter { it.isNotEmpty() }
                    .take(2).joinToString("") { it.first().uppercase() }
                Text(initials, color = Color.White, fontWeight = FontWeight.Bold, fontSize = (maxHeight.value * 0.36f).sp)
            }
        }
    }
}

/** Stars out of five. */
@Composable
fun Stars(value: Double, size: Int = 12) {
    Text(
        (1..5).joinToString("") { n -> if (n <= value + 0.25) "★" else "☆" },
        color = Color(0xFFF59E0B), fontSize = size.sp,
    )
}

fun relative(seconds: Long): String =
    DateUtils.getRelativeTimeSpanString(seconds * 1000, System.currentTimeMillis(), DateUtils.MINUTE_IN_MILLIS).toString()

// MARK: the app's menu

/** What can be done to a saved app, in its long-press menu and the stage's menu
 *  (`onStage`: it is running there). `close` closes the menu. */
@Composable
fun AppMenuItems(model: AppModel, app: AppSummary, onStage: Boolean = false, close: () -> Unit) {
    val workbench = model.workbench
    // The Share submenu, in place of the menu's items (a menu here has no submenus).
    var sharing by remember(app.id) { mutableStateOf(false) }
    if (sharing) return ShareMenuItems(model, app, close)
    // The tablet's stage in front, when another app is on it (Open Beside, the desktop's /w).
    val beside = if (!onStage && model.wideScreen) {
        workbench.selection?.let { model.session(it) }?.takeIf { s -> s.shown.let { it != null && it.appId != app.id } }
    } else null
    if (beside != null) {
        DropdownMenuItem(text = { Text(tr("Open Beside")) }, onClick = { close(); workbench.overlay = null; beside.openBeside(app) })
    }
    if (onStage) {
        DropdownMenuItem(text = { Text(tr("Use as the app's picture")) }, onClick = { close(); model.launch { model.useAsPicture(app.id) } })
    }
    DropdownMenuItem(text = { Text(tr("Versions…")) }, onClick = { close(); workbench.versionsOf = app })
    DropdownMenuItem(text = { Text(tr("Share")) }, onClick = { sharing = true }, trailingIcon = { Text("›") })
    DropdownMenuItem(text = { Text(tr("Rename…")) }, onClick = { close(); workbench.renaming = app })
    if (model.role.createsApps) {
        DropdownMenuItem(text = { Text(tr("Duplicate…")) }, onClick = { close(); workbench.duplicating = app })
    }
    DropdownMenuItem(text = { Text(tr("Category…")) }, onClick = { close(); workbench.categoryOf = app })
    DropdownMenuItem(text = { Text(tr(if (model.role.createsApps) "Edit source…" else "View source…")) }, onClick = { close(); workbench.viewingSource = app })
    HorizontalDivider()
    DropdownMenuItem(
        text = { Text(tr("Delete"), color = MaterialTheme.colorScheme.error) },
        onClick = { close(); model.launch { model.delete(app) } },
    )
}

/** The app as an `.html` file, through the system's share sheet. */
fun share(context: Context, model: AppModel, app: AppSummary) = model.launch {
    model.perform(tr("Could not share it")) {
        val file = model.exportFile(app)
        val uri = FileProvider.getUriForFile(context, "${context.packageName}.files", file)
        val send = Intent(Intent.ACTION_SEND).setType("text/html").putExtra(Intent.EXTRA_STREAM, uri)
            .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
        context.startActivity(Intent.createChooser(send, app.title).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
    }
}

// MARK: sheets, alerts and messages

/** The library's dialogs and the message at the bottom, attached once at the
 *  root so every menu can ask for them (LibraryChrome in LibraryViews.swift). */
@Composable
fun LibraryChrome(model: AppModel) {
    val workbench = model.workbench

    workbench.viewingSource?.let { app -> key(app.id) { ViewSourceDialog(model, app) { workbench.viewingSource = null } } }

    workbench.renaming?.let { app ->
        // The name, selected, so typing replaces it.
        val start = workbench.renameHint ?: app.title
        var name by remember(app.id, start) { mutableStateOf(TextFieldValue(start, TextRange(0, start.length))) }
        val focus = remember { FocusRequester() }
        LaunchedEffect(app.id) { focus.requestFocus() }
        androidx.compose.runtime.DisposableEffect(app.id) { onDispose { workbench.renameHint = null } }
        AlertDialog(
            onDismissRequest = { workbench.renaming = null },
            title = { Text(tr("Rename")) },
            text = {
                OutlinedTextField(
                    name, { name = it }, Modifier.focusRequester(focus), singleLine = true, label = { Text(tr("Name")) },
                    keyboardOptions = KeyboardOptions(capitalization = KeyboardCapitalization.Sentences, imeAction = ImeAction.Done),
                    keyboardActions = KeyboardActions(onDone = { workbench.renaming = null; model.launch { model.rename(app, name.text) } }),
                )
            },
            confirmButton = {
                TextButton(onClick = { workbench.renaming = null; model.launch { model.rename(app, name.text) } }) { Text(tr("Rename")) }
            },
            dismissButton = { TextButton(onClick = { workbench.renaming = null }) { Text(tr("Cancel")) } },
        )
    }

    workbench.duplicating?.let { app ->
        // The original's name, marked as a copy and selected, so typing replaces it.
        val suggested = tr("%@ (copy)", app.title)
        var name by remember(app.id) { mutableStateOf(TextFieldValue(suggested, TextRange(0, suggested.length))) }
        val focus = remember { FocusRequester() }
        LaunchedEffect(app.id) { focus.requestFocus() }
        val same = sameName(name.text, app.title)
        val ok = name.text.isNotBlank() && !same
        val go = { if (ok) { workbench.duplicating = null; model.launch { model.duplicate(app, name.text) } } }
        AlertDialog(
            onDismissRequest = { workbench.duplicating = null },
            title = { Text(tr("Duplicate this app")) },
            text = {
                OutlinedTextField(
                    name, { name = it }, Modifier.focusRequester(focus), singleLine = true, label = { Text(tr("Name")) },
                    isError = same, supportingText = if (same) ({ Text(tr("Give the copy a different name.")) }) else null,
                    keyboardOptions = KeyboardOptions(capitalization = KeyboardCapitalization.Sentences, imeAction = ImeAction.Done),
                    keyboardActions = KeyboardActions(onDone = { go() }),
                )
            },
            confirmButton = { TextButton(onClick = { go() }, enabled = ok) { Text(tr("Duplicate")) } },
            dismissButton = { TextButton(onClick = { workbench.duplicating = null }) { Text(tr("Cancel")) } },
        )
    }

    workbench.categoryOf?.let { app ->
        AlertDialog(
            onDismissRequest = { workbench.categoryOf = null },
            title = { Text(tr("Category")) },
            text = {
                Column(Modifier.selectableGroup()) {
                    for (id in Category.ids) {
                        val chosen = (app.category ?: "other") == id
                        Row(
                            Modifier.fillMaxWidth().selectable(chosen, role = Role.RadioButton) {
                                workbench.categoryOf = null
                                if (!chosen) model.launch { model.setCategory(app, id) }
                            }.padding(vertical = 4.dp),
                            verticalAlignment = Alignment.CenterVertically,
                        ) {
                            RadioButton(chosen, onClick = null)
                            Text(Category.name(id), Modifier.padding(start = 12.dp))
                        }
                    }
                }
            },
            confirmButton = { TextButton(onClick = { workbench.categoryOf = null }) { Text(tr("Cancel")) } },
        )
    }

    workbench.publishing?.let { app ->
        AlertDialog(
            onDismissRequest = { workbench.publishing = null },
            title = { Text(if (app.isPublic) tr("Make %@ private?", app.title) else tr("Make %@ public?", app.title)) },
            text = {
                Text(
                    if (app.isPublic) tr("Nobody else can open it any more. Copies people already made stay theirs.")
                    else tr("Everyone signed in to this server can see it in Discover and open a copy of it. They cannot change yours."),
                )
            },
            confirmButton = {
                TextButton(onClick = { workbench.publishing = null; model.launch { model.setPublic(app, !app.isPublic) } }) {
                    Text(if (app.isPublic) tr("Make private") else tr("Make public"))
                }
            },
            dismissButton = { TextButton(onClick = { workbench.publishing = null }) { Text(tr("Cancel")) } },
        )
    }

    workbench.versionsOf?.let { app -> VersionsDialog(model, app) { workbench.versionsOf = null } }
    SharingChrome(model)
    GroupsChrome(model)

    // Open a file…: an `.html` app file, added to the library and opened, or a saved layout.
    val pick = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri ->
        if (uri != null) model.launch {
            model.perform(tr("Could not open the file")) {
                val layout = model.readLayoutFile(uri)
                if (layout != null) model.importLayout(layout) else workbench.open(model.importFile(uri))
            }
        }
    }
    LaunchedEffect(workbench.importing) {
        if (workbench.importing) {
            workbench.importing = false
            pick.launch(arrayOf("text/html", "application/xhtml+xml", "application/json", "application/octet-stream"))
        }
    }
}

/** The message at the bottom of the screen, with its action (Undo). */
@Composable
fun ToastHost(model: AppModel, modifier: Modifier = Modifier) {
    AnimatedVisibility(
        model.toast != null, modifier,
        enter = Motion.enter(fadeIn() + slideInVertically { it }), exit = Motion.exit(fadeOut() + slideOutVertically { it }),
    ) {
        val t = model.toast ?: return@AnimatedVisibility
        Snackbar(
            Modifier.widthIn(max = 560.dp).padding(16.dp).navigationBarsPadding(),
            action = t.action?.let { act ->
                { TextButton(onClick = { model.dismissToast(); model.launch { act() } }) { Text(t.actionLabel ?: tr("Undo")) } }
            },
        ) { Text(t.message) }
    }
}

// MARK: versions

/** Every saved version of an app: compare one with the version before it, or make it current. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun VersionsDialog(model: AppModel, app: AppSummary, dismiss: () -> Unit) {
    var list by remember(app.id) { mutableStateOf<List<VersionSummary>?>(null) }
    var error by remember(app.id) { mutableStateOf<String?>(null) }
    var chosen by remember(app.id) { mutableStateOf<VersionSummary?>(null) }
    var trying by remember(app.id) { mutableStateOf(false) }
    LaunchedEffect(app.id) {
        try {
            list = model.call { it.versions(app.id) }
        } catch (e: ApiError) {
            error = e.message
        }
    }
    Dialog(onDismissRequest = dismiss, properties = DialogProperties(usePlatformDefaultWidth = false)) {
        Surface(Modifier.widthIn(max = 900.dp).fillMaxWidth(0.94f).fillMaxSize(0.9f), shape = RoundedCornerShape(20.dp)) {
            val version = chosen
            if (version != null && trying) {
                BackHandler { trying = false }
                TryScreen(model, app, version, list.orEmpty(), back = { trying = false }, done = dismiss)
                return@Surface
            }
            if (version != null) {
                BackHandler { chosen = null }
                DiffScreen(model, app, version, back = { chosen = null }, tryIt = { trying = true })
                return@Surface
            }
            Scaffold(
                topBar = {
                    TopAppBar(
                        title = { Text(tr("Versions of %@", app.title), maxLines = 1, overflow = TextOverflow.Ellipsis) },
                        actions = { TextButton(onClick = dismiss) { Text(tr("Done")) } },
                    )
                },
            ) { padding ->
                Box(Modifier.padding(padding).fillMaxSize()) {
                    val l = list
                    when {
                        l != null -> LazyColumn {
                            items(l, key = { it.id }) { v ->
                                ListItem(
                                    modifier = Modifier.clickable { chosen = v },
                                    headlineContent = {
                                        Row(verticalAlignment = Alignment.CenterVertically) {
                                            Text(tr("Version %lld", v.version), fontWeight = FontWeight.SemiBold)
                                            if (v.current) {
                                                Text(
                                                    tr("Current"), style = MaterialTheme.typography.labelSmall,
                                                    modifier = Modifier.padding(start = 8.dp)
                                                        .background(MaterialTheme.colorScheme.primaryContainer, RoundedCornerShape(50))
                                                        .padding(horizontal = 8.dp, vertical = 2.dp),
                                                )
                                            }
                                        }
                                    },
                                    supportingContent = {
                                        Column {
                                            // A restore made no change of its own: it says where it went back to, not the old request again.
                                            val from = v.restoredFrom
                                            if (v.kind == "restored" && from != null) Text(tr("Went back to version %lld", from))
                                            else if (v.request.isNotEmpty()) Text(v.request, maxLines = 2, overflow = TextOverflow.Ellipsis)
                                            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                                                Text(v.kind.replaceFirstChar { it.uppercase() })
                                                if (v.linesAdded > 0) Text("+${v.linesAdded}", color = Color(0xFF2E7D32))
                                                if (v.linesRemoved > 0) Text("−${v.linesRemoved}", color = MaterialTheme.colorScheme.error)
                                                if (v.model.isNotEmpty()) Text(v.model)
                                            }
                                        }
                                    },
                                    trailingContent = { Text(relative(v.createdAt), style = MaterialTheme.typography.labelSmall) },
                                )
                                HorizontalDivider()
                            }
                        }
                        error != null -> Message(tr("Could not load the versions"), error!!, warning = true)
                        else -> Box(Modifier.fillMaxSize(), Alignment.Center) { CircularProgressIndicator() }
                    }
                }
            }
        }
    }
}

/** What a version changed, line by line, and trying it before making it current. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun DiffScreen(model: AppModel, app: AppSummary, version: VersionSummary, back: () -> Unit, tryIt: () -> Unit) {
    var diff by remember(version.id) { mutableStateOf<VersionDiff?>(null) }
    var error by remember(version.id) { mutableStateOf<String?>(null) }
    LaunchedEffect(version.id) {
        try {
            diff = model.call { it.versionDiff(app.id, version.id) }
        } catch (e: ApiError) {
            error = e.message
        }
    }
    Scaffold(
        topBar = {
            TopAppBar(
                title = { Text(diff?.against?.let { tr("Version %lld against %lld", version.version, it) } ?: tr("Version %lld", version.version)) },
                navigationIcon = { IconButton(onClick = back) { Icon(Icons.AutoMirrored.Filled.ArrowBack, contentDescription = tr("Back")) } },
                actions = { if (!version.current) TextButton(onClick = tryIt) { Text(tr("Try")) } },
            )
        },
    ) { padding ->
        Box(Modifier.padding(padding).fillMaxSize()) {
            val d = diff
            when {
                d != null && d.lines.isEmpty() -> Message(tr("No changes"), tr("This version is the same as the one before it."))
                d != null -> {
                    // One horizontal scroll for every line, so long lines move together.
                    val sideways = rememberScrollState()
                    LazyColumn(Modifier.fillMaxSize().padding(vertical = 8.dp)) {
                        itemsIndexed(d.lines) { _, line -> DiffLine(line, sideways) }
                    }
                }
                error != null -> Message(tr("Could not compare it"), error!!, warning = true)
                else -> Box(Modifier.fillMaxSize(), Alignment.Center) { CircularProgressIndicator() }
            }
        }
    }
}

@Composable
private fun DiffLine(line: VersionDiff.Line, sideways: ScrollState) {
    val green = Color(0xFF2E7D32)
    val red = MaterialTheme.colorScheme.error
    val (mark, background) = when (line.tag) {
        "+" -> green to green.copy(alpha = 0.12f)
        "-" -> red to red.copy(alpha = 0.12f)
        "~" -> MaterialTheme.colorScheme.outline to MaterialTheme.colorScheme.outline.copy(alpha = 0.08f)
        else -> MaterialTheme.colorScheme.outline to Color.Transparent
    }
    val style = MaterialTheme.typography.bodySmall.copy(fontFamily = FontFamily.Monospace)
    Row(Modifier.fillMaxWidth().background(background).horizontalScroll(sideways).padding(horizontal = 10.dp, vertical = 1.dp)) {
        Text((line.new ?: line.old)?.toString() ?: "", Modifier.width(40.dp), style = style, color = MaterialTheme.colorScheme.outline)
        Text(if (line.tag == "~") "⋯" else line.tag, Modifier.width(16.dp), style = style, color = mark)
        Text(line.text.ifEmpty { " " }, style = style, softWrap = false)
    }
}

// MARK: recently deleted

/** Deleted apps and versions: restore them, or delete them for good. */
@Composable
fun DeletedList(model: AppModel, modifier: Modifier = Modifier) {
    var items by remember { mutableStateOf<List<DeletedItem>?>(null) }
    var purging by remember { mutableStateOf<DeletedItem?>(null) }
    var purgeAll by remember { mutableStateOf(false) }
    var loads by remember { mutableIntStateOf(0) }
    LaunchedEffect(loads) { items = runCatching { model.call { it.deletedItems() } }.getOrDefault(emptyList()) }

    Column(modifier.fillMaxSize()) {
        if (items?.isNotEmpty() == true) {
            TextButton(onClick = { purgeAll = true }, modifier = Modifier.align(Alignment.End).padding(end = 8.dp)) {
                Text(tr("Delete All"), color = MaterialTheme.colorScheme.error)
            }
        }
        val l = items
        when {
            l == null -> Box(Modifier.fillMaxSize(), Alignment.Center) { CircularProgressIndicator() }
            l.isEmpty() -> Message(tr("Nothing deleted"), tr("Deleted apps and versions wait here until you delete them for good."))
            else -> LazyColumn(Modifier.fillMaxSize()) {
                items(l, key = { it.key }) { item ->
                    ListItem(
                        headlineContent = { Text(item.title.ifEmpty { tr("Untitled") }, fontWeight = FontWeight.SemiBold) },
                        supportingContent = {
                            Column {
                                Text(
                                    when {
                                        item.versionId != null -> tr("Version %lld", item.version ?: 0)
                                        item.versions > 1 -> tr("The app and its %lld versions", item.versions)
                                        else -> tr("The app")
                                    },
                                )
                                Text(tr("Deleted %@", relative(item.deletedAt)), style = MaterialTheme.typography.labelSmall)
                            }
                        },
                        trailingContent = {
                            Row {
                                IconButton(onClick = { model.launch { model.restore(item); loads++ } }) {
                                    Icon(Icons.Default.Refresh, contentDescription = tr("Restore"))
                                }
                                IconButton(onClick = { purging = item }) {
                                    Icon(Icons.Default.Delete, contentDescription = tr("Delete for good"), tint = MaterialTheme.colorScheme.error)
                                }
                            }
                        },
                    )
                    HorizontalDivider()
                }
            }
        }
    }

    purging?.let { item ->
        AlertDialog(
            onDismissRequest = { purging = null },
            title = { Text(tr("Delete %@ for good?", item.title.ifEmpty { tr("Untitled") })) },
            text = { Text(tr("This cannot be undone.")) },
            confirmButton = {
                TextButton(onClick = {
                    purging = null
                    model.launch {
                        model.perform(tr("Could not delete it")) { model.call { it.purge(item.appId, item.versionId) } }
                        loads++
                    }
                }) { Text(tr("Delete for good"), color = MaterialTheme.colorScheme.error) }
            },
            dismissButton = { TextButton(onClick = { purging = null }) { Text(tr("Cancel")) } },
        )
    }
    if (purgeAll) {
        AlertDialog(
            onDismissRequest = { purgeAll = false },
            title = { Text(tr("Delete everything here for good?")) },
            text = { Text(tr("This cannot be undone.")) },
            confirmButton = {
                TextButton(onClick = {
                    purgeAll = false
                    model.launch {
                        model.perform(tr("Could not delete them")) { model.call { it.purgeAll() } }
                        loads++
                    }
                }) { Text(tr("Delete All"), color = MaterialTheme.colorScheme.error) }
            },
            dismissButton = { TextButton(onClick = { purgeAll = false }) { Text(tr("Cancel")) } },
        )
    }
}

// MARK: discover

/** The shared apps the server has answered so far for a query: a page at a time, the next
 *  when the last one comes into view. */
class PublicList {
    var apps by mutableStateOf<List<PublicApp>?>(null)
    var error by mutableStateOf<String?>(null)
    var total by mutableIntStateOf(0)
    var designs by mutableStateOf<List<String>>(emptyList())
    private var query = PublicQuery()
    private var next: String? = null
    private var loadingMore = false

    suspend fun load(model: AppModel, query: PublicQuery = this.query) {
        this.query = query
        try {
            val page = model.call { it.publicPage(query) }
            if (query != this.query) return // another question was asked since
            apps = page.apps
            next = page.next
            total = page.total
            designs = page.designs
            error = null
        } catch (e: ApiError) {
            if (query == this.query) error = e.message
        }
    }

    /** `app` came into view: when it is the last one, ask for the next page. */
    suspend fun reached(model: AppModel, app: PublicApp) {
        val cursor = next
        if (app.key != apps?.lastOrNull()?.key || cursor == null || loadingMore) return
        loadingMore = true
        val query = query
        try {
            val page = model.call { it.publicPage(query, cursor = cursor) }
            if (query != this.query) return
            val had = apps.orEmpty().map { it.key }.toSet() // apps move while you scroll: never one twice
            apps = apps.orEmpty() + page.apps.filter { it.key !in had }
            next = page.next
            total = page.total
        } catch (_: ApiError) {
            // Offline: coming back to the end of the list asks again.
        } finally {
            loadingMore = false
        }
    }
}

/** Pictures of public apps, fetched once per picture revision. */
object PublicThumbs {
    private val cache = mutableMapOf<String, ImageBitmap>()

    suspend fun image(app: PublicApp, model: AppModel): ImageBitmap? {
        val key = "${app.key}#${app.thumbRev ?: ""}"
        cache[key]?.let { return it }
        val url = app.thumb ?: if (app.thumbRev != null) {
            runCatching { model.call { it.publicThumb(app.owner, app.appId) } }.getOrNull()
        } else null
        return url?.let(::pictureFromDataUrl)?.also { cache[key] = it }
    }
}

@Composable
fun rememberPublicThumb(app: PublicApp, model: AppModel): ImageBitmap? {
    var image by remember(app.key) { mutableStateOf<ImageBitmap?>(null) }
    LaunchedEffect(app.key, app.thumbRev) { image = PublicThumbs.image(app, model) }
    return image
}

/** Discover on the phone: the shared apps, as a list; a tap shows the app's page. */
@Composable
fun DiscoverList(model: AppModel, list: PublicList, modifier: Modifier = Modifier) {
    LaunchedEffect(Unit) { if (list.apps == null) list.load(model) }
    val l = list.apps
    when {
        list.error != null && l == null -> Message(
            tr("Could not load the shared apps"), list.error!!, warning = true,
            action = tr("Try again") to { model.launch { list.load(model) } },
        )
        l == null -> Box(modifier.fillMaxSize(), Alignment.Center) { CircularProgressIndicator() }
        l.isEmpty() -> Message(tr("Nothing shared yet"), tr("Apps people on this server make public appear here."))
        else -> LazyColumn(modifier.fillMaxSize()) {
            items(l, key = { it.key }) { app ->
                LaunchedEffect(app.key) { list.reached(model, app) }
                ListItem(
                    modifier = Modifier.clickable { model.workbench.publicApp = app },
                    leadingContent = { AppPicture(app.title, rememberPublicThumb(app, model), Modifier.width(88.dp), corner = 8.dp) },
                    headlineContent = { Text(app.title, maxLines = 1, overflow = TextOverflow.Ellipsis) },
                    supportingContent = {
                        Column {
                            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                                Text(if (app.mine) tr("Yours") else app.ownerName, maxLines = 1, modifier = Modifier.weight(1f, fill = false))
                                Text(
                                    Category.name(app.category ?: "other"), style = MaterialTheme.typography.labelSmall,
                                    modifier = Modifier.outlined(MaterialTheme.colorScheme.outlineVariant, 50.dp).padding(horizontal = 6.dp, vertical = 1.dp),
                                )
                            }
                            if (model.ratingsOn && app.ratings > 0) {
                                Row(verticalAlignment = Alignment.CenterVertically) {
                                    Stars(app.rating, 11)
                                    Text(" (${app.ratings})", style = MaterialTheme.typography.labelSmall)
                                }
                            }
                        }
                    },
                    trailingContent = { CommentsButton(model, app) },
                )
                HorizontalDivider()
            }
        }
    }
}

/** A public app's page: its picture, who made it, its ratings (and yours), and Open. */
@Composable
fun PublicAppPage(model: AppModel, app: PublicApp, modifier: Modifier = Modifier) {
    val image = rememberPublicThumb(app, model)
    var ratings by remember(app.key) { mutableStateOf<List<AppRating>>(emptyList()) }
    var myStars by remember(app.key) { mutableIntStateOf(0) }
    var myComment by remember(app.key) { mutableStateOf("") }
    var opening by remember(app.key) { mutableStateOf(false) }
    val scope = rememberCoroutineScope()

    suspend fun loadRatings() {
        if (!model.ratingsOn) return
        ratings = runCatching { model.call { it.ratings(app.owner, app.appId) } }.getOrDefault(emptyList())
        ratings.firstOrNull { it.mine }?.let { myStars = it.stars; myComment = it.comment }
    }
    fun rate(stars: Int) = scope.launch {
        model.perform(tr("Could not save the rating")) {
            model.call { it.rate(app.owner, app.appId, stars, myComment) }
            if (stars == 0) { myStars = 0; myComment = "" }
            model.show(if (stars == 0) tr("Rating removed.") else tr("Thanks for rating it."))
            loadRatings()
        }
    }
    LaunchedEffect(app.key) { loadRatings() }

    val wide = LocalConfiguration.current.screenWidthDp >= 600
    LazyColumn(modifier.fillMaxSize(), contentPadding = androidx.compose.foundation.layout.PaddingValues(20.dp)) {
        item {
            Row(horizontalArrangement = Arrangement.spacedBy(20.dp)) {
                AppPicture(app.title, image, Modifier.then(if (wide) Modifier.width(320.dp) else Modifier.fillMaxWidth(0.45f)), corner = 12.dp)
                Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                    Text(app.title, style = MaterialTheme.typography.headlineSmall, fontWeight = FontWeight.Bold)
                    // An old account may have no name: then no line, never the address.
                    if (app.mine || app.ownerName.isNotEmpty()) Text(
                        if (app.mine) tr("Yours, shared with everyone on this server") else tr("By %@", app.ownerName),
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                    app.category?.let { AssistChip(onClick = {}, label = { Text(Category.name(it)) }) }
                }
            }
        }
        app.description?.let { about -> item { Text(about, Modifier.padding(top = 16.dp)) } }
        if (app.prompt.isNotEmpty()) item {
            Text(
                app.prompt, Modifier.padding(top = 16.dp),
                color = if (app.description == null) androidx.compose.ui.graphics.Color.Unspecified else MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
        item {
            Button(
                onClick = { opening = true; model.launch { model.openPublic(app); opening = false } },
                enabled = !opening, modifier = Modifier.fillMaxWidth().padding(top = 16.dp),
            ) { Text(if (app.mine) tr("Open") else tr("Open a copy")) }
            if (!app.mine) {
                Text(
                    tr("The copy is yours: changing it never changes the original, and it starts out private."),
                    style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant,
                    modifier = Modifier.padding(top = 6.dp),
                )
            }
        }
        if (model.ratingsOn) {
            if (!app.mine) item {
                Text(tr("Your rating"), style = MaterialTheme.typography.titleSmall, modifier = Modifier.padding(top = 24.dp, bottom = 4.dp))
                Row {
                    for (n in 1..5) {
                        Text(
                            if (n <= myStars) "★" else "☆", fontSize = 30.sp, color = Color(0xFFF59E0B),
                            modifier = Modifier.clip(RoundedCornerShape(50)).clickable { myStars = n }.padding(6.dp),
                        )
                    }
                }
                OutlinedTextField(
                    myComment, { myComment = it }, placeholder = { Text(tr("A comment (optional)")) },
                    modifier = Modifier.fillMaxWidth(), maxLines = 4,
                )
                Row {
                    TextButton(onClick = { rate(myStars) }, enabled = myStars > 0) { Text(tr("Save rating")) }
                    if (ratings.any { it.mine }) {
                        Spacer(Modifier.weight(1f))
                        TextButton(onClick = { rate(0) }) { Text(tr("Remove"), color = MaterialTheme.colorScheme.error) }
                    }
                }
            }
            item {
                Row(Modifier.padding(top = 20.dp, bottom = 6.dp), verticalAlignment = Alignment.CenterVertically) {
                    Text(tr("Ratings"), style = MaterialTheme.typography.titleSmall)
                    if (app.ratings > 0) {
                        Spacer(Modifier.width(8.dp))
                        Stars(app.rating, 11)
                        Text(" (${app.ratings})", style = MaterialTheme.typography.labelSmall)
                    }
                }
                if (ratings.isEmpty()) Text(tr("No ratings yet."), color = MaterialTheme.colorScheme.onSurfaceVariant)
            }
            items(ratings) { r ->
                Column(Modifier.padding(vertical = 6.dp)) {
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        Stars(r.stars.toDouble())
                        Text(if (r.mine) "  You" else "  ${r.userName}", fontWeight = FontWeight.SemiBold)
                    }
                    if (r.comment.isNotEmpty()) Text(r.comment)
                }
                HorizontalDivider()
            }
        }
    }
}

/** A thin rounded outline, for tiles. */
fun Modifier.outlined(color: Color, corner: Dp = 16.dp) = border(1.dp, color, RoundedCornerShape(corner))
