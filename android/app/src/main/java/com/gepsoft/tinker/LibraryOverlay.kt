package com.gepsoft.tinker

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.GridItemSpan
import androidx.compose.foundation.lazy.grid.LazyGridScope
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.grid.items
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material.icons.automirrored.filled.List
import androidx.compose.material.icons.filled.ArrowDropDown
import androidx.compose.material.icons.filled.Close
import androidx.compose.material.icons.filled.MoreVert
import androidx.compose.material.icons.filled.Person
import androidx.compose.material.icons.filled.Search
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FilledIconToggleButton
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.pulltorefresh.PullToRefreshBox
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.semantics.onLongClick
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp

// The tablet's library, over the stage as on the desktop (LibraryOverlay.swift,
// ui/js/commands/my-apps.js and discover.js): My apps and the Gallery, each
// with a filter, a category menu and a gallery or list view.

/** The card's top: its heading, a line under it, its own buttons, and ✕. */
@Composable
private fun OverlayHeader(title: String, subtitle: String, close: () -> Unit, back: (() -> Unit)? = null, actions: @Composable () -> Unit = {}) {
    Row(verticalAlignment = Alignment.Top) {
        if (back != null) {
            IconButton(onClick = back) { Icon(Icons.AutoMirrored.Filled.ArrowBack, contentDescription = tr("Back")) }
        }
        Column(Modifier.weight(1f)) {
            Text(title, style = MaterialTheme.typography.headlineMedium, fontWeight = FontWeight.SemiBold)
            if (subtitle.isNotEmpty()) Text(subtitle, color = MaterialTheme.colorScheme.onSurfaceVariant)
        }
        actions()
        IconButton(onClick = close) { Icon(Icons.Default.Close, contentDescription = tr("Close")) }
    }
}

/** The orders a window can show its apps in, by id (ui/js/commands/my-apps.js's SORTS); the first is the default.
 *  Each window's choice, and My apps' Show filter, are remembered on this device. */
object LibrarySort {
    private val byName = Comparator<String> { a, b -> java.text.Collator.getInstance().apply { strength = java.text.Collator.PRIMARY }.compare(a, b) }

    val apps: List<Pair<String, Comparator<AppSummary>>> = listOf(
        "recent" to compareByDescending { it.lastUsedAt },
        "used" to compareByDescending<AppSummary> { it.useCount }.thenByDescending { it.lastUsedAt },
        "newest" to compareByDescending { it.createdAt },
        "name" to compareBy(byName) { it.title },
    )
    val gallery: List<Pair<String, Comparator<PublicApp>>> = listOf(
        "recent" to compareByDescending { it.updated },
        "rating" to compareByDescending<PublicApp> { it.rating }.thenByDescending { it.ratings }.thenByDescending { it.updated },
        "ratings" to compareByDescending<PublicApp> { it.ratings }.thenByDescending { it.rating },
        "name" to compareBy(byName) { it.title },
    )

    fun label(id: String, gallery: Boolean): String = when (id) {
        "recent" -> if (gallery) tr("Recently updated") else tr("Recently used")
        "used" -> tr("Most used")
        "newest" -> tr("Newest")
        "rating" -> tr("Top rated")
        "ratings" -> tr("Most rated")
        else -> tr("Name")
    }

    /** My apps' Show filter: all, only yours, or only downloaded ones. */
    val shows = listOf("all", "mine", "downloaded")

    fun showLabel(id: String): String = when (id) {
        "mine" -> tr("My apps only")
        "downloaded" -> tr("Downloaded only")
        else -> tr("All")
    }

    private fun prefs(context: android.content.Context) = context.getSharedPreferences("tinker", android.content.Context.MODE_PRIVATE)
    fun saved(context: android.content.Context, key: String, ids: List<String>): String =
        prefs(context).getString(key, null)?.takeIf { it in ids } ?: ids.first()
    fun save(context: android.content.Context, key: String, id: String) = prefs(context).edit().putString(key, id).apply()
}

/** A menu button of one choice out of `ids` (Sort, Show). */
@Composable
private fun ChoiceMenu(title: String, ids: List<String>, chosen: String, label: (String) -> String, onChoose: (String) -> Unit) {
    var open by remember { mutableStateOf(false) }
    Box {
        OutlinedButton(onClick = { open = true }, Modifier.width(180.dp), shape = RoundedCornerShape(12.dp)) {
            Text(label(chosen), Modifier.weight(1f), maxLines = 1, overflow = TextOverflow.Ellipsis)
            Icon(Icons.Default.ArrowDropDown, contentDescription = title)
        }
        DropdownMenu(open, { open = false }) {
            for (id in ids) DropdownMenuItem(
                text = { Text(label(id), fontWeight = if (id == chosen) FontWeight.SemiBold else FontWeight.Normal) },
                onClick = { open = false; onChoose(id) },
            )
        }
    }
}

/** The filter, the category menu, and gallery or list. `category` "" is all of them. `menus` are the window's own (Show, Sort). */
@Composable
private fun OverlayBar(prompt: String, search: String, onSearch: (String) -> Unit, category: String, onCategory: (String) -> Unit, grid: Boolean, onGrid: (Boolean) -> Unit, menus: @Composable () -> Unit = {}) {
    Row(horizontalArrangement = Arrangement.spacedBy(12.dp), verticalAlignment = Alignment.CenterVertically) {
        OutlinedTextField(
            search, onSearch, Modifier.weight(1f), placeholder = { Text(prompt) }, singleLine = true,
            leadingIcon = { Icon(Icons.Default.Search, contentDescription = null) },
            shape = RoundedCornerShape(12.dp),
        )
        var open by remember { mutableStateOf(false) }
        Box {
            OutlinedButton(onClick = { open = true }, Modifier.width(200.dp), shape = RoundedCornerShape(12.dp)) {
                Text(if (category.isEmpty()) tr("All categories") else Category.name(category), Modifier.weight(1f))
                Icon(Icons.Default.ArrowDropDown, contentDescription = null)
            }
            DropdownMenu(open, { open = false }) {
                DropdownMenuItem(text = { Text(tr("All categories")) }, onClick = { open = false; onCategory("") })
                for (id in Category.byName) DropdownMenuItem(text = { Text(Category.name(id)) }, onClick = { open = false; onCategory(id) })
            }
        }
        menus()
        FilledIconToggleButton(checked = !grid, onCheckedChange = { onGrid(!it) }) {
            Icon(Icons.AutoMirrored.Filled.List, contentDescription = if (grid) tr("Show as a list") else tr("Show as a gallery"))
        }
    }
}

/** A section's heading, in small capitals as on the desktop. */
private fun LazyGridScope.section(text: String) {
    item(span = { GridItemSpan(maxLineSpan) }, contentType = "section") {
        Text(
            text.uppercase(), Modifier.padding(top = 8.dp), letterSpacing = 1.sp,
            style = MaterialTheme.typography.labelLarge, color = MaterialTheme.colorScheme.onSurfaceVariant,
        )
    }
}

private fun cells(grid: Boolean) = if (grid) GridCells.Adaptive(230.dp) else GridCells.Fixed(1)

// MARK: My apps

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun MyAppsOverlay(model: AppModel) {
    val workbench = model.workbench
    var search by rememberSaveable { mutableStateOf("") }
    var category by rememberSaveable { mutableStateOf("") }
    var grid by rememberSaveable { mutableStateOf(true) }
    val context = androidx.compose.ui.platform.LocalContext.current
    val sorts = LibrarySort.apps.map { it.first }
    var sort by remember { mutableStateOf(LibrarySort.saved(context, "sort.apps", sorts)) }
    var show by remember { mutableStateOf(LibrarySort.saved(context, "apps.show", LibrarySort.shows)) }
    val close = { workbench.overlay = null }

    if (workbench.showDeleted) {
        BackHandler { workbench.showDeleted = false }
        Column(Modifier.padding(start = 20.dp, end = 20.dp, top = 20.dp)) {
            OverlayHeader(tr("Recently Deleted"), "", close, back = { workbench.showDeleted = false })
            DeletedList(model)
        }
        return
    }

    val shown = model.apps.filter { a ->
        (category.isEmpty() || (a.category ?: "other") == category) &&
            (search.isEmpty() || a.title.contains(search, true) || a.prompt.contains(search, true))
    }.sortedWith(LibrarySort.apps.first { it.first == sort }.second)
    val mine = if (show == "downloaded") emptyList() else shown.filter { !it.downloaded }
    val downloaded = if (show == "mine") emptyList() else shown.filter { it.downloaded }

    Column(Modifier.padding(start = 28.dp, end = 20.dp, top = 24.dp)) {
        OverlayHeader(tr("My apps"), if (model.apps.size == 1) tr("1 saved app") else "${model.apps.size} saved apps", close) {
            var menu by remember { mutableStateOf(false) }
            Box {
                IconButton(onClick = { menu = true }) { Icon(Icons.Default.MoreVert, contentDescription = tr("Library options")) }
                DropdownMenu(menu, { menu = false }) {
                    if (model.role.usesTools) DropdownMenuItem(text = { Text(tr("Recently Deleted")) }, onClick = { menu = false; workbench.showDeleted = true })
                    DropdownMenuItem(text = { Text(tr("Layouts")) }, onClick = { menu = false; workbench.showLayouts = true })
                    if (model.role.createsApps) {
                        DropdownMenuItem(text = { Text(tr("Open a file…")) }, onClick = { menu = false; workbench.importing = true })
                    }
                    DropdownMenuItem(text = { Text(tr("Refresh")) }, onClick = { menu = false; model.refresh() })
                }
            }
        }
        Spacer(Modifier.size(16.dp))
        OverlayBar(tr("Filter by name or request…"), search, { search = it }, category, { category = it }, grid, { grid = it }) {
            ChoiceMenu(tr("Show"), LibrarySort.shows, show, LibrarySort::showLabel) { show = it; LibrarySort.save(context, "apps.show", it) }
            ChoiceMenu(tr("Sort"), sorts, sort, { LibrarySort.label(it, gallery = false) }) { sort = it; LibrarySort.save(context, "sort.apps", it) }
        }
        if (model.offline) {
            Text(
                tr("Offline: the apps kept on this device"), Modifier.padding(top = 8.dp),
                style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
        PullToRefreshBox(model.isRefreshing, { model.refresh() }, Modifier.fillMaxSize()) {
            when {
                mine.isNotEmpty() || downloaded.isNotEmpty() -> LazyVerticalGrid(
                    cells(grid), Modifier.fillMaxSize(),
                    contentPadding = PaddingValues(top = 12.dp, bottom = 24.dp, end = 8.dp),
                    horizontalArrangement = Arrangement.spacedBy(20.dp), verticalArrangement = Arrangement.spacedBy(if (grid) 20.dp else 10.dp),
                ) {
                    if (mine.isNotEmpty()) {
                        section(tr("My apps"))
                        items(mine, key = { it.id }) { LibraryTile(model, it, grid) }
                    }
                    if (downloaded.isNotEmpty()) {
                        section(tr("Downloaded apps"))
                        items(downloaded, key = { it.id }) { LibraryTile(model, it, grid) }
                    }
                }
                model.apps.isEmpty() && model.listError != null -> Message(
                    tr("Could not load apps"), model.listError!!, warning = true, action = tr("Try again") to { model.refresh() },
                )
                model.apps.isEmpty() && model.isRefreshing -> Box(Modifier.fillMaxSize(), Alignment.Center) { CircularProgressIndicator() }
                model.apps.isEmpty() -> Message(tr("No saved apps yet"), tr("Everything you build is saved here."))
                else -> Message(tr("Nothing matches the filter."), "")
            }
        }
    }
}

/** An app in My apps: its picture, name, how often it was opened, its request, its category, and
 *  delete. A long press gives the app's menu, or moved, drags the app onto the stage's windows. */
@Composable
private fun LibraryTile(model: AppModel, app: AppSummary, grid: Boolean) {
    val workbench = model.workbench
    var menu by remember { mutableStateOf(false) }
    var confirmDelete by remember { mutableStateOf(false) }
    val title = app.title.ifEmpty { tr("Untitled") }
    val opened = if (app.useCount > 1) tr("opened %lld× · %@", app.useCount, relative(app.lastUsedAt)) else relative(app.lastUsedAt)

    Box {
        val tile = Modifier.fillMaxWidth().clip(RoundedCornerShape(16.dp))
            .outlined(MaterialTheme.colorScheme.outlineVariant)
            .clickable { model.openPicked(app) }
            .stageDragSource(model, { StageDrag.Item.App(app) }, held = { menu = true })
            .semantics { onLongClick { menu = true; true } }
        val text = @Composable { m: Modifier ->
            Column(m, verticalArrangement = Arrangement.spacedBy(3.dp)) {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Text(title, style = MaterialTheme.typography.titleMedium, maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.weight(1f, fill = false))
                    if (app.isPublic) Text("  🌐", fontSize = 13.sp)
                }
                Text(opened, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant, maxLines = 1)
                Text(
                    app.prompt.split(" → ").first(), style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant, maxLines = 2, minLines = if (grid) 2 else 1,
                    overflow = TextOverflow.Ellipsis,
                )
            }
        }
        val foot: @Composable RowScope.() -> Unit = {
            OutlinedButton(onClick = { workbench.categoryOf = app }, shape = RoundedCornerShape(8.dp), contentPadding = PaddingValues(horizontal = 12.dp)) {
                Text(Category.name(app.category ?: "other"), style = MaterialTheme.typography.labelLarge)
                Icon(Icons.Default.ArrowDropDown, contentDescription = null)
            }
            if (grid) Spacer(Modifier.weight(1f))
            IconButton(onClick = { confirmDelete = true }, Modifier.size(36.dp)) {
                Icon(Icons.Default.Close, contentDescription = tr("Delete this app"), Modifier.size(18.dp), tint = MaterialTheme.colorScheme.onSurfaceVariant)
            }
        }
        val picture: ImageBitmap? = model.thumbs[app.id]
        if (grid) {
            Column(tile.padding(14.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
                AppPicture(title, picture, corner = 10.dp)
                text(Modifier)
                Row(verticalAlignment = Alignment.CenterVertically) { foot() }
            }
        } else {
            Row(tile.padding(10.dp), horizontalArrangement = Arrangement.spacedBy(16.dp), verticalAlignment = Alignment.CenterVertically) {
                AppPicture(title, picture, Modifier.width(120.dp), corner = 8.dp)
                text(Modifier.weight(1f))
                foot()
            }
        }
        DropdownMenu(menu, { menu = false }) { AppMenuItems(model, app) { menu = false } }
    }
    if (confirmDelete) {
        androidx.compose.material3.AlertDialog(
            onDismissRequest = { confirmDelete = false },
            title = { Text(tr("Delete “%@”?", title)) },
            text = { Text(tr("You can restore it from Recently Deleted.")) },
            confirmButton = {
                androidx.compose.material3.TextButton(onClick = { confirmDelete = false; model.launch { model.delete(app) } }) {
                    Text(tr("Delete"), color = MaterialTheme.colorScheme.error)
                }
            },
            dismissButton = { androidx.compose.material3.TextButton(onClick = { confirmDelete = false }) { Text(tr("Cancel")) } },
        )
    }
}

// MARK: the Gallery

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun GalleryOverlay(model: AppModel) {
    val workbench = model.workbench
    val list = remember { PublicList() }
    var search by rememberSaveable { mutableStateOf("") }
    var category by rememberSaveable { mutableStateOf("") }
    // "" is all of them, "none" the apps without one, otherwise "ds:" and its name.
    var design by rememberSaveable { mutableStateOf("") }
    var grid by rememberSaveable { mutableStateOf(true) }
    var hideMine by rememberSaveable { mutableStateOf(false) }
    val context = androidx.compose.ui.platform.LocalContext.current
    // Without ratings, the orders by stars mean nothing.
    val sorts = LibrarySort.gallery.map { it.first }.filter { model.ratingsOn || it !in listOf("rating", "ratings") }
    var sort by remember { mutableStateOf(LibrarySort.saved(context, "sort.discover", sorts)) }
    val close = { workbench.overlay = null; workbench.publicApp = null }
    val query = PublicQuery(search.trim(), category, design, sort.takeIf { it in sorts } ?: sorts.first(), hideMine)
    LaunchedEffect(query) {
        // A moment after a filter changes (the first time at once), so typing asks only once.
        if (list.apps != null) kotlinx.coroutines.delay(300)
        list.load(model, query)
    }

    workbench.publicApp?.let { app ->
        BackHandler { workbench.publicApp = null }
        Column(Modifier.padding(start = 20.dp, end = 20.dp, top = 20.dp)) {
            OverlayHeader(app.title, "", close, back = { workbench.publicApp = null })
            PublicAppPage(model, app)
        }
        return
    }

    val designs = list.designs
    val shown = list.apps ?: emptyList()
    Column(Modifier.padding(start = 28.dp, end = 20.dp, top = 24.dp)) {
        OverlayHeader(tr("Discover public apps"), tr("%lld shown. Opening someone else’s app copies it into your library.", list.total), close) {
            FilledIconToggleButton(checked = hideMine, onCheckedChange = { hideMine = it }) {
                Icon(Icons.Default.Person, contentDescription = tr("Hide my apps"))
            }
        }
        Spacer(Modifier.size(16.dp))
        OverlayBar(tr("Filter by name, request or person…"), search, { search = it }, category, { category = it }, grid, { grid = it }) {
            if (designs.isNotEmpty()) {
                ChoiceMenu(tr("Design system"), listOf("") + designs.map { "ds:$it" } + "none", design, {
                    when (it) {
                        "" -> tr("All design systems")
                        "none" -> tr("None")
                        else -> it.removePrefix("ds:")
                    }
                }) { design = it }
            }
            ChoiceMenu(tr("Sort"), sorts, sort.takeIf { it in sorts } ?: sorts.first(), { LibrarySort.label(it, gallery = true) }) {
                sort = it
                LibrarySort.save(context, "sort.discover", it)
            }
        }
        PullToRefreshBox(false, { model.launch { list.load(model) } }, Modifier.fillMaxSize()) {
            when {
                list.error != null && list.apps == null -> Message(
                    tr("Could not load the shared apps"), list.error!!, warning = true,
                    action = tr("Try again") to { model.launch { list.load(model) } },
                )
                list.apps == null -> Box(Modifier.fillMaxSize(), Alignment.Center) { CircularProgressIndicator() }
                shown.isEmpty() -> Message(tr("Nothing shared yet"), tr("Apps people on this server make public appear here."))
                else -> LazyVerticalGrid(
                    cells(grid), Modifier.fillMaxSize(),
                    contentPadding = PaddingValues(top = 12.dp, bottom = 24.dp, end = 8.dp),
                    horizontalArrangement = Arrangement.spacedBy(20.dp), verticalArrangement = Arrangement.spacedBy(if (grid) 20.dp else 10.dp),
                ) {
                    items(shown, key = { it.key }) {
                        LaunchedEffect(it.key) { list.reached(model, it) }
                        GalleryTile(model, it, grid)
                    }
                }
            }
        }
    }
}

/** A public app in the Gallery: its picture, name, stars, who made it, its request. */
@Composable
private fun GalleryTile(model: AppModel, app: PublicApp, grid: Boolean) {
    val image = rememberPublicThumb(app, model)
    val tile = Modifier.fillMaxWidth().clip(RoundedCornerShape(16.dp))
        .outlined(MaterialTheme.colorScheme.outlineVariant)
        .clickable { model.workbench.publicApp = app }
    val text = @Composable { m: Modifier ->
        Column(m, verticalArrangement = Arrangement.spacedBy(3.dp)) {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                Text(app.title, style = MaterialTheme.typography.titleMedium, maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.weight(1f, fill = false))
                Text(
                    Category.name(app.category ?: "other"), style = MaterialTheme.typography.labelSmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    modifier = Modifier.outlined(MaterialTheme.colorScheme.outlineVariant, 50.dp).padding(horizontal = 7.dp, vertical = 2.dp),
                )
            }
            if (model.ratingsOn && app.ratings > 0) {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Stars(app.rating, 11)
                    Text(" (${app.ratings})", style = MaterialTheme.typography.labelSmall)
                }
            }
            Text(
                listOf(if (app.mine) tr("You") else app.ownerName, relative(app.updated)).filter { it.isNotEmpty() }.joinToString(" · "),
                style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant, maxLines = 1,
            )
            Text(
                app.blurb, style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant, maxLines = 2, minLines = if (grid) 2 else 1,
                overflow = TextOverflow.Ellipsis,
            )
        }
    }
    Box {
        if (grid) {
            Column(tile.padding(14.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
                AppPicture(app.title, image, corner = 10.dp)
                text(Modifier)
            }
        } else {
            Row(tile.padding(10.dp), horizontalArrangement = Arrangement.spacedBy(16.dp), verticalAlignment = Alignment.CenterVertically) {
                AppPicture(app.title, image, Modifier.width(120.dp), corner = 8.dp)
                text(Modifier.weight(1f))
            }
        }
        // The comments button: all of the app's comments, without opening its page.
        CommentsButton(model, app, Modifier.align(Alignment.TopEnd), background = true)
    }
}
