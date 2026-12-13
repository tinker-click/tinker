package com.gepsoft.tinker

import android.content.Context
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import org.json.JSONObject
import uniffi.tinker_ffi.ModelSettings
import uniffi.tinker_ffi.PromptLibrary
import uniffi.tinker_ffi.ProviderInfo
import uniffi.tinker_ffi.efforts
import uniffi.tinker_ffi.providers
import uniffi.tinker_ffi.webImageKbDefault
import java.io.File

/** The model the server gives the person who signed in (`GET /v1/model-login`).
 *  Kept in memory only: it carries an API key. */
data class ModelLogin(
    val name: String, val provider: String, val apiKey: String, val baseUrl: String, val model: String,
    /** The model's context window in tokens; 0: the usual one for the model. */
    val contextWindow: Int = 0,
) {
    companion object {
        fun from(o: JSONObject) = ModelLogin(
            o.getString("name"), o.getString("provider"), o.optString("api_key"), o.optString("base_url"), o.optString("model"),
            o.optInt("context_window"),
        )
    }
}

/** The classification model set up on this device (the desktop's `own_clarifier`). */
data class OwnClarifierLogin(val name: String, val endpoint: String, val model: String)

/** The model a request goes to, or why there is none (in words for the user);
 *  `setUp`: Model settings can fix it. */
sealed interface Resolved {
    data class Ready(val settings: ModelSettings) : Resolved
    data class Problem(val text: String, val setUp: Boolean) : Resolved
}

/**
 * Which model the app asks, as on the desktop (`AppState::client`; ModelConfig.swift):
 * a model the server gives the account wins; otherwise an administrator's own
 * choice on this device. API keys live in the encrypted store, the rest in preferences.
 */
class ModelConfig(context: Context, private val store: SecureStore) {
    private val prefs = context.getSharedPreferences("tinker", Context.MODE_PRIVATE)

    /** The provider chosen on this device (`anthropic`, `openai`, `opencode-go`, `mistral`, `openrouter`, `local`, `custom`). */
    var provider by mutableStateOf(prefs.getString("model.provider", null) ?: "anthropic")
    var effort by mutableStateOf(prefs.getString("model.effort", null) ?: "high")
    /** Look for a saved app before building a new one. */
    /** Send an app's errors back to the model on their own (up to 3 tries in a row). */
    var autoFix by mutableStateOf(prefs.getBoolean("autoFix", true))
    /** The prompt coach offers questions for a short first request (the desktop's /coach). Kept at once. */
    var coach: Boolean
        get() = coachOn
        set(on) { coachOn = on; prefs.edit().putBoolean("coach", on).apply() }
    private var coachOn by mutableStateOf(prefs.getBoolean("coach", true))
    /** The coach asks its questions as buttons before sending, instead of suggesting while typing. Kept at once. */
    var coachAsks: Boolean
        get() = coachAsksOn
        set(on) { coachAsksOn = on; prefs.edit().putBoolean("coachAsks", on).apply() }
    private var coachAsksOn by mutableStateOf(prefs.getBoolean("coachAsks", false))
    /** Long pictures in an app's code go to the model as short placeholders, put back in
     *  what it writes (the desktop's "Leave app pictures out of the context"). Kept at once. */
    var stubImages: Boolean
        get() = stubImagesOn
        set(on) { stubImagesOn = on; prefs.edit().putBoolean("stubImages", on).apply() }
    private var stubImagesOn by mutableStateOf(prefs.getBoolean("stubImages", false))
    /** The largest a picture the model fetches from the web may be in its context, in KB (the
     *  desktop's web_image_kb): larger ones are scaled down to fit (webRequestForModel). Kept at once. */
    var webImageKb: Int
        get() = webImageKbValue
        set(kb) {
            webImageKbValue = kb.coerceIn(WEB_IMAGE_KB_MIN, WEB_IMAGE_KB_MAX)
            prefs.edit().putInt("webImageKb", webImageKbValue).apply()
        }
    private var webImageKbValue by mutableIntStateOf(
        prefs.getInt("webImageKb", webImageKbDefault().toInt()).coerceIn(WEB_IMAGE_KB_MIN, WEB_IMAGE_KB_MAX)
    )

    /** Set after sign-in. */
    var role by mutableStateOf(Role.Administrator)
    var serverLogin by mutableStateOf<ModelLogin?>(null)
    /** The server gives a model only once the person confirms their email address (`ApiClient.modelLogin`). */
    var awaitsConfirmation by mutableStateOf(false)
    /** The server answered the last ask for its model login (`AppModel.refreshModelLogin`); false: it could not be
     *  asked, so `serverLogin` may be missing one it would give. */
    var modelLoginKnown by mutableStateOf(false)

    /** The server would give a model once the person confirms their address, and there is no provider of their own
     *  set up here to use meanwhile (the desktop's `awaits_confirmation`): say so, not "add an API key". */
    val waitsForConfirmation: Boolean
        get() {
            revision
            if (!awaitsConfirmation || serverLogin != null) return false
            val ownUsable = info(provider)?.needsKey != true || apiKey(provider) != null
            return !(role.changesModel && ownUsable)
        }
    /** A provider of one's own was picked here: it wins over the server's model login (the desktop's
     *  `own_login`; anyone but a guest may). Kept at once. */
    var ownLogin: Boolean
        get() = ownLoginOn
        private set(on) { ownLoginOn = on; prefs.edit().putBoolean("model.ownLogin", on).apply() }
    private var ownLoginOn by mutableStateOf(prefs.getBoolean("model.ownLogin", false))

    /** The server's model login when it is the one in use: there is one, and the person has not picked
     *  a provider of their own (the desktop's `AppState::server_login`). */
    val activeServerLogin: ModelLogin? get() = if (ownLogin && role.picksProvider) null else serverLogin

    /** Use the provider set up on this device instead of the server's model login, or go back to the
     *  server's (`/model-login`, the desktop's `use_official_login`). */
    fun useOwnProvider(on: Boolean) = changed { ownLogin = on }

    /** Bumped when a key, model or base URL changes, so what reads them refreshes. */
    var revision by mutableIntStateOf(0); private set

    val providers: List<ProviderInfo> = providers()
    val efforts: List<String> = efforts()

    /** The system prompt library (the desktop's /prompt-select-system): the built-in
     *  guides and the person's own prompts, kept in the app's files. */
    val promptsFolder: String = File(context.filesDir, "Prompts").path
    val prompts = PromptLibrary(promptsFolder)
    /** Bumped when the prompt library changes, so what shows it refreshes. */
    var promptRevision by mutableIntStateOf(0); private set

    fun save() {
        prefs.edit().putString("model.provider", provider).putString("model.effort", effort)
            .putBoolean("autoFix", autoFix).apply()
    }

    // MARK: the system prompt

    /** The guide every request starts with: the library's default prompt. */
    val basePrompt: String get() { promptRevision; return prompts.defaultText() }

    val defaultPromptName: String get() { promptRevision; return prompts.name(prompts.defaultId()) ?: "" }

    /** Change the library, and refresh what shows it. */
    fun <T> changePrompts(change: (PromptLibrary) -> T): T = try { change(prompts) } finally { promptRevision++ }

    fun info(key: String) = providers.firstOrNull { it.key == key }

    // MARK: per-provider values on this device

    fun model(p: String): String { revision; return prefs.getString("model.$p.model", null) ?: info(p)?.defaultModel ?: "" }

    fun setModel(m: String, p: String) = changed { prefs.edit().putString("model.$p.model", m.trim()).apply() }

    /** The context window set for `model` of `p`, in tokens; 0: the usual one for it. */
    fun contextWindow(p: String, model: String): Int { revision; return prefs.getInt(windowKey(p, model), 0) }

    /** Set (0: clear) the context window of `model` of `p`. */
    fun setContextWindow(tokens: Int, p: String, model: String) = changed {
        val e = prefs.edit()
        if (tokens == 0) e.remove(windowKey(p, model)) else e.putInt(windowKey(p, model), tokens.coerceIn(8_192, 10_000_000))
        e.apply()
    }

    private fun windowKey(p: String, model: String) = "model.$p.contextWindow.${model.trim()}"

    /** Empty for the provider's default. */
    fun baseUrl(p: String): String { revision; return prefs.getString("model.$p.baseURL", null) ?: "" }

    fun setBaseUrl(u: String, p: String) = changed { prefs.edit().putString("model.$p.baseURL", u.trim()).apply() }

    /** The limit on model calls per request for `p` (at least 1, at most 1000). */
    fun maxSteps(p: String): Int { revision; return prefs.getInt("model.$p.maxSteps", DEFAULT_MAX_STEPS) }

    fun setMaxSteps(n: Int, p: String) = changed { prefs.edit().putInt("model.$p.maxSteps", n.coerceIn(1, 1000)).apply() }

    fun apiKey(p: String): String? { revision; return runCatching { store.get("provider.$p") }.getOrNull() }

    fun setApiKey(k: String?, p: String) = changed { runCatching { store.set("provider.$p", k?.trim()) } }

    private fun changed(change: () -> Unit) {
        change()
        revision++
    }

    // MARK: the classification model set up here (/classification-login)

    /** The prompt clarifier set up on this device: name, address and model; its key is in the encrypted store. */
    val ownClarifierLogin: OwnClarifierLogin?
        get() {
            revision
            val endpoint = prefs.getString("clarifier.endpoint", null) ?: return null
            return OwnClarifierLogin(prefs.getString("clarifier.name", null) ?: "", endpoint, prefs.getString("clarifier.model", null) ?: "")
        }

    fun clarifierKey(): String? = runCatching { store.get("clarifier") }.getOrNull()

    /** Returns whether it was kept: an address is saved only with the key it was entered for. */
    fun setOwnClarifier(login: OwnClarifierLogin?, key: String?): Boolean {
        val e = prefs.edit()
        if (login == null) {
            e.remove("clarifier.name").remove("clarifier.endpoint").remove("clarifier.model")
            runCatching { store.set("clarifier", null) }
        } else {
            if (key != null && runCatching { store.set("clarifier", key) }.isFailure) return false
            e.putString("clarifier.name", login.name).putString("clarifier.endpoint", login.endpoint).putString("clarifier.model", login.model)
        }
        e.apply()
        changed {}
        return true
    }

    // MARK: what a request uses

    /** The limit for a request now: the server's login has the default, as on the desktop. */
    val requestSteps get() = if (activeServerLogin != null) DEFAULT_MAX_STEPS else maxSteps(provider)

    /** The settings for this device's own choice of `p`, whether or not it is complete. */
    fun ownSettings(p: String): ModelSettings {
        val m = model(p)
        return ModelSettings(p, baseUrl(p), apiKey(p), m, effort, contextWindow(p, m).toUInt())
    }

    fun resolve(): Resolved {
        revision
        if (!role.usesModel) return Resolved.Problem(tr("Your account has no access to the model."), false)
        // On the server's login only an administrator picks a model it leaves open.
        val own = role.changesModel
        activeServerLogin?.let { login ->
            val model = login.model.ifEmpty { if (own) model(login.provider) else "" }
            if (model.isEmpty()) {
                return if (own) Resolved.Problem(tr("No model selected. Choose one in Model settings."), true)
                else Resolved.Problem(NO_SERVER_MODEL, false)
            }
            // The server's window goes with the server's model; a model picked here has its own.
            val window = if (login.contextWindow > 0 && login.model.isNotEmpty()) login.contextWindow else contextWindow(login.provider, model)
            return Resolved.Ready(ModelSettings(
                login.provider, login.baseUrl.ifEmpty { baseUrl(login.provider) }, login.apiKey.ifEmpty { null }, model, effort,
                window.toUInt(),
            ))
        }
        if (waitsForConfirmation) return Resolved.Problem(UNCONFIRMED, false)
        if (!role.picksProvider) return Resolved.Problem(NO_SERVER_MODEL, false)
        val s = ownSettings(provider)
        val info = info(provider)
        if (info?.needsKey == true && s.apiKey == null) {
            return Resolved.Problem(tr("Add an API key for %@ in Model settings.", info.label), true)
        }
        if (s.model.isEmpty()) return Resolved.Problem(tr("No model selected. Choose one in Model settings."), true)
        if (provider.startsWith("custom") && s.baseUrl.isEmpty()) {
            return Resolved.Problem(tr("Enter the address of your custom provider in Model settings."), true)
        }
        return Resolved.Ready(s)
    }

    val isReady get() = resolve() is Resolved.Ready

    /** The server's model login is in use and names its model: there is no model to pick (the desktop's `model_from_server`). */
    val modelFromServer get() = activeServerLogin?.model?.isNotEmpty() == true

    /** Effort only with their own Anthropic login, not the server's (the desktop's `canPickEffort`). */
    val picksEffort get() = role.picksProvider && activeServerLogin == null && provider == "anthropic"

    /** What Model settings shows to someone who may not change it. */
    val serverModelSummary: String?
        get() = activeServerLogin?.let { l ->
            val label = info(l.provider)?.label ?: l.provider
            if (l.model.isEmpty()) "${l.name} ($label)" else "${l.name} · ${l.model}"
        }

    companion object {
        /** `tinker_core::agent::MAX_STEPS`. */
        const val DEFAULT_MAX_STEPS = 30
        /** `tinker_core::image_fit::WEB_IMAGE_KB_MIN` and `_MAX`. */
        const val WEB_IMAGE_KB_MIN = 10
        const val WEB_IMAGE_KB_MAX = 150
        val NO_SERVER_MODEL get() = tr("The server sets no model for your account. Ask an administrator.")
        val UNCONFIRMED get() = tr("Confirm your email address first: open the link we mailed you when you created your account.")
    }
}
