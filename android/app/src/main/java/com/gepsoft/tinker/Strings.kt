package com.gepsoft.tinker

import android.content.Context
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.core.os.LocaleListCompat
import org.json.JSONObject

/**
 * The interface in the person's language, as on iOS (`String(localized:)`): the English
 * text is the key, looked up in the translations of `ios/Tinker/Localizable.xcstrings`
 * and `android/strings-android.json` (what only Android says), which the Gradle task
 * `copyStrings` turns into `assets/strings/<language>.json` on every build. Keys keep
 * iOS's placeholders (`%@`, `%lld`, `%1$@`), so a string iOS has is translated once.
 *
 * The language is Android's choice for Tinker (Settings → Apps → Tinker → Language on
 * Android 13 and later, else the device's), one of those iOS is translated into.
 */
object Strings {
    /** The languages there are translations for, besides English (the catalog's). */
    val languages = listOf("de", "es", "fr", "fr-CA", "nl", "pt-BR", "pt-PT")

    private lateinit var context: Context
    private var loaded: Pair<String, Map<String, String>>? = null

    fun init(context: Context) {
        this.context = context.applicationContext
        Tone.load(context.applicationContext)
    }

    /** The first of the person's languages Tinker is in: `en`, or one of `languages`. */
    val language: String
        get() {
            val locales = LocaleListCompat.getAdjustedDefault()
            for (i in 0 until locales.size()) {
                val l = locales[i] ?: continue
                if (l.language == "en") return "en"
                val tag = "${l.language}-${l.country}"
                languages.firstOrNull { it.equals(tag, ignoreCase = true) }?.let { return it }
                when (l.language) {
                    "pt" -> return "pt-PT"
                    "fr" -> return "fr"
                    else -> languages.firstOrNull { it == l.language }?.let { return it }
                }
            }
            return "en"
        }

    /** This language's translations (none for English). Read again when the language changes. */
    private fun table(): Map<String, String> {
        val lang = language
        loaded?.let { if (it.first == lang) return it.second }
        val table = if (lang == "en" || !::context.isInitialized) emptyMap() else runCatching {
            val o = JSONObject(context.assets.open("strings/$lang.json").use { it.readBytes().decodeToString() })
            o.keys().asSequence().associateWith { o.getString(it) }
        }.getOrDefault(emptyMap())
        loaded = lang to table
        return table
    }

    fun lookup(key: String): String = Tone.wording(key) ?: table()[key] ?: key

    private val specifier = Regex("""%(?:(\d+)\$)?(@|lld|llu|ld|lu|d|u|f|lf)|%%""")

    /** `text` with its placeholders filled in order (or by position, `%2$@`). */
    fun format(text: String, args: Array<out Any?>): String {
        if (args.isEmpty()) return text
        var next = 0
        return specifier.replace(text) { m ->
            if (m.value == "%%") return@replace "%"
            val i = m.groupValues[1].toIntOrNull()?.minus(1) ?: next++
            args.getOrNull(i)?.toString() ?: ""
        }
    }
}

/**
 * Formal or informal address (Tone.swift; the desktop's "Deutsch (Sie)" / "Deutsch (du)", "Español (usted)" / "(tú)",
 * "Nederlands (u)" / "(je)", "Português (tu)" / "(você)"). Android picks the language itself, so as on iOS the tone is a
 * second, in-app choice on top of it: `ios/Tinker/Tone.json` (made by scripts/ios-tone.mjs, copied by `copyRuntime`)
 * holds, per language and tone, the wording of the strings that differ, and `Strings.lookup` asks here first. The model
 * is told the tone too (`StageSession.language`).
 */
object Tone {
    /** The languages with both tones, the tone the desktop's plain code has, and the code of the other one. */
    private val variants = mapOf(
        "de" to ("informal" to "de-formal"),
        "nl" to ("informal" to "nl-formal"),
        "es" to ("informal" to "es-formal"),
        "pt" to ("formal" to "pt-informal"),
    )

    private var appContext: Context? = null
    private var chosen by mutableStateOf<String?>(null)

    fun load(context: Context) {
        appContext = context
        chosen = prefs(context).getString("tone", null)?.takeIf { it == "informal" || it == "formal" }
    }

    /** The interface language's base code (`pt` for pt-PT, but not for pt-BR, which has one tone), else null. */
    private val base: String?
        get() = when (val l = Strings.language) {
            "pt-PT" -> "pt"
            else -> l.takeIf { it in variants }
        }

    /** Does the interface language offer the choice? */
    val available: Boolean get() = base != null

    /** The person's choice, else the language's own default (as on the desktop). */
    val current: String
        get() = chosen ?: base?.let { variants[it]?.first } ?: "informal"

    fun set(value: String) {
        chosen = value
        appContext?.let { prefs(it).edit().putString("tone", value).apply() }
    }

    /** The desktop's language code for the model (`de-formal`), or `code` when the tone is its plain one. */
    fun modelCode(code: String): String {
        val (plain, other) = variants[code] ?: return code
        return if (current == plain) code else other
    }

    /** language → tone → English text → wording, from iOS's (shared with Android) and from what only Android says
     *  (`android/strings-android.json`'s de-formal, …, which `copyStrings` puts in strings/tone.json). */
    private val table by lazy { read("runtime/Tone.json") }
    private val androidTable by lazy { read("strings/tone.json") }

    private fun read(asset: String): Map<String, Map<String, Map<String, String>>> = runCatching {
        val all = JSONObject(appContext!!.assets.open(asset).use { it.readBytes().decodeToString() })
        all.keys().asSequence().associateWith { lang ->
            val tones = all.getJSONObject(lang)
            tones.keys().asSequence().associateWith { tone ->
                val texts = tones.getJSONObject(tone)
                texts.keys().asSequence().associateWith { texts.getString(it) }
            }
        }
    }.getOrDefault(emptyMap())

    fun wording(key: String): String? {
        if (appContext == null) return null
        val base = base ?: return null
        return table[base]?.get(current)?.get(key) ?: androidTable[base]?.get(current)?.get(key)
    }

    private fun prefs(context: Context) = context.getSharedPreferences("tinker", Context.MODE_PRIVATE)
}

/** `key` (English, with iOS's placeholders) in the person's language, with `args` filled in. */
fun tr(key: String, vararg args: Any?): String = Strings.format(Strings.lookup(key), args)
