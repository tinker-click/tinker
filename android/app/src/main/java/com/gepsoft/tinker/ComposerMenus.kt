package com.gepsoft.tinker

import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.grid.items
import androidx.compose.foundation.lazy.grid.rememberLazyGridState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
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
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.IntRect
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.LayoutDirection
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.Popup
import androidx.compose.ui.window.PopupPositionProvider
import androidx.compose.ui.window.PopupProperties
import kotlinx.coroutines.launch

// The hamburger's two menus (ui/js/composer/menu.js): its panel, with the last files added over my
// last apps beside the latest public ones, and the command menu. The panel always unfolds above the
// message box; the commands stack on top of it, or below the box on the empty stage where the box is
// in the middle. A tap in either keeps both open; anywhere else closes them.

/** The popup covers the window, so both menus can be placed around the message box. */
private object FillWindow : PopupPositionProvider {
    override fun calculatePosition(anchorBounds: IntRect, windowSize: IntSize, layoutDirection: LayoutDirection, popupContentSize: IntSize) = IntOffset.Zero
}

/** Both menus, around `box`, the message box in the window. `commands`: the command menu's rows. */
@Composable
fun ComposerMenus(
    model: AppModel, session: StageSession, box: Rect, run: (String) -> Unit, dismiss: () -> Unit,
    commands: @Composable ColumnScope.() -> Unit,
) {
    Popup(popupPositionProvider = FillWindow, onDismissRequest = dismiss, properties = PopupProperties(focusable = true, clippingEnabled = false)) {
        Box(Modifier.fillMaxSize()) {
            Box(Modifier.fillMaxSize().clickable(remember { MutableInteractionSource() }, indication = null, onClick = dismiss))
            val shape = RoundedCornerShape(14.dp)
            val above = !session.isIdle
            Layout(
                content = {
                    Surface(shape = shape, tonalElevation = 2.dp, shadowElevation = 8.dp) {
                        PanelMenu(model, session, run, dismiss)
                    }
                    Surface(shape = shape, tonalElevation = 2.dp, shadowElevation = 8.dp) {
                        Column(Modifier.verticalScroll(rememberScrollState()).padding(vertical = 6.dp), content = commands)
                    }
                },
                modifier = Modifier.fillMaxSize(),
            ) { measurables, constraints ->
                val gap = 8.dp.roundToPx()
                val top = 40.dp.roundToPx() // the status bar
                val bottom = constraints.maxHeight - 32.dp.roundToPx() // the navigation bar
                val width = box.width.toInt()
                val panel = measurables[0].measure(
                    Constraints.fixedWidth(width).copy(maxHeight = (box.top.toInt() - gap - top).coerceAtLeast(0)),
                )
                val panelY = box.top.toInt() - gap - panel.height
                val room = if (above) panelY - gap - top else bottom - box.bottom.toInt() - gap
                val list = measurables[1].measure(
                    Constraints.fixedWidth(width).copy(maxHeight = room.coerceIn(120.dp.roundToPx(), 520.dp.roundToPx())),
                )
                layout(constraints.maxWidth, constraints.maxHeight) {
                    panel.place(box.left.toInt(), panelY)
                    list.place(box.left.toInt(), if (above) panelY - gap - list.height else box.bottom.toInt() + gap)
                }
            }
        }
    }
}

/** The panel: Files, a rule, then My apps | Gallery. */
@Composable
private fun PanelMenu(model: AppModel, session: StageSession, run: (String) -> Unit, dismiss: () -> Unit) {
    var files by remember { mutableStateOf<List<StoredFile>?>(null) }
    var public by remember { mutableStateOf<List<PublicApp>?>(null) }
    /** The Files section unfolded by its "more…": the folder browsed (null: the root) and what is in it. */
    var browsing by remember { mutableStateOf(false) }
    var folder by remember { mutableStateOf<Int?>(null) }
    var folders by remember { mutableStateOf<List<StoredFolder>>(emptyList()) }
    var inFolder by remember { mutableStateOf<List<StoredFile>?>(null) }
    val scope = rememberCoroutineScope()

    LaunchedEffect(Unit) {
        launch {
            files = runCatching {
                model.call { it.fileList("", "", "", 7) }.let { a -> (0 until a.length()).mapNotNull { i -> a.optJSONObject(i)?.let(StoredFile::from) } }
            }.getOrDefault(emptyList()).sortedByDescending { it.created }
        }
        launch {
            public = if (model.onDevice) emptyList() else runCatching { model.call { it.publicPage(PublicQuery(hideMine = true), limit = 4).apps } }.getOrDefault(emptyList())
        }
    }
    val browseTo = { id: Int? ->
        scope.launch {
            try {
                val listed = model.call { c ->
                    val a = c.filePage(id, "", limit = 500).files
                    c.folders() to (0 until a.length()).mapNotNull { i -> a.optJSONObject(i)?.let(StoredFile::from) }
                }
                folders = listed.first
                inFolder = listed.second.sortedWith(compareBy(String.CASE_INSENSITIVE_ORDER) { it.name })
                folder = id
            } catch (e: ApiError) {
                model.show(e.message ?: "")
            }
        }
        Unit
    }
    val useFile = { f: StoredFile ->
        dismiss()
        model.launch { session.attachStored(f) }
    }

    Column(Modifier.verticalScroll(rememberScrollState()).padding(6.dp)) {
        // Files
        val here = folders.firstOrNull { it.id == folder }
        Heading(if (browsing && here != null) "${tr("Files")} › ${here.name}" else tr("Files"))
        val shown = inFolder
        if (browsing && shown != null) {
            val dirs = folders.children(folder)
            val grid = rememberLazyGridState()
            LazyVerticalGrid(GridCells.Adaptive(76.dp), Modifier.fillMaxWidth().height(190.dp), state = grid) {
                if (folder != null) item {
                    PanelFile(FolderIcon, "..", tr("Up one folder")) { browseTo(here?.parent) }
                }
                items(dirs, key = { "d${it.id}" }) { d -> PanelFile(FolderIcon, d.name, d.name) { browseTo(d.id) } }
                items(shown, key = { "f${it.id}" }) { f -> PanelFile(DocumentIcon, f.name, f.name) { useFile(f) } }
                if (dirs.isEmpty() && shown.isEmpty() && folder == null) item { Empty(tr("This is where your files will show")) }
            }
            // Only once the list is scrolled to its end (or has nothing to scroll).
            if (!grid.canScrollForward) More(tr("Open files…")) { dismiss(); run("/files") }
        } else {
            val f = files
            when {
                f == null -> Empty(tr("Loading…"))
                f.isEmpty() -> Empty(tr("This is where your files will show"))
                else -> {
                    val slots = if (model.wideScreen) 7 else 5
                    Row(Modifier.fillMaxWidth()) {
                        for (i in 0 until slots) {
                            val file = f.getOrNull(i)
                            if (file == null) Spacer(Modifier.weight(1f))
                            else Box(Modifier.weight(1f)) { PanelFile(DocumentIcon, file.name, file.name) { useFile(file) } }
                        }
                    }
                    More(tr("more…")) { browsing = true; browseTo(null) }
                }
            }
        }
        HorizontalDivider(Modifier.padding(horizontal = 6.dp, vertical = 2.dp))
        // My apps | Gallery
        // The rule between them is drawn: measuring it to the row's height would leave a gap under the tiles.
        val rule = MaterialTheme.colorScheme.outlineVariant
        Row(
            Modifier.fillMaxWidth().drawBehind {
                drawLine(rule, Offset(size.width / 2, 6.dp.toPx()), Offset(size.width / 2, size.height - 6.dp.toPx()), 1.dp.toPx())
            },
        ) {
            Column(Modifier.weight(1f)) {
                Heading(tr("My apps"))
                val mine = model.apps.sortedByDescending { it.lastUsedAt }.take(4)
                if (mine.isEmpty()) Empty(tr("This is where your apps live"))
                else Tiles(mine.map { a ->
                    PanelTile(a.title, model.thumbs[a.id]) { dismiss(); model.openPicked(a) }
                })
                More(tr("Open My apps…")) { dismiss(); run("/my-apps") }
            }
            Column(Modifier.weight(1f)) {
                Heading(tr("Gallery"))
                val others = public
                when {
                    others == null -> Empty(tr("Loading…"))
                    others.isEmpty() -> Empty(tr("This is where the latest public apps appear"))
                    else -> Tiles(others.take(4).map { a ->
                        PanelTile(a.title, rememberPublicThumb(a, model)) {
                            if (session.busy) model.show(tr("Wait for the current request to finish first."))
                            else {
                                dismiss()
                                model.launch { model.openPublic(a) }
                            }
                        }
                    })
                }
                if (!model.onDevice) More(tr("Open the gallery…")) { dismiss(); run("/discover") }
            }
        }
    }
}

@Composable
private fun Heading(text: String) {
    Text(
        text, Modifier.padding(horizontal = 10.dp, vertical = 4.dp), maxLines = 1, overflow = TextOverflow.Ellipsis,
        style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant,
    )
}

@Composable
private fun Empty(text: String) {
    Text(
        text, Modifier.fillMaxWidth().padding(horizontal = 12.dp, vertical = 16.dp), textAlign = TextAlign.Center,
        style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant,
    )
}

@Composable
private fun ColumnScope.More(text: String, onClick: () -> Unit) {
    Text(
        text, Modifier.align(Alignment.End).clip(RoundedCornerShape(6.dp)).clickable(onClick = onClick).padding(horizontal = 10.dp, vertical = 6.dp),
        style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.primary,
    )
}

/** A file or folder: its icon over its name. */
@Composable
private fun PanelFile(icon: ImageVector, label: String, title: String, onClick: () -> Unit) {
    Column(
        Modifier.fillMaxWidth().clip(RoundedCornerShape(8.dp)).clickable(onClickLabel = title, onClick = onClick).padding(horizontal = 2.dp, vertical = 6.dp),
        horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(4.dp),
    ) {
        Icon(icon, contentDescription = null, Modifier.size(36.dp), tint = MaterialTheme.colorScheme.onSurfaceVariant)
        Text(label, maxLines = 1, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
    }
}

private class PanelTile(val title: String, val image: ImageBitmap?, val onClick: () -> Unit)

/** Apps in two columns: each one's picture (or a coloured tile) over its name. */
@Composable
private fun Tiles(tiles: List<PanelTile>) {
    Column(Modifier.fillMaxWidth().padding(horizontal = 6.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
        for (row in tiles.chunked(2)) {
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp, Alignment.CenterHorizontally)) {
                for (t in row) {
                    Column(
                        Modifier.weight(1f, fill = false).widthIn(max = 110.dp).clip(RoundedCornerShape(8.dp)).clickable(onClickLabel = t.title, onClick = t.onClick).padding(2.dp),
                        horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(3.dp),
                    ) {
                        AppPicture(t.title, t.image, Modifier.fillMaxWidth(), corner = 6.dp)
                        Text(t.title, maxLines = 1, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                    }
                }
            }
        }
    }
}

/** The desktop's folder icon, for the panel's Files section. */
private val FolderIcon: ImageVector by lazy {
    ImageVector.Builder("Folder", 24.dp, 24.dp, 24f, 24f).addPath(
        androidx.compose.ui.graphics.vector.addPathNodes("M3 7a2 2 0 0 1 2-2h4l2 2.5h8a2 2 0 0 1 2 2V18a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z"),
        stroke = androidx.compose.ui.graphics.SolidColor(androidx.compose.ui.graphics.Color.Black), strokeLineWidth = 1.5f,
        strokeLineCap = androidx.compose.ui.graphics.StrokeCap.Round, strokeLineJoin = androidx.compose.ui.graphics.StrokeJoin.Round,
    ).build()
}
