package com.gepsoft.tinker

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.awaitLongPressOrCancellation
import androidx.compose.foundation.gestures.awaitTouchSlopOrCancellation
import androidx.compose.foundation.gestures.detectDragGestures
import androidx.compose.foundation.gestures.drag
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material.icons.automirrored.filled.KeyboardArrowRight
import androidx.compose.material.icons.filled.KeyboardArrowDown
import androidx.compose.material.icons.filled.Close
import androidx.compose.material.icons.filled.Menu
import androidx.compose.material.icons.filled.MoreVert
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.ListItem
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.State
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.composed
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.input.pointer.PointerInputChange
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.input.pointer.positionChange
import androidx.compose.ui.layout.LayoutCoordinates
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.layout.positionInRoot
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.dp
import androidx.core.content.FileProvider
import org.json.JSONArray
import org.json.JSONObject
import uniffi.tinker_ffi.CoreException
import uniffi.tinker_ffi.ExtraWindow
import uniffi.tinker_ffi.LayoutSummary
import uniffi.tinker_ffi.WindowSide
import uniffi.tinker_ffi.isEmptyWindow
import uniffi.tinker_ffi.layoutFileExtension
import java.io.File

// The windows of an app on the stage, as on the desktop (ui/js/widgets/split.js;
// Windows.swift): window 0 is the app, and the model (`split_ui`) or the person
// (Open Beside, `/w`) opens more beside it. On a tablet they are tiled, with
// dividers to drag and a bar on each window to move, swap and close it; a phone
// shows one at a time with tabs to switch. The tiling rules are the engine's
// (`Screen`, tinker_core::screen).

// MARK: tiling

/** How the windows are tiled (`tinker_core::screen::Node`): one window, or a split that
 *  lays its children side by side or one above the other, each with a share in percent. */
sealed interface Tile {
    data class Pane(val n: Int) : Tile
    data class Split(val down: Boolean, val sizes: List<Double>, val children: List<Tile>) : Tile

    /** The same tiling with new sizes for the split at `path`. */
    fun resized(path: List<Int>, sizes: List<Double>): Tile {
        if (this !is Split) return this
        val first = path.firstOrNull() ?: return if (sizes.size == this.sizes.size) copy(sizes = sizes) else this
        if (first >= children.size) return this
        return copy(children = children.toMutableList().also { it[first] = it[first].resized(path.drop(1), sizes) })
    }

    companion object {
        /** From `Screen.layoutJson()`. */
        fun parse(layoutJson: String): Tile = runCatching { node(JSONObject(layoutJson).opt("tree")) }.getOrNull() ?: Pane(0)

        private fun node(any: Any?): Tile? {
            if (any is Number) return Pane(any.toInt())
            val o = any as? JSONObject ?: return null
            val kids = o.optJSONArray("children") ?: return null
            val sizes = o.optJSONArray("sizes") ?: return null
            val children = List(kids.length()) { node(kids.opt(it)) }.filterNotNull()
            if (children.size != sizes.length() || children.size < 2) return null
            return Split(o.optString("split") == "down", List(sizes.length()) { sizes.getDouble(it) }, children)
        }
    }
}

/** Where each window and divider goes in a rectangle (in dp). */
private class TileLayout(tile: Tile, width: Float, height: Float) {
    data class Frame(val x: Float, val y: Float, val w: Float, val h: Float)

    /** A divider between children `after` and `after + 1` of the split at `path`. */
    data class Divider(val path: List<Int>, val after: Int, val down: Boolean, val rect: Frame, val length: Float, val sizes: List<Double>)

    val frames = mutableMapOf<Int, Frame>()
    val dividers = mutableListOf<Divider>()

    init {
        place(tile, Frame(0f, 0f, width, height), emptyList())
    }

    private fun place(tile: Tile, r: Frame, path: List<Int>) {
        when (tile) {
            is Tile.Pane -> frames[tile.n] = r
            is Tile.Split -> {
                val total = maxOf(0f, (if (tile.down) r.h else r.w) - GAP * (tile.children.size - 1))
                var at = if (tile.down) r.y else r.x
                tile.children.forEachIndexed { i, child ->
                    val length = (total * tile.sizes[i] / 100).toFloat()
                    place(child, if (tile.down) Frame(r.x, at, r.w, length) else Frame(at, r.y, length, r.h), path + i)
                    at += length
                    if (i < tile.children.size - 1) {
                        val line = if (tile.down) Frame(r.x, at, r.w, GAP) else Frame(at, r.y, GAP, r.h)
                        dividers += Divider(path, i, tile.down, line, total, tile.sizes)
                        at += GAP
                    }
                }
            }
        }
    }

    companion object {
        const val GAP = 6f
    }
}

// MARK: the stage's windows

/** Window 0 and the extra windows. Every window keeps its place in one list, so a web
 *  view is never rebuilt when the tiling changes (that would restart the app). */
@Composable
fun WindowsStage(model: AppModel, session: StageSession, shown: StageSession.Shown, modifier: Modifier = Modifier) {
    val split = session.panes.isNotEmpty()
    val tiled = model.wideScreen
    // Window 0 restarts with a new version or Restart; the others with new HTML.
    val items = listOf("main-${shown.version}-${session.reloads}" to 0) + session.panes.mapIndexed { i, p -> p.id to i + 1 }
    val origin = remember { mutableStateOf(Offset.Zero) }
    Column(modifier.fillMaxSize()) {
        BoxWithConstraints(Modifier.weight(1f).fillMaxWidth().onGloballyPositioned { origin.value = it.positionInRoot() }) {
            val layout = TileLayout(if (tiled && split) session.tile else Tile.Pane(0), maxWidth.value, maxHeight.value)
            if (tiled) DropArea(model.workbench.drag, session, layout, origin)
            for ((id, index) in items) key(id) {
                val visible = tiled || index == session.page
                // A phone keeps the other windows running, out of sight (1 dp, off screen).
                val f = when {
                    !visible -> TileLayout.Frame(-10f, -10f, 1f, 1f)
                    tiled -> layout.frames[index] ?: TileLayout.Frame(-10f, -10f, 1f, 1f)
                    else -> TileLayout.Frame(0f, 0f, maxWidth.value, maxHeight.value)
                }
                val chrome = tiled && split
                Column(
                    Modifier.offset(f.x.dp, f.y.dp).size(f.w.dp, f.h.dp)
                        .then(if (chrome) Modifier.clip(RoundedCornerShape(10.dp)).border(1.dp, MaterialTheme.colorScheme.outlineVariant, RoundedCornerShape(10.dp)) else Modifier),
                ) {
                    if (chrome) WindowBar(session, index)
                    if (index == 0) {
                        // The page is transparent where the app sets no background: the theme's picture shows there.
                        Box(Modifier.fillMaxSize()) {
                            CornerArt(model)
                            WidgetWebView(model, session, shown.appId, shown.html, session.mainPeer, null, session.pageKey(session.mainPeer) ?: "", Modifier.fillMaxSize())
                        }
                    } else session.panes.getOrNull(index - 1)?.let { pane ->
                        WidgetWebView(model, session, shown.appId, pane.html, pane.id, "Window $index", session.pageKey(pane.id) ?: "", Modifier.fillMaxSize())
                    }
                }
            }
            if (tiled && split) layout.dividers.forEach { DividerHandle(session, it) }
            if (tiled) DropPreview(model.workbench.drag, layout)
        }
        if (!tiled && split) WindowTabs(session)
    }
}

private fun StageSession.windowName(n: Int): String {
    val t = if (n == 0) shown?.title ?: "" else panes.getOrNull(n - 1)?.title ?: ""
    return t.ifEmpty { tr("Window %lld", n) }
}

private val WindowSide.label get() = when (this) {
    WindowSide.RIGHT -> tr("Right of")
    WindowSide.LEFT -> tr("Left of")
    WindowSide.BELOW -> tr("Below")
    WindowSide.ABOVE -> tr("Above")
}

/** A window's title and its actions: add a window beside it, move it next to another, swap, close.
 *  A tap selects it (the selected window's bar is tinted): new apps and requests go to it. */
@Composable
private fun WindowBar(session: StageSession, index: Int) {
    val others = (0..session.panes.size).filter { it != index }
    var menu by remember { mutableStateOf(false) }
    val selected = session.page == index
    val ink = if (selected) MaterialTheme.colorScheme.onPrimaryContainer else MaterialTheme.colorScheme.onSurface
    Row(
        Modifier.fillMaxWidth().height(32.dp)
            .background(if (selected) MaterialTheme.colorScheme.primaryContainer else MaterialTheme.colorScheme.surfaceContainer)
            .clickable { session.page = index }.padding(start = 10.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        // The handle to drag it onto another window.
        Row(
            Modifier.weight(1f).fillMaxHeight().stageDragSource(session.model, { StageDrag.Item.Window(index, session.windowName(index)) }),
            horizontalArrangement = Arrangement.spacedBy(6.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Icon(Icons.Default.Menu, contentDescription = null, Modifier.size(14.dp), tint = ink)
            Text(session.windowName(index), style = MaterialTheme.typography.labelLarge,
                fontWeight = FontWeight.SemiBold, maxLines = 1, overflow = TextOverflow.Ellipsis, color = ink)
        }
        if (index > 0) SetAsideButton(session, index)
        AddWindowButtons(session, index)
        Box {
            IconButton(onClick = { menu = true }, Modifier.size(32.dp)) {
                Icon(Icons.Default.MoreVert, contentDescription = tr("Window actions"), Modifier.size(18.dp))
            }
            DropdownMenu(menu, { menu = false }) {
                AddWindowItems(session, index) { menu = false }
                HorizontalDivider()
                for (n in others) {
                    for (side in WindowSide.entries) {
                        DropdownMenuItem(
                            text = { Text(tr("Move %@ %@", side.label.lowercase(), session.windowName(n))) },
                            onClick = { menu = false; session.moveWindow(index, n, side) },
                        )
                    }
                }
                HorizontalDivider()
                for (n in others) {
                    DropdownMenuItem(text = { Text(tr("Swap with %@", session.windowName(n))) }, onClick = { menu = false; session.swapWindows(index, n) })
                }
                if (index > 0) {
                    HorizontalDivider()
                    DropdownMenuItem(
                        text = { Text(tr("Close Window"), color = MaterialTheme.colorScheme.error) },
                        onClick = { menu = false; session.closeWindow(index) },
                    )
                }
            }
        }
        if (index > 0) {
            // The app in it first, then the window once it is empty.
            IconButton(onClick = { session.closeInWindow(index) }, Modifier.size(32.dp)) {
                Icon(Icons.Default.Close, contentDescription = tr("Close %@", session.windowName(index)), Modifier.size(16.dp))
            }
        }
    }
}

/** The set-aside arrow on an extra window: its app goes to a stage of its own in the rail, and the window
 *  stays, empty (ui/js/widgets/split.js). Only for a saved app, since a stage in the rail opens from the
 *  library; and only with the rail to set it aside in (a phone has no window bars, and no rail either). */
@Composable
private fun SetAsideButton(session: StageSession, index: Int) {
    val model = session.model
    val pane = session.panes.getOrNull(index - 1) ?: return
    val app by produceState<Int?>(null, pane.id) {
        if (!isEmptyWindow(ExtraWindow(pane.title, pane.html, false))) {
            value = runCatching { model.call { it.findByHtml(pane.html) } }.getOrNull()
        }
    }
    val id = app ?: return
    // The stage in front is that app already: there is no second stage to give it.
    if (!model.rail || model.workbench.selection == Workbench.Destination.App(id)) return
    IconButton(onClick = { session.setAside(index, id) }, Modifier.size(32.dp)) {
        Icon(Icons.AutoMirrored.Filled.ArrowBack, contentDescription = tr("Set the app aside (the window stays, empty)"), Modifier.size(16.dp))
    }
}

/** The split arrows: an empty window to the right of window `index`, or below it, taking half of it. */
@Composable
private fun AddWindowButtons(session: StageSession, index: Int) {
    IconButton(onClick = { session.addWindow(index, WindowSide.RIGHT) }, Modifier.size(32.dp)) {
        Icon(Icons.AutoMirrored.Filled.KeyboardArrowRight, contentDescription = tr("Add a window to the right"), Modifier.size(18.dp))
    }
    IconButton(onClick = { session.addWindow(index, WindowSide.BELOW) }, Modifier.size(32.dp)) {
        Icon(Icons.Default.KeyboardArrowDown, contentDescription = tr("Add a window below"), Modifier.size(18.dp))
    }
}

/** The same, as menu items (the stage's menu, while the app is alone on screen). */
@Composable
fun AddWindowItems(session: StageSession, index: Int, close: () -> Unit) {
    DropdownMenuItem(text = { Text(tr("Add a window to the right")) }, onClick = { close(); session.addWindow(index, WindowSide.RIGHT) })
    DropdownMenuItem(text = { Text(tr("Add a window below")) }, onClick = { close(); session.addWindow(index, WindowSide.BELOW) })
}

/** Drag to share the space between two windows. */
@Composable
private fun DividerHandle(session: StageSession, d: TileLayout.Divider) {
    val density = LocalDensity.current
    var start by remember(d.path, d.after) { mutableStateOf<List<Double>?>(null) }
    var moved by remember { mutableStateOf(0f) }
    val reach = 22f
    // Move `percent` from the child after the divider to the one before it.
    fun shifted(sizes: List<Double>, percent: Double): List<Double> {
        val s = sizes.toMutableList()
        val a = d.after
        val b = a + 1
        if (b >= s.size) return s
        val pair = s[a] + s[b]
        val least = minOf(5.0, pair / 2)
        s[a] = (s[a] + percent).coerceIn(least, pair - least)
        s[b] = pair - s[a]
        return s
    }
    val x = if (d.down) d.rect.x else d.rect.x + d.rect.w / 2 - reach / 2
    val y = if (d.down) d.rect.y + d.rect.h / 2 - reach / 2 else d.rect.y
    Box(
        Modifier.offset(x.dp, y.dp).size(if (d.down) d.rect.w.dp else reach.dp, if (d.down) reach.dp else d.rect.h.dp)
            .pointerInput(d.path, d.after) {
                detectDragGestures(
                    onDragStart = { start = d.sizes; moved = 0f },
                    onDragEnd = {
                        start?.let { session.resize(d.path, shifted(it, moved / maxOf(d.length, 1f) * 100.0)) }
                        start = null
                    },
                    onDragCancel = { start = null },
                ) { change, drag ->
                    change.consume()
                    moved += with(density) { (if (d.down) drag.y else drag.x).toDp().value }
                    start?.let { session.previewResize(d.path, shifted(it, moved / maxOf(d.length, 1f) * 100.0)) }
                }
            },
        Alignment.Center,
    ) {
        Box(
            Modifier.size(if (d.down) 44.dp else 4.dp, if (d.down) 4.dp else 44.dp).clip(RoundedCornerShape(50))
                .background(if (start != null) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.outline.copy(alpha = 0.5f)),
        )
    }
}

/** The phone shows one window at a time: tabs to switch. */
@Composable
private fun WindowTabs(session: StageSession) {
    Row(
        Modifier.fillMaxWidth().background(MaterialTheme.colorScheme.surfaceContainer).horizontalScroll(rememberScrollState())
            .padding(horizontal = 12.dp, vertical = 6.dp),
        horizontalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        for (n in 0..session.panes.size) {
            val on = session.page == n
            Text(
                session.windowName(n),
                Modifier.clip(RoundedCornerShape(50))
                    .background(if (on) MaterialTheme.colorScheme.primary.copy(alpha = 0.18f) else MaterialTheme.colorScheme.outline.copy(alpha = 0.1f))
                    .clickable { session.page = n }.padding(horizontal = 12.dp, vertical = 6.dp),
                fontWeight = if (on) FontWeight.SemiBold else FontWeight.Normal, maxLines = 1,
            )
        }
    }
}

// MARK: dragging and dropping

/**
 * A window (from its bar) or a saved app (from My apps) being dragged onto a window (Windows.swift's
 * StageDrag, StageDrop). It follows the finger with pointer input, not the system's drag and drop: the
 * web views under the finger would take a system drag themselves. A gesture stays with the view it
 * began on, so My apps goes on existing while its app is dragged, invisible (MainScreen.kt): closing it
 * would end the gesture, and letting go outside a window brings it back. (iOS has no such problem, since
 * its library is a column beside the stage.)
 */
class StageDrag {
    sealed interface Item {
        val title: String
        data class Window(val n: Int, override val title: String) : Item
        data class App(val app: AppSummary) : Item {
            override val title get() = app.title.ifEmpty { tr("Untitled") }
        }
    }

    var item by mutableStateOf<Item?>(null); private set
    /** Where the finger is, in the root's pixels. */
    var at by mutableStateOf(Offset.Zero); private set
    /** The stage on screen and where a point is on its windows, while it shows an app. */
    internal var windows: Pair<StageSession, (Offset) -> DropSpot?>? = null
    /** The stage's place, for an app dropped on a stage with nothing on it. */
    internal var stage: Rect? = null

    fun start(what: Item, position: Offset) {
        item = what
        at = position
    }

    fun move(position: Offset) {
        at = position
    }

    fun cancel() {
        item = null
    }

    /** The finger lifted: what was dragged lands where it is, if that is on a window. */
    fun finish(model: AppModel) {
        val dragged = item ?: return
        item = null
        val w = windows
        if (w == null) {
            if (dragged is Item.App && stage?.contains(at) == true) model.openPicked(dragged.app)
            return
        }
        val spot = w.second(at) ?: return
        if (dragged is Item.App) model.workbench.overlay = null
        w.first.drop(dragged, spot)
    }
}

/** Where on the stage something is dropped: window `window`, on the side of it that edge
 *  is nearest (the outer quarter of it, as on iOS), or in its middle (`side` null). */
internal data class DropSpot(val window: Int, val side: WindowSide?)

private fun TileLayout.spot(x: Float, y: Float): DropSpot? {
    val (n, f) = frames.entries.firstOrNull { (_, f) -> x >= f.x && y >= f.y && x < f.x + f.w && y < f.y + f.h } ?: return null
    if (f.w <= 0f || f.h <= 0f) return DropSpot(n, null)
    val u = (x - f.x) / f.w
    val v = (y - f.y) / f.h
    val (near, side) = listOf(u to WindowSide.LEFT, 1 - u to WindowSide.RIGHT, v to WindowSide.ABOVE, 1 - v to WindowSide.BELOW).minBy { it.first }
    return DropSpot(n, side.takeIf { near < 0.25f })
}

/** A window lands: an edge moves it beside that window, the middle swaps the two. An app
 *  lands: an edge opens it beside that window, the middle puts it in that window's place. */
private fun StageSession.drop(item: StageDrag.Item, spot: DropSpot) {
    when (item) {
        is StageDrag.Item.Window -> {
            if (item.n == spot.window) return
            if (spot.side != null) moveWindow(item.n, spot.window, spot.side) else swapWindows(item.n, spot.window)
        }
        is StageDrag.Item.App -> when {
            spot.side != null -> openBeside(item.app, spot.window, spot.side)
            spot.window > 0 -> showInWindow(item.app, spot.window)
            // The app alone on the stage: as when it is picked, the other goes to the rail.
            panes.isEmpty() -> model.workbench.open(item.app.id)
            else -> replaceMain(item.app)
        }
    }
}

/** Tells the drag where this stage's windows are. */
@Composable
private fun DropArea(drag: StageDrag, session: StageSession, layout: TileLayout, origin: State<Offset>) {
    val density = LocalDensity.current.density
    val tiling by rememberUpdatedState(layout)
    DisposableEffect(drag, session, density) {
        val here = session to { at: Offset ->
            tiling.spot((at.x - origin.value.x) / density, (at.y - origin.value.y) / density)
        }
        drag.windows = here
        onDispose { if (drag.windows === here) drag.windows = null }
    }
}

/** What will fill what, under the finger. (On its own: it follows every move of the finger.) */
@Composable
private fun DropPreview(drag: StageDrag, layout: TileLayout) {
    val item = drag.item ?: return
    val spot = drag.windows?.second?.invoke(drag.at) ?: return
    if (item is StageDrag.Item.Window && item.n == spot.window) return
    val f = layout.frames[spot.window] ?: return
    val r = when (spot.side) {
        null -> f
        WindowSide.LEFT -> f.copy(w = f.w / 2)
        WindowSide.RIGHT -> f.copy(x = f.x + f.w / 2, w = f.w / 2)
        WindowSide.ABOVE -> f.copy(h = f.h / 2)
        WindowSide.BELOW -> f.copy(y = f.y + f.h / 2, h = f.h / 2)
    }
    DropBox(Modifier.offset(r.x.dp, r.y.dp).size(r.w.dp, r.h.dp))
}

@Composable
private fun DropBox(modifier: Modifier) {
    val shape = RoundedCornerShape(10.dp)
    Box(
        modifier.clip(shape).background(MaterialTheme.colorScheme.primary.copy(alpha = 0.18f))
            .border(2.dp, MaterialTheme.colorScheme.primary, shape),
    )
}

/** What follows the finger, and for a stage with nothing on it, the stage lit up. Goes over the whole workspace. */
@Composable
fun StageDragLayer(model: AppModel) {
    val drag = model.workbench.drag
    val origin = remember { mutableStateOf(Offset.Zero) }
    val density = LocalDensity.current
    Box(Modifier.fillMaxSize().onGloballyPositioned { origin.value = it.positionInRoot() }) {
        val item = drag.item ?: return@Box
        val stage = drag.stage
        if (item is StageDrag.Item.App && drag.windows == null && stage != null && stage.contains(drag.at)) {
            with(density) {
                DropBox(
                    Modifier.offset((stage.left - origin.value.x).toDp(), (stage.top - origin.value.y).toDp())
                        .size(stage.width.toDp(), stage.height.toDp()),
                )
            }
        }
        val lift = with(density) { 28.dp.toPx() }
        Surface(
            Modifier.offset { IntOffset((drag.at.x - origin.value.x).toInt(), (drag.at.y - origin.value.y - lift).toInt()) },
            shape = RoundedCornerShape(50), tonalElevation = 3.dp, shadowElevation = 8.dp,
        ) {
            Row(
                Modifier.padding(horizontal = 12.dp, vertical = 6.dp),
                horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically,
            ) {
                if (item is StageDrag.Item.App) AppPicture(item.title, model.thumbs[item.app.id], Modifier.width(44.dp), corner = 6.dp)
                Text(item.title, Modifier.widthIn(max = 220.dp), style = MaterialTheme.typography.labelLarge, maxLines = 1, overflow = TextOverflow.Ellipsis)
            }
        }
    }
}

/**
 * Starts a drag from what it is on. Without `held`, as soon as the finger moves. With `held` (My apps'
 * tiles, whose grid scrolls), after a long press: moving then drags, and lifting calls `held`, which is
 * what the long press does otherwise. Goes after the tile's `clickable`, so that it hears first.
 */
fun Modifier.stageDragSource(model: AppModel, item: () -> StageDrag.Item?, held: (() -> Unit)? = null): Modifier = composed {
    val state = model.workbench.drag
    val place = remember { mutableStateOf<LayoutCoordinates?>(null) }
    val haptics = LocalHapticFeedback.current
    val what by rememberUpdatedState(item)
    val onHeld by rememberUpdatedState(held)
    val long = held != null
    onGloballyPositioned { place.value = it }.pointerInput(state, long) {
        fun root(change: PointerInputChange) = place.value?.localToRoot(change.position) ?: change.position
        awaitEachGesture {
            val id = awaitFirstDown().id
            val started = if (long) {
                awaitLongPressOrCancellation(id) ?: return@awaitEachGesture
                haptics.performHapticFeedback(HapticFeedbackType.LongPress)
                var moved = Offset.Zero
                var change: PointerInputChange
                do {
                    change = awaitPointerEvent().changes.firstOrNull { it.id == id } ?: return@awaitEachGesture
                    if (change.isConsumed) return@awaitEachGesture
                    if (!change.pressed) {
                        change.consume()
                        onHeld?.invoke()
                        return@awaitEachGesture
                    }
                    moved += change.positionChange()
                    change.consume()
                } while (moved.getDistance() <= viewConfiguration.touchSlop)
                change
            } else {
                awaitTouchSlopOrCancellation(id) { change, _ -> change.consume() } ?: return@awaitEachGesture
            }
            state.start(what() ?: return@awaitEachGesture, root(started))
            // The finally: this can end with the source itself gone (its window closed under the finger).
            try {
                val lifted = drag(id) { change ->
                    state.move(root(change))
                    change.consume()
                }
                if (lifted) state.finish(model)
            } finally {
                state.cancel()
            }
        }
    }
}

// MARK: saved layouts (Layouts.swift)

/** Open a saved layout on a new stage. */
fun AppModel.openLayout(name: String) {
    try {
        val layout = layoutShelf.load(name)
        workbench.newApp()
        session(workbench.newDestination).openLayout(layout)
        workbench.showLayouts = false
    } catch (e: CoreException) {
        show(e.describe())
    }
}

/** Add a layout file (shared from another device or the desktop) and open it. */
fun AppModel.importLayout(text: String) {
    try {
        val added = layoutShelf.add(text)
        openLayout(added.name)
        show(if (added.renamed) tr("Added as “%@” (the name was taken).", added.name) else tr("Added the layout “%@”.", added.name))
    } catch (e: CoreException) {
        show(tr("Could not open the layout: %@", e.describe()))
    }
}

/** The saved layouts: open, share or delete one. */
@Composable
fun LayoutsDialog(model: AppModel) {
    val context = LocalContext.current
    var revision by remember { mutableIntStateOf(0) }
    val layouts: List<LayoutSummary> = remember(revision) { model.layoutShelf.list() }
    val close = { model.workbench.showLayouts = false }
    /** The stage on show, when it has something to save. */
    val current = model.workbench.selection?.let { model.session(it) }?.takeIf { it.panes.isNotEmpty() }
    fun share(name: String) {
        try {
            val dir = File(context.cacheDir, "export").apply { mkdirs() }
            val file = File(dir, "$name.${layoutFileExtension()}").apply { writeText(model.layoutShelf.export(name)) }
            shareFile(context, file, "application/json")
        } catch (e: CoreException) {
            model.show(e.describe())
        }
    }
    fun delete(name: String) {
        try {
            val file = model.layoutShelf.delete(name)
            revision++
            model.show(tr("Deleted “%@”.", name), tr("Undo")) {
                runCatching { model.layoutShelf.add(file) }
                revision++
            }
        } catch (e: CoreException) {
            model.show(e.describe())
        }
    }
    AlertDialog(
        onDismissRequest = close,
        title = { Text(tr("Layouts")) },
        text = {
            if (layouts.isEmpty()) {
                Text(tr("Open apps beside each other, then choose Save Layout… to keep the whole screen. Open a file… in the library adds a layout someone shared."))
            } else LazyColumn {
                items(layouts, key = { it.name }) { l ->
                    var menu by remember { mutableStateOf(false) }
                    ListItem(
                        modifier = Modifier.clip(RoundedCornerShape(12.dp)).clickable { model.openLayout(l.name) },
                        headlineContent = { Text(l.name, fontWeight = FontWeight.SemiBold) },
                        supportingContent = { Text("${l.windows} windows · saved ${l.saved}") },
                        trailingContent = {
                            Box {
                                IconButton(onClick = { menu = true }) { Icon(Icons.Default.MoreVert, contentDescription = tr("More")) }
                                DropdownMenu(menu, { menu = false }) {
                                    DropdownMenuItem(text = { Text(tr("Share…")) }, onClick = { menu = false; share(l.name) })
                                    DropdownMenuItem(text = { Text(tr("Delete"), color = MaterialTheme.colorScheme.error) }, onClick = { menu = false; delete(l.name) })
                                }
                            }
                        },
                    )
                }
            }
        },
        confirmButton = { TextButton(onClick = close) { Text(tr("Done")) } },
        dismissButton = {
            Box {
                var more by remember { mutableStateOf(false) }
                TextButton(onClick = { more = true }) { Text(tr("More…")) }
                DropdownMenu(more, { more = false }) {
                    DropdownMenuItem(
                        text = { Text(tr("Save current layout…")) },
                        onClick = { more = false; close(); model.workbench.savingLayout = current },
                        enabled = current != null,
                    )
                    // The file picker opens a layout file it is given as a layout.
                    DropdownMenuItem(text = { Text(tr("Import…")) }, onClick = { more = false; close(); model.workbench.importing = true })
                }
            }
        },
    )
}

/** Asks for a name, then saves the stage's screen as a layout (replacing one only when asked). */
@Composable
fun SaveLayoutDialog(model: AppModel, session: StageSession) {
    var name by remember(session) { mutableStateOf(session.title) }
    var taken by remember(session) { mutableStateOf<String?>(null) }
    val close = { model.workbench.savingLayout = null }
    fun save(replace: Boolean) {
        val wanted = name.trim().ifEmpty { tr("Layout") }
        try {
            val saved = session.saveLayout(wanted, replace)
            if (saved != null) {
                close()
                model.show(tr("Saved the layout “%@”.", saved))
            } else {
                taken = wanted
            }
        } catch (e: ApiError) {
            close()
            model.show(e.message ?: tr("Could not save it."))
        }
    }
    val t = taken
    if (t != null) {
        AlertDialog(
            onDismissRequest = { taken = null },
            title = { Text(tr("Replace “%@”?", t)) },
            text = { Text(tr("A layout with this name exists.")) },
            confirmButton = { TextButton(onClick = { save(true) }) { Text(tr("Replace"), color = MaterialTheme.colorScheme.error) } },
            dismissButton = { TextButton(onClick = { taken = null }) { Text(tr("Cancel")) } },
        )
        return
    }
    AlertDialog(
        onDismissRequest = close,
        title = { Text(tr("Save Layout")) },
        text = {
            Column {
                Text(tr("Keeps this app and the windows beside it, to open again with Layouts."))
                OutlinedTextField(name, { name = it }, singleLine = true, label = { Text(tr("Name")) }, modifier = Modifier.padding(top = 8.dp))
            }
        },
        confirmButton = { TextButton(onClick = { save(false) }) { Text(tr("Save")) } },
        dismissButton = { TextButton(onClick = close) { Text(tr("Cancel")) } },
    )
}
