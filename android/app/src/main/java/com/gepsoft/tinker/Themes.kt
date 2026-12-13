package com.gepsoft.tinker

import android.content.Context
import androidx.compose.material3.ColorScheme
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.graphics.Color
import org.json.JSONArray
import org.json.JSONObject
import uniffi.tinker_ffi.customThemeTokens

/**
 * One of the desktop's themes (ui/themes, exported to themes.json by
 * scripts/export-themes.py; Themes.swift): the `--tk-*` tokens running apps get,
 * in light and in dark, as the desktop's theme-sync.js sends them.
 */
data class Theme(
    val id: String,
    val name: String,
    val about: String,
    val light: Map<String, String>,
    val dark: Map<String, String>,
    /** The theme's picture for the corner of the stage (`data:` URI), and how strong (CornerArt.kt). */
    val logo: String? = null,
    val logoOpacity: Double? = null,
    /** A built-in theme's own scaling of its picture (the Tinker orb is small and tucked into the corner). */
    val logoScale: Double? = null,
    /** A custom theme of yours that other people on the server can use (`set_custom_theme_public`). */
    val isPublic: Boolean = false,
    /** Made by someone else and shared (`GET /v1/public/themes`): their name. */
    val owner: String? = null,
    /** The two colours of the fire shown while work goes on (Fire.kt), light and dark; a built-in theme's. */
    val fire: Map<String, List<String>>? = null,
) {
    /** Designed by the model (`create_theme`); kept with the account and can be deleted. */
    val custom get() = id.startsWith("custom-")
    /** Another person's public theme. */
    val shared get() = owner != null

    fun tokens(dark: Boolean) = if (dark) this.dark else light

    fun color(token: String, dark: Boolean): Color? = tokens(dark)[token]?.let(::cssColor)

    /** The fire's two colours in this theme, when it has them. */
    fun fireColors(dark: Boolean): FireColors? {
        val pair = fire?.get(if (dark) "dark" else "light")?.mapNotNull(::cssColor) ?: return null
        return if (pair.size == 2) FireColors(pair[0], pair[1]) else null
    }
}

/** `#rgb`, `#rrggbb` or `#rrggbbaa`; null for anything else (`color-mix(…)`, names). */
fun cssColor(css: String): Color? {
    var hex = css.trim()
    if (!hex.startsWith("#")) return null
    hex = hex.drop(1)
    if (hex.length == 3) hex = hex.map { "$it$it" }.joinToString("")
    if (hex.length != 6 && hex.length != 8) return null
    val n = hex.toLongOrNull(16) ?: return null
    val alpha = if (hex.length == 8) (n and 0xff) / 255f else 1f
    val rgb = if (hex.length == 8) n shr 8 else n
    return Color(((rgb shr 16) and 0xff).toInt(), ((rgb shr 8) and 0xff).toInt(), (rgb and 0xff).toInt(), (alpha * 255).toInt())
}

/** The desktop's themes and the ones the model designed; the chosen one is kept on this device. */
class ThemeStore(context: Context) {
    private val prefs = context.getSharedPreferences("tinker", Context.MODE_PRIVATE)
    private val builtIn: List<Theme>
    private val defaultId: String
    /** Each custom theme's spec as `check_theme` returned it. */
    private var specs: Map<String, String> = load()

    /** Themes the model designed, by id. */
    var customs by mutableStateOf<List<Theme>>(emptyList()); private set
    var selectedId by mutableStateOf(""); private set
    /** Themes other people on the server made public, as the server last sent them (kept on
     *  this device, so one in use still works offline). */
    var sharedThemes by mutableStateOf<List<Theme>>(emptyList()); private set
    /** The last list of public themes could not be fetched. */
    var sharedFailed by mutableStateOf(false); private set
    /** The list of public themes has been asked for. */
    var sharedLoaded by mutableStateOf(false); private set
    private val logosOnTheWay = mutableSetOf<String>()

    /** The built-in themes, your own, then the ones other people made public. */
    val themes get() = builtIn + customs + sharedThemes
    val current get() = themes.firstOrNull { it.id == selectedId } ?: themes.firstOrNull { it.id == defaultId }

    init {
        val file = runCatching {
            JSONObject(context.assets.open("runtime/themes.json").bufferedReader().use { it.readText() })
        }.getOrNull()
        defaultId = file?.optString("default")?.ifEmpty { null } ?: "minimal"
        builtIn = file?.optJSONArray("themes")?.objects()?.map {
            Theme(
                it.getString("id"), it.getString("name"), it.optString("about"), it.getJSONObject("light").strings(), it.getJSONObject("dark").strings(),
                it.optStringOrNull("logo")?.ifEmpty { null }, (it.opt("logoOpacity") as? Number)?.toDouble(), (it.opt("logoScale") as? Number)?.toDouble(),
                fire = it.optJSONObject("fire")?.let { f ->
                    f.keys().asSequence().associateWith { mode -> f.optJSONArray(mode)?.let { a -> List(a.length()) { i -> a.optString(i) } }.orEmpty() }
                },
            )
        } ?: emptyList()
        selectedId = prefs.getString("theme", null) ?: defaultId
        rebuild()
        sharedThemes = keptPublic().mapNotNull(::sharedTheme)
    }

    fun select(id: String) {
        selectedId = id
        prefs.edit().putString("theme", id).apply()
    }

    // MARK: custom themes, kept with the account

    /** Keep a theme the model designed and switch to it. Returns its id. */
    suspend fun addCustom(spec: String, client: ApiClient?): String? {
        val name = runCatching { JSONObject(spec).getString("name") }.getOrNull() ?: return null
        // ASCII only, as the desktop makes ids (`theme_id`), so both name a theme alike.
        val slug = name.lowercase().map { if (it in 'a'..'z' || it in '0'..'9') it else '-' }.joinToString("")
            .split('-').filter { it.isNotEmpty() }.joinToString("-")
        val id = "custom-" + slug.ifEmpty { "theme" }
        // A public theme made again stays public.
        val wasPublic = specs[id]?.let { runCatching { JSONObject(it).optBoolean("public") }.getOrNull() } == true
        val kept = if (wasPublic) entry(id, spec).put("public", true).toString() else spec
        specs = specs + (id to kept)
        keep()
        select(id)
        editAccount(client) { list -> list.filter { it.optString("id") != id } + entry(id, kept) }
        return id
    }

    /** Make one of your themes public, or private again (a server only). Answers whether it worked. */
    suspend fun setPublic(id: String, isPublic: Boolean, client: ApiClient?): Boolean {
        val spec = specs[id]
        if (client == null || client.isOnDevice || spec == null) return false
        specs = specs + (id to entry(id, spec).apply { if (isPublic) put("public", true) else remove("public") }.toString())
        keep()
        editAccount(client) { list ->
            list.map { o -> if (o.optString("id") == id) o.apply { if (isPublic) put("public", true) else remove("public") } else o }
        }
        return true
    }

    /** Fetch the themes other people made public. One in use that is gone, or made private, gives way to the default. */
    suspend fun loadPublic(client: ApiClient?) {
        if (client == null || client.isOnDevice) return
        try {
            // Without their logos, which are large: see `fetchLogoInUse`. One already here stays until the theme's own changes.
            val list = JSONArray(client.request("v1/public/themes?brief=true", auth = true)).objects()
            val old = keptPublic().associateBy { it.optString("id") }
            for (o in list) {
                val was = old[o.optString("id")] ?: continue
                val rev = o.optStringOrNull("logo_rev")
                if (o.optStringOrNull("logo") == null && rev != null && rev == was.optStringOrNull("logo_rev")) {
                    was.optStringOrNull("logo")?.let { o.put("logo", it) }
                }
            }
            keepPublic(list)
            sharedFailed = false
            if (selectedId.startsWith("public-") && sharedThemes.none { it.id == selectedId }) select(defaultId)
            fetchLogoInUse(client)
        } catch (e: Exception) {
            sharedFailed = true
        }
        sharedLoaded = true
    }

    /** The public theme in use, when it has a logo that is not here yet: only that one is fetched, and kept
     *  with the list. Offline, the theme shows without it until the next time. */
    suspend fun fetchLogoInUse(client: ApiClient?) {
        if (client == null || client.isOnDevice) return
        val id = selectedId.takeIf { it.startsWith("public-") } ?: return
        val entry = keptPublic().firstOrNull { it.optString("id") == id } ?: return
        if (entry.optStringOrNull("logo_rev") == null || entry.optStringOrNull("logo") != null) return
        if (!logosOnTheWay.add(id)) return
        try {
            val (text, status) = client.response("v1/public/themes/$id", auth = true, allowMissing = true)
            if (status == 404) return
            val full = JSONObject(text)
            val logo = full.optStringOrNull("logo")?.ifEmpty { null } ?: return
            val list = keptPublic()
            val kept = list.firstOrNull { it.optString("id") == id } ?: return
            kept.put("logo", logo)
            full.optStringOrNull("logo_rev")?.let { kept.put("logo_rev", it) }
            keepPublic(list)
        } catch (e: Exception) {
            // Tried again the next time the list comes, or the stage shows this theme.
        } finally {
            logosOnTheWay.remove(id)
        }
    }

    private fun keptPublic(): List<JSONObject> = parse(prefs.getString(PUBLIC_KEY, null) ?: "[]")

    private fun keepPublic(list: List<JSONObject>) {
        prefs.edit().putString(PUBLIC_KEY, JSONArray().apply { list.forEach { put(it) } }.toString()).apply()
        sharedThemes = list.mapNotNull(::sharedTheme)
    }

    /** Another person's theme as the server sends it: the spec with its `id` and `owner_name`. */
    private fun sharedTheme(o: JSONObject): Theme? {
        val id = o.optString("id").takeIf { it.startsWith("public-") } ?: return null
        return theme(id, o.toString())?.copy(owner = o.optString("owner_name"))
    }

    /** Delete a custom theme; the default comes back if it was in use. */
    suspend fun removeCustom(id: String, client: ApiClient?) {
        specs = specs - id
        keep()
        editAccount(client) { list -> list.filter { it.optString("id") != id } }
    }

    /** Take the account's themes in place of this device's copy. The first time,
     *  when the account has none yet, the ones on this device are saved there. */
    suspend fun sync(client: ApiClient) {
        syncCustoms(client)
        // A public theme in use: it may be gone, or its logo may have changed, since last time.
        if (selectedId.startsWith("public-")) loadPublic(client)
    }

    private suspend fun syncCustoms(client: ApiClient) {
        // null is "never saved"; a failure (offline) keeps this device's copy.
        val raw = try { client.metaGet(ACCOUNT_KEY) } catch (e: ApiError) { return }
        if (raw == null) {
            if (specs.isNotEmpty()) runCatching { store(client, specs.keys.sorted().map { entry(it, specs.getValue(it)) }) }
            return
        }
        specs = parse(raw).mapNotNull { o -> o.optString("id").takeIf { it.startsWith("custom-") }?.let { it to o.toString() } }.toMap()
        keep()
    }

    /** Change the account's list (read just before, so other devices' changes stay). */
    private suspend fun editAccount(client: ApiClient?, change: (List<JSONObject>) -> List<JSONObject>) {
        client ?: return
        val raw = try { client.metaGet(ACCOUNT_KEY) } catch (e: ApiError) { return }
        runCatching { store(client, change(raw?.let(::parse) ?: emptyList())) }
    }

    private suspend fun store(client: ApiClient, list: List<JSONObject>) =
        client.metaSet(ACCOUNT_KEY, JSONArray().apply { list.forEach { put(it) } }.toString())

    private fun parse(raw: String): List<JSONObject> = runCatching { JSONArray(raw).objects() }.getOrDefault(emptyList())

    private fun entry(id: String, spec: String) = (runCatching { JSONObject(spec) }.getOrNull() ?: JSONObject()).put("id", id)

    private fun load(): Map<String, String> = runCatching {
        val o = JSONObject(prefs.getString("customThemes", null) ?: return emptyMap())
        o.keys().asSequence().associateWith { o.getString(it) }
    }.getOrDefault(emptyMap())

    /** Save the specs on this device and rebuild the list; the default comes back if the chosen theme is gone. */
    private fun keep() {
        prefs.edit().putString("customThemes", JSONObject(specs).toString()).apply()
        rebuild()
        if (selectedId.startsWith("custom-") && selectedId !in specs) select(defaultId)
    }

    private fun rebuild() {
        customs = specs.keys.sorted().mapNotNull { id -> theme(id, specs.getValue(id)) }
    }

    private fun theme(id: String, spec: String): Theme? {
        val o = runCatching { JSONObject(spec) }.getOrNull() ?: return null
        return Theme(
            id, o.optString("name"), o.optString("about"), customThemeTokens(spec, false), customThemeTokens(spec, true),
            (o.opt("logo") as? String)?.ifEmpty { null }, (o.opt("logo_opacity") as? Number)?.toDouble(),
            isPublic = o.optBoolean("public"),
        )
    }

    private companion object {
        /** The meta entry the account keeps custom themes in, shared with the desktop
         *  (src-tauri/src/commands/themes.rs): a JSON array of specs, each with its `id`. */
        const val ACCOUNT_KEY = "custom_themes"
        /** Where the last list of other people's public themes is kept on this device. */
        const val PUBLIC_KEY = "publicThemes"
    }
}

private fun JSONObject.strings(): Map<String, String> = keys().asSequence().associateWith { getString(it) }

/** Tinker's own screens in the theme's colours (Themes.swift's `Palette`): the
 *  background, cards and bars, text, borders and the accent. Null when the theme
 *  has no plain colours to take (the system's colours then). */
fun Theme.colorScheme(dark: Boolean): ColorScheme? {
    val c = { token: String -> color(token, dark) }
    val bg = c("--tk-bg") ?: return null
    val surface = c("--tk-surface") ?: return null
    val fg = c("--tk-fg") ?: return null
    val surface2 = c("--tk-surface-2") ?: surface
    val muted = c("--tk-muted") ?: fg.copy(alpha = 0.7f)
    val border = c("--tk-border") ?: muted
    val accent = c("--tk-accent") ?: return null
    val accentFg = c("--tk-accent-fg") ?: Color.White
    val danger = c("--tk-danger") ?: Color(0xFFB3261E)
    val base = if (dark) darkColorScheme() else lightColorScheme()
    return base.copy(
        primary = accent, onPrimary = accentFg, primaryContainer = accent.copy(alpha = 0.18f).compositeOver(surface),
        onPrimaryContainer = fg, secondary = accent, onSecondary = accentFg,
        secondaryContainer = accent.copy(alpha = 0.14f).compositeOver(surface), onSecondaryContainer = fg,
        tertiary = accent, onTertiary = accentFg,
        background = bg, onBackground = fg, surface = bg, onSurface = fg, surfaceVariant = surface2, onSurfaceVariant = muted,
        surfaceContainerLowest = surface, surfaceContainerLow = surface, surfaceContainer = surface2,
        surfaceContainerHigh = surface, surfaceContainerHighest = surface2, surfaceBright = surface, surfaceDim = surface2,
        inverseSurface = fg, inverseOnSurface = bg, inversePrimary = accent,
        outline = border, outlineVariant = border, error = danger, onError = Color.White,
    )
}

private fun Color.compositeOver(background: Color): Color {
    val a = alpha
    return Color(red * a + background.red * (1 - a), green * a + background.green * (1 - a), blue * a + background.blue * (1 - a))
}
