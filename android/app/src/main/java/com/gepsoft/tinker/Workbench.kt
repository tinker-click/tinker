package com.gepsoft.tinker

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue

/**
 * What is open, independent of the layout (Workbench.swift): the tablet workspace
 * and the phone tabs both read it, so a running app survives a change of width
 * (split screen, unfolding, rotating). It lives in the AppModel, so it also
 * survives the activity being recreated.
 */
class Workbench {
    /** A stage: a new conversation, or a saved app. */
    sealed interface Destination {
        /** Each New App gets its own number, so it starts empty. */
        data class New(val n: Int) : Destination
        data class App(val id: Int) : Destination
    }

    /** What the tablet shows over the stage, as the desktop does. */
    enum class Overlay { Apps, Gallery, Groups }

    enum class PhoneTab { Library, Discover, Groups, New }

    /** The stage in front. The one it replaces is parked in the rail. */
    var selection by mutableStateOf<Destination?>(Destination.New(0)); private set
    /** Stages parked beside the one in front, most recent first (the multitasking rail). */
    var parked by mutableStateOf<List<Destination>>(emptyList()); private set
    var overlay by mutableStateOf<Overlay?>(null)
    var phoneTab by mutableStateOf(PhoneTab.New)
    /** The saved app open full screen on the phone. */
    var phoneApp by mutableStateOf<Int?>(null)
    /** Bumped to restart the app on the stage, or when apps change under the open stages. */
    var reloads by mutableIntStateOf(0); private set

    // What the library's menus asked for (shown by LibraryChrome).
    var renaming by mutableStateOf<AppSummary?>(null)
    /** `/rename` with no name: what the model suggests, in the dialog. */
    var renameHint by mutableStateOf<String?>(null)
    /** Duplicate…: asking for the copy's name. */
    var duplicating by mutableStateOf<AppSummary?>(null)
    var versionsOf by mutableStateOf<AppSummary?>(null)
    /** View source…: the app whose code is shown (ViewSource.kt). */
    var viewingSource by mutableStateOf<AppSummary?>(null)
    var publishing by mutableStateOf<AppSummary?>(null)
    var categoryOf by mutableStateOf<AppSummary?>(null)
    /** The Share menu's screens: make public, publish, send, the lists (Sharing.kt). */
    var sharing by mutableStateOf<SharingSheet?>(null)
    /** Groups (Groups.kt): the group open in the Groups tab or window, the form or list over it,
     *  and a count bumped when groups change, for the screens showing them to load again. */
    var openGroup by mutableStateOf<String?>(null)
    var groupSheet by mutableStateOf<GroupSheet?>(null)
    var groupsChanged by mutableIntStateOf(0)
    /** Choosing an `.html` app file to add (Open a file…). */
    var importing by mutableStateOf(false)
    /** Model and settings, from the account menu; `settingsPage`: the screen of it a command opened. */
    var showSettings by mutableStateOf(false)
    var settingsPage by mutableStateOf<SettingsPage?>(null); private set
    /** A slash command's own dialog (/help, /status, …). */
    var commandSheet by mutableStateOf<CommandSheet?>(null)
    /** The stored files (/files). */
    var showFiles by mutableStateOf(false)
    /** Choosing a library file to add (/import-local-db). */
    var importingLibrary by mutableStateOf(false)
    /** `/import-all`: asking before the file that replaces the library on the device is picked. */
    var confirmingReplace by mutableStateOf(false)
    /** The app on the stage fills the screen, without the bars, the rail and the message box (/present). */
    var fullScreen by mutableStateOf(false)
    /** A window or a saved app being dragged onto the stage's windows (Windows.kt). */
    val drag = StageDrag()

    /** The stage the person is looking at: none behind My apps or the Gallery, or on a phone's other tabs. */
    fun stageOnScreen(model: AppModel): StageSession? {
        val app = phoneApp
        val d = when {
            model.wideScreen -> selection.takeIf { overlay == null }
            app != null -> Destination.App(app)
            phoneTab == PhoneTab.New -> newDestination
            else -> null
        }
        return d?.let { model.session(it) }
    }

    fun openSettings(page: SettingsPage? = null) {
        settingsPage = page
        showSettings = true
    }

    fun closeSettings() {
        showSettings = false
        settingsPage = null
    }
    /** The saved layouts. */
    var showLayouts by mutableStateOf(false)
    /** The stage whose screen is being saved as a layout (its name is asked). */
    var savingLayout by mutableStateOf<StageSession?>(null)
    /** Recently Deleted, in My apps (tablet) or the Library tab (phone). */
    var showDeleted by mutableStateOf(false)
    /** A public app's page, in the Gallery (tablet) or Discover (phone). */
    var publicApp by mutableStateOf<PublicApp?>(null)

    private var newCount = 0

    /** The current New App stage. */
    val newDestination: Destination get() = Destination.New(newCount)

    /** Show `d` on the stage, parking what was there. */
    fun show(d: Destination) {
        overlay = null
        val old = selection
        if (old == d) return
        fullScreen = false
        parked = listOfNotNull(old).filter { it != d && !isEmptyNew(it) } + parked.filter { it != d && it != old }
        selection = d
    }

    /** Open a saved app: on the stage (tablet) and full screen (phone). */
    /** The selected stage, when an extra window of it is selected: an app picked goes there. */
    fun selectedWindow(model: AppModel): Pair<StageSession, Int>? {
        if (!model.wideScreen) return null
        val s = selection?.let { model.session(it) } ?: return null
        return s.takeIf { it.page > 0 && it.page <= it.panes.size }?.let { it to it.page }
    }

    fun open(id: Int) {
        show(Destination.App(id))
        phoneApp = id
    }

    /** Start a new, empty conversation and show it. */
    fun newApp() {
        if (!isEmptyNew(selection)) newCount++
        show(newDestination)
        phoneTab = PhoneTab.New
    }

    /** Close the stage in front; the most recently parked one comes back. */
    fun close() {
        fullScreen = false
        val next = parked.firstOrNull()
        parked = parked.drop(1)
        selection = next
        if (selection == null) {
            newCount++
            selection = newDestination
        }
        LiveWebs.purge()
    }

    /** Close the stage in front (`/close`): a new, empty one takes its place. */
    fun closeFront() {
        overlay = null
        phoneApp = null
        fullScreen = false
        newCount++
        selection = newDestination
        phoneTab = PhoneTab.New
        LiveWebs.purge()
    }

    /** Close every stage, the parked ones too (`/clear-all`): a new, empty one is left. */
    fun closeAll() {
        parked = emptyList()
        fullScreen = false
        phoneApp = null
        newCount++
        selection = newDestination
        phoneTab = PhoneTab.New
        LiveWebs.purge()
    }

    /** Bring the most recently parked stage to the front (Ctrl+Tab), or the oldest (Ctrl+Shift+Tab). */
    fun cycle(back: Boolean = false) {
        val next = (if (back) parked.lastOrNull() else parked.firstOrNull()) ?: return
        show(next)
    }

    /** Close a parked stage without bringing it forward. */
    fun closeParked(d: Destination) {
        parked = parked - d
        LiveWebs.purge()
    }

    /** A saved app set aside from a window: a stage of its own in the rail, made when it is brought back. */
    fun setAside(d: Destination) {
        if (d != selection && d !in parked) parked = listOf(d) + parked
    }

    fun restart() {
        reloads++
        LiveWebs.purge()
    }

    /** The app changed in the library: open stages show it afresh. */
    fun reload() {
        reloads++
        LiveWebs.purge()
    }

    /** The app is gone: close it wherever it is open. */
    fun closeApp(id: Int) {
        val d = Destination.App(id)
        parked = parked - d
        if (selection == d) close()
        if (phoneApp == id) phoneApp = null
        LiveWebs.purge()
    }

    /** The stage each destination showed last, to tell an open stage from one let go (LiveWebs.kt). */
    private val stages = mutableMapOf<Destination, StageSession>()

    /** Called by the stage on screen. */
    fun showing(d: Destination, session: StageSession) {
        if (stages.put(d, session) === session) return
        stages.keys.retainAll { isOpen(it) }
        LiveWebs.purge()
    }

    /** The wide layout is in use (set by the AppModel, which knows the window's width). */
    var isWide: () -> Boolean = { true }

    /** Still on the stage, in the rail, or a phone's tab: its pages may keep running. A phone has no rail to
     *  see or close a running app from, so Back from an app's own page stops it. */
    private fun isOpen(d: Destination) = when {
        d is Destination.App && !isWide() -> d.id == phoneApp
        else -> d == selection || d in parked || d == newDestination || (d is Destination.App && d.id == phoneApp)
    }

    fun isOpen(session: StageSession) = stages.any { (d, stage) -> stage === session && isOpen(d) }

    /** Forget everything (signing out). */
    fun reset() {
        parked = emptyList()
        overlay = null
        phoneApp = null
        renaming = null
        versionsOf = null
        viewingSource = null
        publishing = null
        sharing = null
        showDeleted = false
        publicApp = null
        commandSheet = null
        showFiles = false
        fullScreen = false
        phoneTab = PhoneTab.New
        newCount = 0
        selection = Destination.New(0)
        stages.clear()
        LiveWebs.purge()
    }

    /** Whether a stage has nothing on it (set by the AppModel, which holds the stages). */
    var isIdle: (Destination) -> Boolean = { it is Destination.New }

    /** A New App stage nothing has been asked on yet: not worth parking. */
    private fun isEmptyNew(d: Destination?) = d is Destination.New && isIdle(d)
}
