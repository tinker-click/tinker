package com.gepsoft.tinker

import android.content.Context
import org.json.JSONObject
import java.text.Normalizer

// The desktop's slash commands (ui/js/commands/registry.js) in the message box
// (SlashCommands.swift). Typing "/" (or "\", easier on some keyboards) lists them;
// Enter or a tap runs one. Each command answers to its English name, its name in
// the interface language and a synonym of the person's own (/synonyms). The names
// and most descriptions come from the desktop (runtime/commands.json, exported by
// scripts/export-commands.py); `aboutHere` says what a few do differently on
// Android. `/r`, `/w`, `/ws`, `/scholar` and `/open-ui` also work inside a request (`RequestFlags`).

/** What a command acts on: the stage whose message box it was typed in. */
class CommandContext(val model: AppModel, val session: StageSession) {
    val workbench get() = model.workbench
    val config get() = model.config
    /** The saved app on screen. */
    val savedApp: AppSummary? get() = session.shown?.appId?.let { id -> model.apps.firstOrNull { it.id == id } }
    val wide get() = model.wideScreen
    fun say(text: String) = model.show(text)
}

class SlashCommand(
    /** The English name, `/settings`. */
    val name: String,
    /** What may follow the name (`on|off`). A command with one waits for it when picked from the list. */
    val argument: String? = null,
    /** Another name of a command listed under its own (`/r`, `/cw`): found when typed, not listed. */
    val alias: Boolean = false,
    val available: (CommandContext) -> Boolean = { true },
    val run: suspend (CommandContext, String) -> Unit,
) {
    /** The desktop's sections (registry.js `commandSections`), in its order. */
    enum class Section(private val english: String, val names: List<String>) {
        Setup("Setup", listOf("/model-login", "/model-logout", "/classification-login", "/classification-logout", "/tinker-login", "/tinker-logout", "/my-account", "/theme", "/status",
            "/settings", "/security", "/allowed-domains", "/connectors", "/privacy-log", "/folders", "/soundfonts", "/speech", "/go-offline")),
        Working("Working", listOf("/ask-question", "/new", "/close", "/prompts-show", "/present", "/rebuild", "/close-window", "/layout")),
        Library("Library", listOf("/my-apps", "/discover", "/app-make-public", "/app-publish-to-web", "/app-unpublish", "/published", "/send-app", "/app-people", "/send-email", "/inbox", "/design-systems", "/app-save", "/app-versions", "/rename", "/app-duplicate", "/app-undo", "/app-redo", "/citations", "/app-delete", "/purge-deleted-apps")),
        Groups("Groups", listOf("/groups", "/new-group", "/join-group", "/share-to-group", "/group-invitations", "/blocked")),
        Files("Files & export", listOf("/files", "/databases", "/save-app", "/open-app", "/export-answer", "/export-to-powerpoint", "/export-to-pdf",
            "/app-export-to-html", "/import-app", "/export-all", "/import-all", "/import-local-db")),
        Diagnostics("Diagnostics", listOf("/debug")),
        General("General", listOf("/go-online", "/help", "/model-tools", "/synonyms", "/welcome")),
        Advanced("Advanced", listOf("/w", "/model", "/effort", "/art", "/stats", "/prompt-select-system", "/prompt-test", "/scholar", "/open-ui", "/like-app", "/r",
            "/mode", "/ws", "/cw", "/clear", "/clear-all", "/auto-fix", "/coach")),
        ;

        val title get() = tr(english)
    }
}

object SlashCommands {
    // MARK: names and descriptions

    /** The desktop's names and descriptions in every language it has (commands.json). */
    private var allTexts: JSONObject? = null

    fun load(context: Context) {
        if (allTexts != null) return
        allTexts = runCatching {
            JSONObject(context.assets.open("runtime/commands.json").use { it.readBytes().decodeToString() })
        }.getOrNull() ?: JSONObject()
    }

    /** The interface language's names and descriptions, English where it has none. */
    private val texts: JSONObject? get() = allTexts?.let { it.optJSONObject(Strings.language) ?: it.optJSONObject("en") }

    /** Typed with a backslash in Portuguese, as on the desktop (its keyboards reach "\" more easily). */
    val slash get() = if (Strings.language.startsWith("pt")) "\\" else "/"

    /** The name in the interface language, if it has its own. */
    fun localName(c: SlashCommand): String? = texts?.optJSONObject("names")?.optString(c.name)?.ifEmpty { null }

    /** The name the list shows: the person's synonym, else the name in the interface language. */
    fun shownName(c: SlashCommand) = slash + (aliases[c.name] ?: localName(c) ?: c.name).drop(1)

    fun about(c: SlashCommand): String =
        aboutHere[c.name]?.let { tr(it) } ?: texts?.optJSONObject("about")?.optString(c.name)?.ifEmpty { null }
            ?: aboutNew[c.name]?.let { tr(it) }
            ?: allTexts?.optJSONObject("en")?.optJSONObject("about")?.optString(c.name) ?: ""

    /** Where a command does something else on Android than on the desktop. */
    private val aboutHere = mapOf(
        "/debug" to "The debug log: what was asked of the model and what came back",
        "/folders" to "Choose the folders on this device that the assistant and apps can read and add files to",
        "/soundfonts" to "Choose the SoundFont that music apps play through, or download and add one",
        "/speech" to "Download and choose the speech model that apps listen with (dictation)",
        "/export-all" to "Save the whole library (apps, versions, files, statistics) to one file",
        "/import-local-db" to "Add everything from a Tinker library file to this library",
        "/go-offline" to "Keep the library on this device instead, without a server",
        "/go-online" to "Leave the library on this device, to sign in to a server",
        "/tinker-login" to "Sign in to a Tinker server",
        "/tinker-logout" to "Sign out of the Tinker server",
        "/mode" to "Show or hide the other open apps beside the stage",
        "/present" to "Show the app on the whole screen",
        "/save-app" to "Share the app on screen as an HTML file",
        "/app-export-to-html" to "Share the app on screen as an HTML file, keeping its request inside",
        "/security" to "Protect the connectors' saved passwords: this device's key, or a password",
        "/art" to "Move, size, fade or hide the theme's corner picture, or add CSS for it (Settings > Theme > Corner picture)",
        "/export-to-pdf" to "Print the app on screen, or save it as a PDF",
        "/open-app" to "Add an HTML app file from this device to the library and open it",
        "/import-app" to "Add an HTML app file from this device to the library",
        "/layout" to "Open the saved layouts, or save the windows on screen: /layout save [name]",
        "/model-tools" to "The tools the model can use; turn some off",
        "/app-save" to "Save what is on screen to the library (apps you make are saved already)",
        "/prompts-show" to "Your earlier requests, to send again or change first",
        "/classification-login" to "Set up the classification model (Jev or another provider)",
        "/classification-logout" to "Forget the classification model set up on this device",
        "/like-app" to "Add /like-app and the name of a saved app to a request, to build the new app with what that one has",
    )

    /** Commands the desktop's export (commands.json) may not have yet: their description until it does. */
    private val aboutNew = mapOf(
        "/my-account" to "Your account: credit, usage and your data",
    )

    /** The desktop's commands with nothing to do on Android. */
    private val notHere = setOf("/check-update", "/quit", "/export-as-widget")

    // MARK: synonyms

    private lateinit var prefs: android.content.SharedPreferences

    fun init(context: Context) {
        prefs = context.getSharedPreferences("tinker", Context.MODE_PRIVATE)
        load(context)
    }

    /** English name → the person's synonym (with its "/"). */
    var aliases: Map<String, String>
        get() = runCatching {
            val o = JSONObject(prefs.getString("commandAliases", "{}") ?: "{}")
            o.keys().asSequence().associateWith { o.getString(it) }
        }.getOrDefault(emptyMap())
        private set(value) { prefs.edit().putString("commandAliases", JSONObject(value).toString()).apply() }

    /** Give `c` a synonym (empty removes it). Returns why not, if it cannot have it. */
    fun setAlias(alias: String, c: SlashCommand): String? {
        var name = alias.trim().lowercase()
        if (name.startsWith("\\")) name = "/" + name.drop(1)
        if (name.isNotEmpty() && !name.startsWith("/")) name = "/$name"
        if (name.isEmpty() || name == "/") {
            aliases = aliases - c.name
            return null
        }
        if (name.length < 2 || name.any { it.isWhitespace() }) return tr("A synonym is one word, like /prefs.")
        find(name)?.takeIf { it.name != c.name }?.let { return tr("%@ is already %@.", name, shownName(it)) }
        aliases = aliases + (c.name to name)
        return null
    }

    // MARK: finding

    /** Lowercase, without accents (German umlauts spell out). */
    fun plain(s: String): String {
        val spelled = s.lowercase().replace("ä", "ae").replace("ö", "oe").replace("ü", "ue").replace("ß", "ss")
        return Normalizer.normalize(spelled, Normalizer.Form.NFD).replace(Regex("\\p{M}+"), "")
    }

    private fun slashed(s: String) = plain(s).let { if (it.startsWith("\\")) "/" + it.drop(1) else it }

    private fun names(c: SlashCommand) = listOfNotNull(c.name, localName(c), aliases[c.name]).map(::plain)

    /** The command a typed name refers to: its English name, its name in the interface
     *  language, or its synonym. */
    fun find(typed: String): SlashCommand? {
        val name = slashed(typed)
        return all.firstOrNull { name in names(it) }
    }

    /** The commands the list shows for what is typed so far (`/se`), in the desktop's order. */
    fun matching(typed: String, ctx: CommandContext): List<SlashCommand> {
        val q = slashed(typed)
        return all.filter { c -> !c.alias && c.available(ctx) && listOf(shownName(c), c.name).any { slashed(it).startsWith(q) } }
    }

    /** The menu (the ☰ button, or a bare "/"), as the desktop's `menuSections`: "Most useful"
     *  and Working first once a model is set up; before that, only what works without one. */
    fun menu(ctx: CommandContext): List<Pair<String, List<SlashCommand>>> {
        val ready = ctx.config.isReady
        fun listed(names: List<String>) = names.mapNotNull { n -> all.firstOrNull { it.name == n } }
            .filter { it.available(ctx) && (ready || it.name in withoutModel) }
        val sections = SlashCommand.Section.entries.map { it.title to listed(it.names) }.toMutableList()
        if (ready) sections.indexOfFirst { it.first == SlashCommand.Section.Working.title }.takeIf { it >= 0 }?.let { sections.add(0, sections.removeAt(it)) }
        if (ready) sections.add(0, tr("Most useful") to listed(mostUseful))
        return sections.filter { it.second.isNotEmpty() }
    }

    private val mostUseful = listOf("/my-apps", "/discover", "/new", "/close", "/files", "/go-online", "/help")

    /** What the menu offers before a model is set up (the desktop's `LOGGED_OUT`). */
    private val withoutModel = setOf("/model-login", "/classification-login", "/classification-logout", "/allowed-domains", "/tinker-login", "/my-account", "/theme", "/settings", "/go-offline",
        "/my-apps", "/discover", "/published", "/send-app", "/app-people", "/send-email", "/inbox", "/databases", "/open-app", "/import-app", "/import-all", "/import-local-db", "/go-online", "/help", "/welcome")

    // MARK: running

    /** Run what was typed if it is a command (not a request with a flag in it). Returns whether it was one. */
    fun handle(typed: String, ctx: CommandContext): Boolean {
        val text = typed.trim()
        if (!(text.startsWith("/") || text.startsWith("\\")) || RequestFlags(text).isRequest) return false
        val parts = text.split(Regex("\\s+"), limit = 2)
        val name = parts[0]
        val args = parts.getOrNull(1)?.trim() ?: ""
        val c = find(name)
        when {
            c == null -> ctx.say(
                if (slashed(name) in notHere) tr("%@ is not available on Android.", name)
                else tr("There is no command %@. Type %@help for the list.", name, slash),
            )
            !c.available(ctx) -> ctx.say(tr("%@ is not available here.", shownName(c)))
            else -> ctx.model.launch { c.run(ctx, args) }
        }
        return true
    }

    /** `on`, `off`, or nothing to switch (in English or the interface language's words). */
    fun onOff(args: String, current: Boolean): Boolean? {
        val a = plain(args)
        return when {
            a.isEmpty() -> !current
            a in listOf("on", "yes", "1", "true", plain(tr("on"))) -> true
            a in listOf("off", "no", "0", "false", plain(tr("off"))) -> false
            else -> null
        }
    }

    // MARK: the list

    private val order = listOf("/model-login", "/classification-login", "/classification-logout", "/model", "/theme", "/art", "/design-systems", "/debug", "/effort", "/auto-fix", "/coach", "/mode",
        "/go-offline", "/ask-question", "/new", "/close", "/clear", "/clear-all", "/present", "/rebuild", "/r", "/w", "/ws", "/scholar", "/open-ui",
        "/like-app", "/citations", "/prompts-show", "/layout", "/close-window", "/cw", "/stats", "/folders", "/soundfonts", "/speech", "/files", "/databases", "/privacy-log", "/app-make-public", "/app-publish-to-web", "/app-unpublish", "/published", "/send-app", "/app-people", "/send-email", "/inbox", "/groups", "/new-group", "/join-group", "/share-to-group", "/group-invitations", "/blocked", "/connectors",
        "/security", "/allowed-domains", "/settings", "/prompt-select-system", "/my-apps", "/rename", "/app-duplicate", "/app-delete", "/purge-deleted-apps", "/app-versions", "/app-undo", "/app-redo",
        "/save-app", "/open-app", "/app-save", "/discover", "/export-answer", "/export-to-powerpoint", "/export-to-pdf",
        "/app-export-to-html", "/export-app", "/import-app", "/export-all", "/import-all", "/import-local-db", "/status", "/model-logout",
        "/tinker-login", "/tinker-logout", "/my-account", "/go-online", "/help", "/model-tools", "/prompt-test", "/synonyms", "/welcome")

    private val admin: (CommandContext) -> Boolean = { it.model.role.changesModel }
    private val usesModel: (CommandContext) -> Boolean = { it.model.role.usesModel }
    private val createsApps: (CommandContext) -> Boolean = { it.model.role.createsApps }
    private val onServer: (CommandContext) -> Boolean = { !it.model.onDevice }

    /** The desktop's Model menu but a provider of one's own (/model-login, /model-logout, /model, /effort): only an administrator. */
    private val modelMenu = setOf("/prompt-select-system", "/model-tools", "/classification-login", "/classification-logout", "/prompt-test")

    /** The desktop's Tools menu and the debug log: an administrator and a power user (a user keeps /theme, /design-systems and /stats, which shows their own requests). */
    private val tools = setOf("/mode", "/soundfonts", "/speech", "/files", "/folders", "/connectors", "/privacy-log", "/synonyms",
        "/security", "/export-all", "/import-all", "/import-local-db", "/purge-deleted-apps", "/debug")

    /** All a guest may do: the gallery, their copies (run, rename, delete), and the app around them. */
    private val guest = setOf("/my-apps", "/discover", "/rename", "/app-delete", "/new", "/close", "/present", "/layout", "/close-window", "/cw",
        "/status", "/my-account", "/settings", "/allowed-domains", "/theme", "/tinker-login", "/signin", "/sign-in", "/tinker-logout", "/signout", "/sign-out",
        "/go-online", "/go-offline", "/help", "/welcome")

    /** Whether `role` may use the command `name` (registry.js `isAvailable`). */
    private fun allows(role: Role, name: String) = when {
        !role.usesModel -> name in guest
        !role.changesModel && name in modelMenu -> false
        else -> role.usesTools || name !in tools
    }

    private fun cmd(
        name: String, argument: String? = null, alias: Boolean = false,
        available: (CommandContext) -> Boolean = { true }, run: suspend (CommandContext, String) -> Unit,
    ) = SlashCommand(name, argument, alias, { allows(it.model.role, name) && available(it) }, run)

    private val setup = listOf(
        // A provider of one's own wins over the server's model login (the desktop's `login`).
        cmd("/model-login", available = usesModel) { ctx, _ ->
            if (ctx.config.serverLogin != null) ctx.config.useOwnProvider(true)
            ctx.workbench.openSettings()
        },
        // Not on the server's login, unless an administrator picks a model it leaves open.
        cmd("/model", "[id]", available = { ctx ->
            usesModel(ctx) && (ctx.config.activeServerLogin?.let { it.model.isEmpty() && ctx.model.role.changesModel } ?: true)
        }) { ctx, args ->
            if (args.isEmpty()) return@cmd ctx.workbench.openSettings()
            ctx.config.setModel(args, ctx.config.activeServerLogin?.provider ?: ctx.config.provider)
            ctx.config.save()
            ctx.say(tr("The model is %@ now.", args))
        },
        // The server's model login is not this device's to forget; a provider of one's own goes,
        // and the server's login is the one in use again.
        cmd("/model-logout", available = usesModel) { ctx, _ ->
            if (ctx.config.activeServerLogin != null) return@cmd ctx.say(tr("The model comes from the server; it ends when you sign out."))
            val p = ctx.config.provider
            ctx.config.setApiKey(null, p)
            ctx.config.useOwnProvider(false)
            ctx.say(tr("Removed the key for %@ from this device.", ctx.config.info(p)?.label ?: p))
        },
        cmd("/classification-login", available = admin) { ctx, _ -> ctx.workbench.openSettings(SettingsPage.Classification) },
        cmd("/classification-logout", available = admin) { ctx, _ ->
            val own = ctx.config.ownClarifierLogin ?: return@cmd ctx.say(tr("Not logged in."))
            ctx.model.setOwnClarifier(null, null)
            ctx.say(tr("Logged out of %@.", own.name))
        },
        cmd("/allowed-domains") { ctx, _ -> ctx.workbench.openSettings(SettingsPage.AllowedDomains) },
        cmd("/tinker-login") { ctx, _ ->
            if (ctx.model.onDevice) ctx.model.signOut() else ctx.say(tr("Signed in as %@.", ctx.model.user?.email ?: ""))
        },
        cmd("/signin", alias = true) { ctx, a -> find("/tinker-login")?.run?.invoke(ctx, a) },
        cmd("/sign-in", alias = true) { ctx, a -> find("/tinker-login")?.run?.invoke(ctx, a) },
        cmd("/tinker-logout", available = onServer) { ctx, _ -> ctx.model.signOut() },
        cmd("/signout", alias = true, available = onServer) { ctx, _ -> ctx.model.signOut() },
        cmd("/sign-out", alias = true, available = onServer) { ctx, _ -> ctx.model.signOut() },
        cmd("/theme", "[name]") { ctx, args ->
            if (args.isEmpty()) return@cmd ctx.workbench.openSettings(SettingsPage.Theme)
            val themes = ctx.model.themes.themes
            val t = themes.firstOrNull { plain(it.name) == plain(args) } ?: themes.firstOrNull { plain(it.name).startsWith(plain(args)) }
                ?: return@cmd ctx.say(tr("There is no theme called %@.", args))
            ctx.model.themes.select(t.id)
            ctx.say(tr("The theme is %@ now.", t.name))
        },
        cmd("/art") { ctx, _ -> ctx.workbench.openSettings(SettingsPage.Theme) },
        cmd("/status") { ctx, _ -> ctx.workbench.commandSheet = CommandSheet.Status },
        cmd("/my-account") { ctx, _ -> ctx.workbench.commandSheet = CommandSheet.MyAccount },
        cmd("/connectors") { ctx, _ -> ctx.workbench.commandSheet = CommandSheet.Connectors },
        cmd("/security") { ctx, _ -> ctx.workbench.commandSheet = CommandSheet.Security },
        cmd("/privacy-log") { ctx, _ -> ctx.workbench.commandSheet = CommandSheet.PrivacyLog },
        cmd("/settings") { ctx, _ -> ctx.workbench.openSettings() },
        cmd("/folders") { ctx, _ -> ctx.workbench.openSettings(SettingsPage.Folders) },
        cmd("/soundfonts") { ctx, _ -> ctx.workbench.openSettings(SettingsPage.SoundFonts) },
        cmd("/speech") { ctx, _ -> ctx.workbench.openSettings(SettingsPage.Speech) },
        cmd("/go-offline", available = onServer) { ctx, _ -> ctx.model.useOnDevice() },
        cmd("/go-online", available = { it.model.onDevice }) { ctx, _ -> ctx.model.signOut() },
    )

    private val working = listOf(
        cmd("/new") { ctx, _ -> ctx.workbench.newApp() },
        cmd("/close") { ctx, _ ->
            ctx.session.stop()
            ctx.workbench.closeFront()
        },
        cmd("/clear") { ctx, _ -> ctx.session.clear() },
        cmd("/clear-all") { ctx, _ -> ctx.workbench.closeAll() },
        cmd("/present") { ctx, _ ->
            if (ctx.session.shown == null) return@cmd ctx.say(tr("There is no app on screen."))
            ctx.workbench.fullScreen = true
        },
        cmd("/rebuild", available = usesModel) { ctx, _ -> rebuild(ctx) },
        cmd("/r", available = usesModel) { ctx, _ -> rebuild(ctx) },
        cmd("/w", available = usesModel) { ctx, _ -> hint(ctx, "/w") },
        cmd("/ws", available = usesModel) { ctx, _ -> hint(ctx, "/ws") },
        cmd("/scholar", available = usesModel) { ctx, _ -> hint(ctx, "/scholar") },
        cmd("/open-ui", available = usesModel) { ctx, _ -> hint(ctx, "/open-ui") },
        cmd("/like-app", "[name]", available = { createsApps(it) && usesModel(it) }) { ctx, _ -> hint(ctx, "/like-app") },
        cmd("/close-window", "[n]") { ctx, args -> closeWindow(ctx, args) },
        cmd("/cw", "[n]") { ctx, args -> closeWindow(ctx, args) },
        cmd("/layout", "[save name]") { ctx, args ->
            val words = args.split(" ", limit = 2).filter { it.isNotEmpty() }
            if (words.firstOrNull()?.let(::plain).let { it != "save" && it != plain(tr("save")) }) return@cmd run { ctx.workbench.showLayouts = true }
            if (ctx.session.shown == null) return@cmd ctx.say(tr("There is nothing on screen to save."))
            if (words.size < 2) return@cmd run { ctx.workbench.savingLayout = ctx.session }
            try {
                val saved = ctx.session.saveLayout(words[1], replace = false)
                ctx.say(saved?.let { tr("Saved the layout “%@”.", it) } ?: tr("A layout called “%@” exists. Choose another name.", words[1]))
            } catch (e: uniffi.tinker_ffi.CoreException) {
                ctx.say(e.describe())
            }
        },
        cmd("/prompts-show") { ctx, _ -> ctx.workbench.commandSheet = CommandSheet.Prompts },
        cmd("/ask-question", available = usesModel) { ctx, _ -> ctx.workbench.commandSheet = CommandSheet.Chat },
    )

    private val library = listOf(
        cmd("/my-apps") { ctx, _ ->
            if (ctx.wide) ctx.workbench.overlay = Workbench.Overlay.Apps
            else { ctx.workbench.phoneApp = null; ctx.workbench.phoneTab = Workbench.PhoneTab.Library }
        },
        cmd("/discover", available = onServer) { ctx, _ ->
            if (ctx.wide) ctx.workbench.overlay = Workbench.Overlay.Gallery
            else { ctx.workbench.phoneApp = null; ctx.workbench.phoneTab = Workbench.PhoneTab.Discover }
        },
        cmd("/app-make-public", available = { createsApps(it) && onServer(it) }) { ctx, _ ->
            val app = publishable(ctx) ?: return@cmd
            if (app.isPublic) return@cmd ctx.say(tr("It is public already."))
            ctx.workbench.sharing = SharingSheet.MakePublic(app)
        },
        cmd("/app-publish-to-web", available = onServer) { ctx, _ ->
            val app = publishable(ctx) ?: return@cmd
            ctx.workbench.sharing = SharingSheet.Publish(app)
        },
        cmd("/app-unpublish", available = onServer) { ctx, _ ->
            val app = publishable(ctx) ?: return@cmd
            // The page named after the app opens with Unpublish; any other, from the list of pages.
            val page = ctx.model.pageOf(app.id)
            ctx.workbench.sharing = if (page != null && page.equals(uniffi.tinker_ffi.publishSlug(app.title), ignoreCase = true)) {
                SharingSheet.Publish(app)
            } else SharingSheet.Published
        },
        cmd("/design-systems") { ctx, _ -> ctx.workbench.commandSheet = CommandSheet.DesignSystems },
        cmd("/published", available = onServer) { ctx, _ -> ctx.workbench.sharing = SharingSheet.Published },
        cmd("/send-app", available = { createsApps(it) && onServer(it) }) { ctx, _ ->
            ctx.savedApp?.let { ctx.workbench.sharing = SharingSheet.Send(it) } ?: ctx.say(tr("There is no saved app on screen."))
        },
        cmd("/app-people", available = { createsApps(it) && onServer(it) }) { ctx, _ ->
            ctx.savedApp?.let { ctx.workbench.sharing = SharingSheet.People(it) } ?: ctx.say(tr("There is no saved app on screen."))
        },
        cmd("/send-email") { ctx, _ ->
            ctx.savedApp?.let { ctx.workbench.sharing = SharingSheet.Email(it) } ?: ctx.say(tr("There is no saved app on screen."))
        },
        cmd("/inbox", available = { createsApps(it) && onServer(it) }) { ctx, _ -> ctx.workbench.sharing = SharingSheet.Inbox },
        cmd("/groups", available = { createsApps(it) && onServer(it) }) { ctx, _ -> ctx.workbench.showGroups(ctx.wide) },
        cmd("/new-group", available = { createsApps(it) && onServer(it) }) { ctx, _ -> ctx.workbench.groupSheet = GroupSheet.New },
        cmd("/join-group", available = { createsApps(it) && onServer(it) }) { ctx, _ -> ctx.workbench.groupSheet = GroupSheet.Join },
        cmd("/share-to-group", available = { createsApps(it) && onServer(it) }) { ctx, _ ->
            ctx.savedApp?.let { ctx.workbench.groupSheet = GroupSheet.ShareApp(it) } ?: ctx.say(tr("There is no saved app on screen."))
        },
        cmd("/group-invitations", available = { createsApps(it) && onServer(it) }) { ctx, _ -> ctx.workbench.groupSheet = GroupSheet.Invitations },
        cmd("/blocked", available = { createsApps(it) && onServer(it) }) { ctx, _ -> ctx.workbench.groupSheet = GroupSheet.Blocked },
        cmd("/app-save", available = createsApps) { ctx, _ ->
            when {
                ctx.session.shown == null -> ctx.say(tr("There is nothing on screen to save."))
                ctx.savedApp != null -> ctx.say(tr("It is in your library already."))
                else -> ctx.session.saveShown()
            }
        },
        cmd("/app-versions") { ctx, _ ->
            ctx.savedApp?.let { ctx.workbench.versionsOf = it } ?: ctx.say(tr("There is no saved app on screen."))
        },
        cmd("/rename", "[name]", available = createsApps) { ctx, args ->
            val app = ctx.savedApp ?: return@cmd ctx.say(tr("There is no saved app on screen."))
            if (args.isNotEmpty()) return@cmd ctx.model.rename(app, args)
            // With no name, the model suggests one for the dialog.
            ctx.workbench.renameHint = if (ctx.model.role.usesModel) ctx.model.suggestName(app) else null
            ctx.workbench.renaming = app
        },
        cmd("/app-duplicate", "[new name]", available = createsApps) { ctx, args ->
            val app = ctx.savedApp ?: return@cmd ctx.say(tr("There is no saved app on screen."))
            when {
                args.isEmpty() -> ctx.workbench.duplicating = app
                sameName(args, app.title) -> ctx.say(tr("Give the copy a different name."))
                else -> ctx.model.duplicate(app, args)
            }
        },
        cmd("/app-undo", available = createsApps) { ctx, _ -> stepVersion(ctx, -1) },
        cmd("/app-redo", available = createsApps) { ctx, _ -> stepVersion(ctx, 1) },
        cmd("/app-delete") { ctx, _ ->
            ctx.savedApp?.let { ctx.model.delete(it) } ?: ctx.say(tr("There is no saved app on screen."))
        },
        cmd("/purge-deleted-apps") { ctx, _ ->
            ctx.workbench.showDeleted = true
            if (ctx.wide) ctx.workbench.overlay = Workbench.Overlay.Apps
            else { ctx.workbench.phoneApp = null; ctx.workbench.phoneTab = Workbench.PhoneTab.Library }
        },
        cmd("/citations") { ctx, _ ->
            ctx.savedApp?.let { ctx.workbench.commandSheet = CommandSheet.Citations(it) } ?: ctx.say(tr("There is no saved app on screen."))
        },
    )

    private val files = listOf(
        cmd("/files") { ctx, _ -> ctx.workbench.showFiles = true },
        cmd("/databases") { ctx, _ -> ctx.workbench.commandSheet = CommandSheet.Databases },
        cmd("/save-app") { ctx, _ ->
            // On a web page: the page as an app in the library, as the desktop's browser view does.
            ctx.session.browser?.let { ctx.model.saveWebPage(it.url) } ?: shareApp(ctx)
        },
        cmd("/app-export-to-html") { ctx, _ -> shareApp(ctx) },
        cmd("/export-app", alias = true) { ctx, _ -> shareApp(ctx) },
        cmd("/open-app", available = createsApps) { ctx, _ -> ctx.workbench.importing = true },
        cmd("/import-app", available = createsApps) { ctx, _ -> ctx.workbench.importing = true },
        cmd("/export-answer") { ctx, _ -> ctx.session.exportAnswer() },
        cmd("/export-to-powerpoint", available = usesModel) { ctx, _ -> ctx.session.exportToPowerPoint() },
        cmd("/export-to-pdf") { ctx, _ -> ctx.session.exportPdf() },
        cmd("/export-all") { ctx, _ -> ctx.model.exportLibrary() },
        cmd("/import-all", available = { createsApps(it) && it.model.onDevice }) { ctx, _ -> ctx.workbench.confirmingReplace = true },
        cmd("/import-local-db", available = createsApps) { ctx, _ -> ctx.workbench.importingLibrary = true },
    )

    private val diagnostics = listOf(
        cmd("/debug") { ctx, _ -> ctx.workbench.openSettings(SettingsPage.Debug) },
    )

    private val general = listOf(
        cmd("/help") { ctx, _ -> ctx.workbench.commandSheet = CommandSheet.Help },
        cmd("/model-tools") { ctx, _ -> ctx.workbench.commandSheet = CommandSheet.ModelTools },
        cmd("/synonyms") { ctx, _ -> ctx.workbench.commandSheet = CommandSheet.Synonyms },
        cmd("/welcome") { ctx, _ ->
            ctx.model.welcome(done = false)
            Onboarding.intro = true
            ctx.workbench.newApp()
        },
        cmd("/stats", available = { it.model.role.createsApps && it.model.role.usesModel }) { ctx, _ ->
            ctx.workbench.newApp()
            ctx.model.session(ctx.workbench.newDestination).showStats()
        },
        cmd("/effort", "[level]", available = { usesModel(it) && it.config.picksEffort }) { ctx, args ->
            val all = ctx.config.efforts.joinToString(", ")
            if (args.isEmpty()) return@cmd ctx.say(tr("Effort is %@. Choose one of: %@.", ctx.config.effort, all))
            val level = ctx.config.efforts.firstOrNull { plain(it) == plain(args) } ?: return@cmd ctx.say(tr("Choose one of: %@.", all))
            ctx.config.effort = level
            ctx.config.save()
            ctx.say(tr("Effort is %@ now.", level))
        },
        cmd("/auto-fix", "[on|off]", available = usesModel) { ctx, args ->
            val on = onOff(args, ctx.config.autoFix) ?: return@cmd ctx.say(tr("Type on or off."))
            ctx.config.autoFix = on
            ctx.config.save()
            ctx.say(if (on) tr("Errors in apps are fixed automatically.") else tr("Errors in apps go with your next message."))
        },
        cmd("/coach", "[on|off]", available = usesModel) { ctx, args ->
            val on = onOff(args, ctx.config.coach) ?: return@cmd ctx.say(tr("Use /coach on or /coach off."))
            ctx.config.coach = on
            ctx.say(if (on) tr("Coach on: a short first request gets “Make this request better…” in the suggestions.")
                    else tr("Coach off: no questions for short requests."))
        },
        cmd("/prompt-test", available = { admin(it) && createsApps(it) }) { ctx, _ -> ctx.workbench.commandSheet = CommandSheet.PromptTest },
        cmd("/prompt-select-system", available = usesModel) { ctx, _ -> ctx.workbench.openSettings(SettingsPage.Prompts) },
        cmd("/mode", "[on|off]", available = { it.wide }) { ctx, args ->
            val on = onOff(args, ctx.model.rail) ?: return@cmd ctx.say(tr("Type on or off."))
            ctx.model.showRail(on)
            ctx.say(if (on) tr("Other open apps show beside the stage.") else tr("Only the app in front shows."))
        },
    )

    /** Every command, in the desktop's registry order (registry.js `COMMANDS`), which the typed list follows. */
    val all: List<SlashCommand> = (setup + working + library + files + diagnostics + general)
        .sortedBy { order.indexOf(it.name).let { i -> if (i < 0) order.size else i } }

    // MARK: helpers

    private fun rebuild(ctx: CommandContext) {
        if (!ctx.session.canRebuild) return ctx.say(tr("There is nothing to rebuild yet."))
        ctx.session.rebuild()
    }

    /** `/w`, `/ws`, `/scholar`, `/open-ui` on their own: say how they are used. */
    private fun hint(ctx: CommandContext, name: String) {
        find(name)?.let { ctx.say(about(it)) }
    }

    private fun closeWindow(ctx: CommandContext, args: String) {
        val count = ctx.session.panes.size
        if (count == 0) return ctx.say(tr("There is no window beside the app."))
        val n = if (args.isEmpty()) count else args.toIntOrNull() ?: -1
        if (n !in 1..count) return ctx.say(tr("Windows are numbered 1 to %lld; 0 is the app.", count))
        ctx.session.closeWindow(n)
    }

    private suspend fun stepVersion(ctx: CommandContext, delta: Int) {
        val app = ctx.savedApp ?: return ctx.say(tr("There is no saved app on screen."))
        if (ctx.session.busy) return ctx.say(tr("Still working on the last request."))
        ctx.model.step(app, delta)
    }

    /** The saved app on screen, when it can be shared (the desktop's `cantPublish`). */
    private fun publishable(ctx: CommandContext): AppSummary? {
        val app = ctx.savedApp ?: return null.also { ctx.say(tr("There is no saved app on screen.")) }
        if (ctx.session.busy) return null.also { ctx.say(tr("Still working on the last request.")) }
        return app
    }

    private fun shareApp(ctx: CommandContext) {
        val app = ctx.savedApp
        if (app != null) share(ctx.model.getApplication(), ctx.model, app) else ctx.session.exportAnswer()
    }
}
