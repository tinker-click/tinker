package com.gepsoft.tinker

import androidx.activity.compose.BackHandler
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.scaleIn
import androidx.compose.animation.scaleOut
import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.displayCutout
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material.icons.automirrored.filled.List
import androidx.compose.material.icons.automirrored.filled.Send
import androidx.compose.material.icons.filled.Add
import androidx.compose.material.icons.filled.Close
import androidx.compose.material.icons.filled.Edit
import androidx.compose.material.icons.filled.MoreVert
import androidx.compose.material.icons.filled.Refresh
import androidx.compose.material.icons.filled.Person
import androidx.compose.material.icons.filled.Star
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.NavigationBar
import androidx.compose.material3.NavigationBarItem
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Scaffold
import androidx.compose.material3.ScaffoldDefaults
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TopAppBar
import androidx.compose.material3.VerticalDivider
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.layout.boundsInRoot
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.gepsoft.tinker.Workbench.Destination
import com.gepsoft.tinker.Workbench.Overlay
import com.gepsoft.tinker.Workbench.PhoneTab

/**
 * After sign-in (MainView.swift): the tablet workspace on a wide screen, the
 * phone tabs on a narrow one (a phone, or a tablet in a narrow split screen).
 * What is open lives in the Workbench, so it survives the switch.
 */
@Composable
fun MainScreen(model: AppModel) {
    model.darkMode = androidx.compose.foundation.isSystemInDarkTheme()
    // Nothing left to show full screen: come back.
    val workbench = model.workbench
    val nothingShown = workbench.stageOnScreen(model)?.shown == null
    LaunchedEffect(workbench.fullScreen, nothingShown) { if (nothingShown) workbench.fullScreen = false }
    BoxWithConstraints(Modifier.fillMaxSize()) {
        val wide = maxWidth >= 600.dp
        model.wideScreen = wide
        if (wide) WorkspaceScreen(model) else PhoneScreen(model)
        ToastHost(model, Modifier.align(Alignment.BottomCenter))
        OnboardingHost(model)
    }
    LibraryChrome(model)
    if (model.workbench.showSettings) SettingsScreen(model) { model.workbench.closeSettings() }
    if (model.workbench.showLayouts) LayoutsDialog(model)
    model.workbench.savingLayout?.let { SaveLayoutDialog(model, it) }
    CommandChrome(model) { model.workbench.selection?.let { model.session(it) } }
    PopupDialogs(model)
    UpdatePrompt(model)
}

/** The tinker.click wordmark, TINKER in ink and CLICK in blue (cream and light
 *  blue at night), as on the desktop. */
@Composable
fun Wordmark(modifier: Modifier = Modifier) {
    Image(painterResource(R.drawable.wordmark), contentDescription = "Tinker Click", modifier = modifier)
}

// Tablet

/** The stage, with the other open apps in a rail beside it. My apps and the
 *  Gallery open over it, as on the desktop. */
@Composable
private fun WorkspaceScreen(model: AppModel) {
    val workbench = model.workbench
    BackHandler(enabled = workbench.overlay != null) { workbench.overlay = null; workbench.publicApp = null }
    BackHandler(enabled = workbench.fullScreen && workbench.overlay == null) { workbench.fullScreen = false }
    // An app dragged out of My apps: the card steps aside, but stays, since the drag is a gesture on it (StageDrag).
    val cover = if (workbench.drag.item != null) 0f else 1f

    val railShown = model.rail && workbench.parked.isNotEmpty() && !workbench.fullScreen
    Box(Modifier.fillMaxSize().windowInsetsPadding(WindowInsets.safeDrawing)) {
        Row(Modifier.fillMaxSize()) {
            AnimatedVisibility(
                railShown,
                enter = Motion.enter(fadeIn() + androidx.compose.animation.expandHorizontally()),
                exit = Motion.exit(fadeOut() + androidx.compose.animation.shrinkHorizontally()),
            ) {
                Row {
                    TaskRail(model)
                    VerticalDivider()
                }
            }
            Column(Modifier.weight(1f).fillMaxHeight()) {
                if (!workbench.fullScreen) StageBar(model)
                Box(Modifier.weight(1f).fillMaxWidth().onGloballyPositioned { workbench.drag.stage = it.boundsInRoot() }) {
                    // The stage's request box and answer keep clear of the picture in the corner.
                    CompositionLocalProvider(LocalCornerInset provides if (workbench.fullScreen || railShown) 0.dp else 52.dp) {
                        when (val d = workbench.selection) {
                            null -> Message(tr("Choose an app"), tr("Open one from My apps, or describe a new one."))
                            else -> Stage(model, d)
                        }
                    }
                }
            }
        }
        // The person's picture in the bottom-left corner (at the foot of the rail when it shows), under My apps
        // and the Gallery when they open.
        if (!workbench.fullScreen) {
            AccountAvatar(model, modifier = Modifier.align(Alignment.BottomStart).padding(start = if (railShown) 33.dp else 19.dp, bottom = 19.dp))
        }

        AnimatedVisibility(workbench.overlay != null, enter = Motion.enter(fadeIn()), exit = Motion.exit(fadeOut())) {
            Box(
                Modifier.fillMaxSize().alpha(cover).background(Color.Black.copy(alpha = 0.32f))
                    .clickable(remember { MutableInteractionSource() }, indication = null) { workbench.overlay = null },
            )
        }
        AnimatedVisibility(
            workbench.overlay != null, Modifier.align(Alignment.Center).alpha(cover),
            enter = Motion.enter(fadeIn() + scaleIn(initialScale = 0.98f)), exit = Motion.exit(fadeOut() + scaleOut(targetScale = 0.98f)),
        ) {
            workbench.overlay?.let { OverlayCard(model, it) }
        }
        StageDragLayer(model)
    }
}

/** The stage's bar: My apps, Gallery and the account on the left; New app and
 *  Close app on the right. */
@Composable
private fun StageBar(model: AppModel) {
    val workbench = model.workbench
    val session = workbench.selection?.let { d -> key(d, workbench.reloads) { model.session(d) } }
    Row(
        Modifier.fillMaxWidth().height(56.dp).padding(horizontal = 8.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        TextButton(onClick = { workbench.overlay = Overlay.Apps }) {
            Icon(Icons.AutoMirrored.Filled.List, contentDescription = null)
            Spacer(Modifier.width(6.dp))
            Text(tr("My apps"))
        }
        if (!model.onDevice) {
            TextButton(onClick = { workbench.overlay = Overlay.Gallery }) {
                Icon(Icons.Default.Star, contentDescription = null)
                Spacer(Modifier.width(6.dp))
                Text(tr("Gallery"))
            }
            if (model.role.createsApps) {
                TextButton(onClick = { workbench.overlay = Overlay.Groups }) {
                    Icon(Icons.Default.Person, contentDescription = null)
                    Spacer(Modifier.width(6.dp))
                    Text(tr("Groups"))
                }
            }
        }
        AccountMenu(model)
        Text(
            session?.title ?: "",
            Modifier.weight(1f).padding(horizontal = 12.dp),
            style = MaterialTheme.typography.titleMedium, textAlign = TextAlign.Center,
            maxLines = 1, overflow = TextOverflow.Ellipsis,
        )
        if (session != null && (session.shown != null || session.canRebuild)) {
            if (session.shown != null) {
                IconButton(onClick = { session.restart() }) { Icon(Icons.Default.Refresh, contentDescription = tr("Restart app")) }
                FullScreenButton(model)
            }
            // The Share menu on the bar (the desktop's): as a file, public, on the web, to a person.
            session.shown?.appId?.let { id -> model.apps.firstOrNull { it.id == id } }?.let { app -> ShareButton(model, app) }
            var menu by remember { mutableStateOf(false) }
            Box {
                IconButton(onClick = { menu = true }) { Icon(Icons.Default.MoreVert, contentDescription = tr("App options")) }
                DropdownMenu(menu, { menu = false }) { StageMenuItems(model, session) { menu = false } }
            }
        }
        TextButton(onClick = { workbench.newApp() }) {
            Icon(Icons.Default.Add, contentDescription = null)
            Spacer(Modifier.width(6.dp))
            Text(tr("New app"))
        }
        if (workbench.selection is Destination.App) {
            IconButton(onClick = { workbench.close() }) { Icon(Icons.Default.Close, contentDescription = tr("Close app")) }
        }
    }
    HorizontalDivider()
}

/** The app alone on the whole screen. */
@Composable
private fun FullScreenButton(model: AppModel) {
    IconButton(onClick = { model.workbench.fullScreen = true }) {
        Icon(painterResource(R.drawable.ic_fullscreen), contentDescription = tr("Full screen"))
    }
}

/** The other open apps, parked: tap one to bring it back, hold it to close it. */
@OptIn(ExperimentalFoundationApi::class)
@Composable
private fun TaskRail(model: AppModel) {
    val workbench = model.workbench
    LazyColumn(
        Modifier.width(88.dp).fillMaxHeight().background(MaterialTheme.colorScheme.surfaceContainer),
        verticalArrangement = Arrangement.spacedBy(12.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
        // Room at the foot for the person's picture.
        contentPadding = androidx.compose.foundation.layout.PaddingValues(top = 12.dp, bottom = 60.dp),
    ) {
        items(workbench.parked, key = { it.toString() }) { d ->
            val title = when (d) {
                is Destination.App -> model.apps.firstOrNull { it.id == d.id }?.title?.ifEmpty { tr("Untitled") } ?: tr("App")
                // A new stage shows what it made (or was asked for) once it has something.
                is Destination.New -> model.session(d).let { s -> s.title.ifEmpty { s.prompts.firstOrNull() ?: tr("New app") } }
            }
            val picture = (d as? Destination.App)?.id ?: model.session(d).shown?.appId
            var menu by remember { mutableStateOf(false) }
            Box {
                Column(
                    Modifier.width(76.dp).clip(RoundedCornerShape(12.dp))
                        .combinedClickable(onClick = { workbench.show(d) }, onLongClick = { menu = true })
                        .padding(4.dp),
                    horizontalAlignment = Alignment.CenterHorizontally,
                ) {
                    AppPicture(title, picture?.let { model.thumbs[it] }, Modifier.width(68.dp), corner = 8.dp)
                    Text(
                        title, style = MaterialTheme.typography.labelSmall, maxLines = 2,
                        overflow = TextOverflow.Ellipsis, textAlign = TextAlign.Center, modifier = Modifier.padding(top = 4.dp),
                    )
                }
                DropdownMenu(expanded = menu, onDismissRequest = { menu = false }) {
                    DropdownMenuItem(text = { Text(tr("Close")) }, onClick = { menu = false; workbench.closeParked(d) })
                }
            }
        }
    }
}

/** My apps or the Gallery, in a card over the stage (LibraryOverlay.kt). */
@Composable
private fun OverlayCard(model: AppModel, overlay: Overlay) {
    Surface(
        Modifier.widthIn(max = 1400.dp).fillMaxWidth(0.94f).fillMaxHeight(0.92f),
        shape = RoundedCornerShape(22.dp), tonalElevation = 2.dp, shadowElevation = 12.dp,
    ) {
        when (overlay) {
            Overlay.Apps -> MyAppsOverlay(model)
            Overlay.Gallery -> GalleryOverlay(model)
            Overlay.Groups -> GroupsOverlay(model)
        }
    }
}

/** The stage for a destination: a new stage after the library changed under it. */
@Composable
private fun Stage(model: AppModel, d: Destination, modifier: Modifier = Modifier) {
    key(d, model.workbench.reloads) {
        val session = model.session(d)
        SideEffect { model.workbench.showing(d, session) }
        StageView(model, session, modifier)
    }
}

/** What can be done to the stage: Restart and Rebuild, then the saved app's menu. */
@Composable
private fun StageMenuItems(model: AppModel, session: StageSession, close: () -> Unit) {
    if (session.canRebuild) {
        DropdownMenuItem(text = { Text(tr("Rebuild from scratch")) }, onClick = { close(); session.rebuild() })
    }
    if (session.panes.isNotEmpty()) {
        DropdownMenuItem(text = { Text(tr("Save Layout…")) }, onClick = { close(); model.workbench.savingLayout = session })
    } else if (session.shown != null && model.wideScreen) {
        AddWindowItems(session, 0, close)
    }
    DropdownMenuItem(text = { Text(tr("Layouts…")) }, onClick = { close(); model.workbench.showLayouts = true })
    if (model.role.usesModel) {
        DropdownMenuItem(text = { Text(tr("Ask a question…")) }, onClick = { close(); model.workbench.commandSheet = CommandSheet.Chat })
    }
    session.shown?.appId?.let { id -> model.apps.firstOrNull { it.id == id } }?.let { app ->
        HorizontalDivider()
        AppMenuItems(model, app, onStage = true, close = close)
    }
}

// Phone

/** Tabs: the library to read and run apps in (a page of its own), Discover, and a
 *  stage for making new ones. In full screen the bars go and the same stage stays, so the app keeps running. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun PhoneScreen(model: AppModel) {
    val workbench = model.workbench
    val full = workbench.fullScreen
    val open = workbench.phoneApp
    if (open != null) {
        // A saved app, on a page of its own; its stage takes requests to change it.
        val d = Destination.App(open)
        val session = key(d, workbench.reloads) { model.session(d) }
        BackHandler { workbench.phoneApp = null }
        BackHandler(enabled = full) { workbench.fullScreen = false }
        Scaffold(
            topBar = {
                if (!full) TopAppBar(
                    title = { Text(session.title.ifEmpty { tr("Untitled") }, maxLines = 1, overflow = TextOverflow.Ellipsis) },
                    navigationIcon = {
                        IconButton(onClick = { workbench.phoneApp = null }) { Icon(Icons.AutoMirrored.Filled.ArrowBack, contentDescription = tr("Back")) }
                    },
                    actions = {
                        IconButton(onClick = { session.restart() }) { Icon(Icons.Default.Refresh, contentDescription = tr("Restart app")) }
                        if (session.shown != null) FullScreenButton(model)
                        var menu by remember { mutableStateOf(false) }
                        Box {
                            IconButton(onClick = { menu = true }) { Icon(Icons.Default.MoreVert, contentDescription = tr("App options")) }
                            DropdownMenu(menu, { menu = false }) { StageMenuItems(model, session) { menu = false } }
                        }
                    },
                )
            },
            contentWindowInsets = if (full) WindowInsets.displayCutout else ScaffoldDefaults.contentWindowInsets,
        ) { padding -> Stage(model, d, Modifier.padding(padding)) }
        return
    }

    // A page over a tab: Recently Deleted (Library) or a shared app (Discover).
    val publicApp = workbench.publicApp
    val subpage = when {
        workbench.phoneTab == PhoneTab.Library && workbench.showDeleted -> tr("Recently Deleted")
        workbench.phoneTab == PhoneTab.Discover && publicApp != null -> publicApp.title
        else -> null
    }
    val leave = { workbench.showDeleted = false; workbench.publicApp = null }
    BackHandler(enabled = subpage != null) { leave() }
    BackHandler(enabled = full) { workbench.fullScreen = false }
    val discover = remember { PublicList() }

    Scaffold(
        bottomBar = {
            if (!full) NavigationBar {
                // The person's picture at the left end of the tabs, in the bottom-left corner.
                AccountAvatar(model, modifier = Modifier.align(Alignment.CenterVertically).padding(start = 12.dp, end = 4.dp))
                NavigationBarItem(
                    selected = workbench.phoneTab == PhoneTab.Library, onClick = { workbench.phoneTab = PhoneTab.Library },
                    icon = { Icon(Icons.AutoMirrored.Filled.List, contentDescription = null) }, label = { Text(tr("Library")) },
                )
                if (!model.onDevice) {
                    NavigationBarItem(
                        selected = workbench.phoneTab == PhoneTab.Discover, onClick = { workbench.phoneTab = PhoneTab.Discover },
                        icon = { Icon(Icons.Default.Star, contentDescription = null) }, label = { Text(tr("Discover")) },
                    )
                    if (model.role.createsApps) NavigationBarItem(
                        selected = workbench.phoneTab == PhoneTab.Groups, onClick = { workbench.phoneTab = PhoneTab.Groups },
                        icon = { Icon(Icons.Default.Person, contentDescription = null) }, label = { Text(tr("Groups")) },
                    )
                }
                NavigationBarItem(
                    selected = workbench.phoneTab == PhoneTab.New, onClick = { workbench.phoneTab = PhoneTab.New },
                    icon = { Icon(Icons.Default.Edit, contentDescription = null) }, label = { Text(tr("New")) },
                )
            }
        },
        contentWindowInsets = WindowInsets(0),
    ) { outer ->
        Scaffold(
            Modifier.padding(outer),
            topBar = {
                if (!full) TopAppBar(
                    title = {
                        Text(
                            subpage ?: when (workbench.phoneTab) {
                                PhoneTab.Library -> tr("Apps")
                                PhoneTab.Discover -> tr("Discover")
                                PhoneTab.Groups -> tr("My groups")
                                PhoneTab.New -> ""
                            },
                            maxLines = 1, overflow = TextOverflow.Ellipsis,
                        )
                    },
                    navigationIcon = {
                        if (subpage != null) {
                            IconButton(onClick = leave) { Icon(Icons.AutoMirrored.Filled.ArrowBack, contentDescription = tr("Back")) }
                        }
                    },
                    actions = {
                        if (workbench.phoneTab == PhoneTab.Library && subpage == null) {
                            var menu by remember { mutableStateOf(false) }
                            Box {
                                IconButton(onClick = { menu = true }) { Icon(Icons.Default.MoreVert, contentDescription = tr("Library options")) }
                                DropdownMenu(menu, { menu = false }) {
                                    if (model.role.usesTools) DropdownMenuItem(text = { Text(tr("Recently Deleted")) }, onClick = { menu = false; workbench.showDeleted = true })
                                    DropdownMenuItem(text = { Text(tr("Layouts")) }, onClick = { menu = false; workbench.showLayouts = true })
                                    if (model.role.createsApps) {
                                        DropdownMenuItem(text = { Text(tr("Open a file…")) }, onClick = { menu = false; workbench.importing = true })
                                    }
                                }
                            }
                        }
                        if (workbench.phoneTab == PhoneTab.New) {
                            if (model.session(workbench.newDestination).shown != null) FullScreenButton(model)
                            IconButton(onClick = { workbench.newApp() }) { Icon(Icons.Default.Edit, contentDescription = tr("New app")) }
                        }
                        AccountMenu(model)
                    },
                )
            },
            contentWindowInsets = if (full) WindowInsets.displayCutout else WindowInsets(0),
        ) { inner ->
            Box(Modifier.padding(inner).fillMaxSize()) {
                when (workbench.phoneTab) {
                    PhoneTab.Library ->
                        if (workbench.showDeleted) DeletedList(model) else AppList(model, onOpen = { model.openPicked(it) })
                    PhoneTab.Discover ->
                        if (publicApp != null) PublicAppPage(model, publicApp) else DiscoverList(model, discover)
                    PhoneTab.Groups -> GroupsTab(model)
                    PhoneTab.New -> Stage(model, workbench.newDestination)
                }
            }
        }
    }
}
