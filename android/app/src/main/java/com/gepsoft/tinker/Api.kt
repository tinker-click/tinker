package com.gepsoft.tinker

import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import org.json.JSONArray
import org.json.JSONException
import org.json.JSONObject
import uniffi.tinker_ffi.LocalLibrary
import java.io.IOException
import java.net.HttpURLConnection
import java.net.URI
import java.net.URL

// The HTTP API of `tenkts-server` (see docs/SERVER.md and store/src/api.rs):
// health, sign-in, the account, and the app library (API.swift).

/** What a person with an account may do (`Role` in store/src/api.rs). */
enum class Role(val wire: String) {
    /** VerifiedUser: given by an administrator; the same rights as a user. */
    Administrator("administrator"), PowerUser("power-user"), VerifiedUser("verified-user"), User("user"), Guest("guest");

    /** May ask the model for anything, and change apps. */
    val usesModel get() = this != Guest
    /** May add apps other than copies from the gallery, share them, and make themes and design systems. */
    val createsApps get() = this != Guest
    /** May use the desktop's Tools menu (files, folders, connectors, SoundFonts, statistics, the whole
     *  library, recently deleted apps; but themes and design systems) and the debug log. */
    val usesTools get() = this == Administrator || this == PowerUser
    /** May use the desktop's Model menu: the provider, the model, the effort, the system prompts, the model's tools. */
    val changesModel get() = this == Administrator
    /** May use a model provider of their own instead of the server's, with their own key (the store's `picks_provider`). */
    val picksProvider get() = usesModel

    companion object {
        /** No role: an older server (see AuthUser). A role this build does not know gets the least: a guest. */
        fun from(wire: String?) = wire?.let { w -> entries.firstOrNull { it.wire == w } ?: Guest }
    }
}

data class AuthUser(
    val id: String,
    val email: String,
    val name: String,
    /** Older servers do not say; everyone on them is an administrator. */
    val role: Role? = null,
) {
    val accountRole get() = role ?: Role.Administrator

    fun toJson(): String = JSONObject().put("id", id).put("email", email).put("name", name)
        .put("role", role?.wire ?: JSONObject.NULL).toString()

    companion object {
        fun from(o: JSONObject) = AuthUser(
            o.getString("id"), o.getString("email"), o.optString("name"),
            Role.from(if (o.isNull("role")) null else o.optString("role")),
        )
    }
}

data class Health(
    val name: String,
    val version: String,
    val protocol: Int,
    val auth: List<String>,
    /** The server takes ratings of public apps. */
    val ratings: Boolean,
    /** The server sends email for people (`POST /v1/mail/send`). */
    val mail: Boolean = false,
    /** The server offers Ask a question; an older server does not say, and does. */
    val chat: Boolean = true,
    /** The Android app's newest release (`releases.android`), to nudge older
     *  copies to update (Update.kt). Servers that do not set one do not say.
     *  `release` alone is the desktop app's, whose version numbers are not this
     *  app's, so an older server that only has that nudges no one here. */
    val release: Release? = null,
    /** The super node for shared data on GUN (`wss://…/gun`), when the server has one (DataHost.kt). */
    val gunRelay: String? = null,
    /** The pub of the super node's arbiter, whose claim decisions are trusted. */
    val gunArbiter: String? = null,
    /** The most bytes one stored file may have (`max_upload`); an older server does not say. */
    val maxUpload: Long? = null,
)

data class SessionInfo(val token: String, val user: AuthUser)

data class SignInStart(val loginId: String, val pollKey: String, val url: String, val code: String?)

sealed interface SignInPoll {
    data object Pending : SignInPoll
    data class Ok(val session: SessionInfo) : SignInPoll
    data class Failed(val message: String) : SignInPoll
}

data class AppSummary(
    val id: Int,
    val title: String,
    val prompt: String,
    val useCount: Int,
    val createdAt: Long,
    val lastUsedAt: Long,
    val language: String?,
    /** The owner's grouping (`set_app_category`); null when it has none. */
    val category: String? = null,
    /** Shared with the other people on the server. */
    val isPublic: Boolean = false,
    /** Copied from someone else's public app. */
    val downloaded: Boolean = false,
) {
    fun toJson(): JSONObject = JSONObject().put("id", id).put("title", title).put("prompt", prompt)
        .put("use_count", useCount).put("created_at", createdAt).put("last_used_at", lastUsedAt)
        .put("language", language ?: JSONObject.NULL).put("category", category ?: JSONObject.NULL)
        .put("public", isPublic).put("downloaded", downloaded)

    companion object {
        fun from(o: JSONObject) = AppSummary(
            id = o.getInt("id"),
            title = o.optString("title"),
            prompt = o.optString("prompt"),
            useCount = o.optInt("use_count"),
            createdAt = o.optLong("created_at"),
            lastUsedAt = o.optLong("last_used_at"),
            language = o.optStringOrNull("language"),
            category = o.optStringOrNull("category"),
            isPublic = o.optBoolean("public"),
            downloaded = o.optBoolean("downloaded"),
        )
    }
}

/** A saved app. `windows`: the extra windows saved with it, as JSON text (`Screen.fromSaved`). */
data class CachedApp(val id: Int, val title: String, val html: String, val windows: String? = null) {
    fun toJson(): JSONObject = JSONObject().put("id", id).put("title", title).put("html", html)
        .put("windows", windows ?: JSONObject.NULL)

    companion object {
        fun from(o: JSONObject) = CachedApp(
            o.getInt("id"), o.optString("title"), o.getString("html"),
            if (o.isNull("windows")) null else o.get("windows").toString(),
        )
    }
}

fun JSONObject.optStringOrNull(key: String): String? = if (isNull(key)) null else optString(key)

sealed class ApiError(message: String) : Exception(message) {
    class BadUrl : ApiError("The address must start with https:// (or http:// for a test server).")
    class NotTinker(url: String) : ApiError("$url is not a Tinker server.")
    class ProtocolMismatch(server: Int) :
        ApiError("The server speaks protocol $server but this app speaks $SUPPORTED_PROTOCOL. Update whichever is older.")
    class SignedOut : ApiError("You are signed out. Please sign in again.")
    class Server(message: String) : ApiError(message)
    class Network(message: String) : ApiError("Could not reach the server: $message")

    companion object {
        const val SUPPORTED_PROTOCOL = 2
    }
}

/**
 * A server, or with `local` the library on this device, which answers the same
 * requests in its place (Local.kt).
 */
class ApiClient(val base: String, private val token: String = "", val local: LocalLibrary? = null) {

    companion object {
        /** As the error reports and feedback say it: the server notes both per session (`tinker-cli users list`). */
        private val clientOs = "Android ${android.os.Build.VERSION.RELEASE} (${android.os.Build.MANUFACTURER} ${android.os.Build.MODEL})"

        /** Say which app and system this is, on every request to the server. */
        internal fun identify(conn: HttpURLConnection) {
            conn.setRequestProperty("X-Tinker-Version", BuildConfigVersion.name)
            conn.setRequestProperty("X-Tinker-OS", clientOs)
        }

        /** Trims the text and makes it a base URL (`https://` when no scheme is given). */
        fun normalize(text: String): String {
            var s = text.trim().trimEnd('/')
            if (!s.contains("://")) s = "https://$s"
            val ok = (s.startsWith("https://") || s.startsWith("http://")) &&
                runCatching { URI(s).host }.getOrNull() != null
            if (!ok) throw ApiError.BadUrl()
            return s
        }
    }

    val isOnDevice get() = local != null

    // MARK: plumbing

    internal suspend fun request(path: String, method: String = "GET", body: String? = null, auth: Boolean = false): String =
        response(path, method, body, auth).first

    /** The body and the status. `allowMissing`: a 404 is an answer (an empty body with status 404), not an error;
     *  so are the statuses in `allow` (an empty body with that status). */
    internal suspend fun response(
        path: String, method: String = "GET", body: String? = null, auth: Boolean = false, allowMissing: Boolean = false,
        allow: Set<Int> = emptySet(), headers: ((HttpURLConnection) -> Unit)? = null,
    ): Pair<String, Int> {
        local?.let { return withContext(Dispatchers.IO) { localResponse(it, path, body) to 200 } }
        return withContext(Dispatchers.IO) {
            val conn = try {
                URL("$base/$path").openConnection() as HttpURLConnection
            } catch (e: IOException) {
                throw ApiError.Network(e.message ?: "bad address")
            }
            try {
                conn.requestMethod = method
                conn.connectTimeout = 30_000
                conn.readTimeout = 30_000
                identify(conn)
                if (auth) conn.setRequestProperty("Authorization", "Bearer $token")
                if (body != null) {
                    conn.doOutput = true
                    conn.setRequestProperty("Content-Type", "application/json")
                    conn.outputStream.use { it.write(body.toByteArray()) }
                }
                val code = conn.responseCode
                headers?.invoke(conn)
                val stream = if (code in 200..299) conn.inputStream else conn.errorStream
                val text = stream?.bufferedReader()?.use { it.readText() } ?: ""
                when {
                    code in 200..299 -> text to code
                    code == 404 && allowMissing -> "" to 404
                    code in allow -> "" to code
                    (code == 401 || code == 403) && auth -> throw ApiError.SignedOut()
                    // Password checks are limited per address of the sender (the server says "try again in a minute").
                    code == 429 -> throw ApiError.Server(tr("Too many attempts. Wait a minute, then try again."))
                    else -> throw ApiError.Server(if (text.isEmpty()) "The server answered $code." else text.take(300))
                }
            } catch (e: IOException) {
                throw ApiError.Network(e.message ?: "no response")
            } finally {
                conn.disconnect()
            }
        }
    }

    /** The status and body of a request, whatever the status, for routes whose refusals carry a reason to show
     *  (buying credit, deleting the account). Only 401 signs out: their 403 means "not allowed", not "signed out".
     *  Not for the library on the device. */
    internal suspend fun exchange(path: String, method: String = "GET", body: String? = null): Pair<Int, String> =
        withContext(Dispatchers.IO) {
            val conn = try {
                URL("$base/$path").openConnection() as HttpURLConnection
            } catch (e: IOException) {
                throw ApiError.Network(e.message ?: "bad address")
            }
            try {
                conn.requestMethod = method
                conn.connectTimeout = 30_000
                conn.readTimeout = 60_000
                identify(conn)
                conn.setRequestProperty("Authorization", "Bearer $token")
                if (body != null) {
                    conn.doOutput = true
                    conn.setRequestProperty("Content-Type", "application/json")
                    conn.outputStream.use { it.write(body.toByteArray()) }
                }
                val code = conn.responseCode
                val text = (if (code in 200..299) conn.inputStream else conn.errorStream)?.bufferedReader()?.use { it.readText() } ?: ""
                if (code == 401) throw ApiError.SignedOut()
                code to text
            } catch (e: IOException) {
                throw ApiError.Network(e.message ?: "no response")
            } finally {
                conn.disconnect()
            }
        }

    /** Bytes from the server (stored files' data); null on 404. Not for the library on the device. */
    internal suspend fun download(path: String): ByteArray? = withContext(Dispatchers.IO) {
        val conn = URL("$base/$path").openConnection() as HttpURLConnection
        try {
            conn.connectTimeout = 30_000
            conn.readTimeout = 60_000
            identify(conn)
            conn.setRequestProperty("Authorization", "Bearer $token")
            when (val code = conn.responseCode) {
                in 200..299 -> conn.inputStream.use { it.readBytes() }
                404 -> null
                401, 403 -> throw ApiError.SignedOut()
                else -> throw ApiError.Server("The server answered $code.")
            }
        } catch (e: IOException) {
            throw ApiError.Network(e.message ?: "no response")
        } finally {
            conn.disconnect()
        }
    }

    /** `POST` (or `method`) bytes with extra headers (`POST /v1/files`); the answer's text. */
    internal suspend fun upload(
        path: String, data: ByteArray, headers: Map<String, String>, readTimeout: Int = 60_000, method: String = "POST",
    ): String = withContext(Dispatchers.IO) {
        val conn = URL("$base/$path").openConnection() as HttpURLConnection
        try {
            conn.requestMethod = method
            conn.connectTimeout = 30_000
            conn.readTimeout = readTimeout
            conn.doOutput = true
            identify(conn)
            conn.setRequestProperty("Authorization", "Bearer $token")
            conn.setRequestProperty("Content-Type", "application/octet-stream")
            headers.forEach { (k, v) -> conn.setRequestProperty(k, v) }
            conn.outputStream.use { it.write(data) }
            val code = conn.responseCode
            val text = (if (code in 200..299) conn.inputStream else conn.errorStream)?.bufferedReader()?.use { it.readText() } ?: ""
            when {
                code in 200..299 -> text
                code == 401 || code == 403 -> throw ApiError.SignedOut()
                else -> throw ApiError.Server(text.take(300).ifEmpty { "The server answered $code." })
            }
        } catch (e: IOException) {
            throw ApiError.Network(e.message ?: "no response")
        } finally {
            conn.disconnect()
        }
    }

    internal fun parse(text: String): JSONObject =
        try { JSONObject(text) } catch (e: JSONException) { throw ApiError.Server("Unexpected answer from the server.") }

    private fun session(o: JSONObject) = try {
        SessionInfo(o.getString("token"), AuthUser.from(o.getJSONObject("user")))
    } catch (e: JSONException) {
        throw ApiError.Server("Unexpected answer from the server.")
    }

    // MARK: open endpoints

    suspend fun health(): Health {
        val text = request("v1/health")
        val o = try { JSONObject(text) } catch (e: JSONException) { throw ApiError.NotTinker(base) }
        if (o.optString("name") != "tenkts-server") throw ApiError.NotTinker(base)
        val auth = o.optJSONArray("auth")?.let { a -> List(a.length()) { a.getString(it) } } ?: emptyList()
        val h = Health(
            o.getString("name"), o.optString("version"), o.optInt("protocol", -1), auth, o.optBoolean("ratings"), o.optBoolean("mail"),
            o.optBoolean("chat", true), Release.from(o.optJSONObject("releases")?.optJSONObject("android")),
            o.optString("gun_relay").takeIf { it.isNotEmpty() }, o.optString("gun_arbiter").takeIf { it.isNotEmpty() },
            o.optLong("max_upload", 0).takeIf { it > 0 },
        )
        if (h.protocol != ApiError.SUPPORTED_PROTOCOL) throw ApiError.ProtocolMismatch(h.protocol)
        return h
    }

    suspend fun signIn(email: String, password: String): SessionInfo {
        val body = JSONObject().put("email", email).put("password", password).toString()
        return session(parse(request("v1/auth/password", "POST", body)))
    }

    /** Create an account with an email and password (`POST /v1/auth/register`), signed in.
     *  `invite`: the code typed on the create-account form, if any (server/src/auth/invites.rs). */
    suspend fun register(email: String, password: String, name: String, invite: String = ""): SessionInfo {
        val body = JSONObject().put("email", email).put("password", password).put("name", name)
        if (invite.isNotBlank()) body.put("invite", invite.trim())
        return session(parse(request("v1/auth/register", "POST", body.toString())))
    }

    /** `invite`: the code typed on the create-account form; it counts only if the sign-in makes an account. */
    suspend fun startSignIn(provider: String, invite: String = ""): SignInStart {
        val body = JSONObject().put("provider", provider)
        if (invite.isNotBlank()) body.put("invite", invite.trim())
        val o = parse(request("v1/auth/start", "POST", body.toString()))
        return try {
            SignInStart(o.getString("login_id"), o.getString("poll_key"), o.getString("url"), o.optString("code").ifEmpty { null })
        } catch (e: JSONException) {
            throw ApiError.Server("Unexpected answer from the server.")
        }
    }

    suspend fun poll(start: SignInStart): SignInPoll {
        val body = JSONObject().put("login_id", start.loginId).put("poll_key", start.pollKey).toString()
        val o = parse(request("v1/auth/poll", "POST", body))
        return when (o.optString("status")) {
            "pending" -> SignInPoll.Pending
            "ok" -> SignInPoll.Ok(session(o))
            "" -> throw ApiError.Server("Unexpected answer from the server.")
            else -> SignInPoll.Failed(o.optString("message", "Sign-in failed."))
        }
    }

    // MARK: signed-in endpoints

    suspend fun signOut() {
        runCatching { request("v1/auth/logout", "POST", auth = true) }
    }

    /** Who is signed in, with their role. */
    suspend fun me(): AuthUser = try {
        AuthUser.from(parse(request("v1/auth/me", auth = true)))
    } catch (e: JSONException) {
        throw ApiError.Server("Unexpected answer from the server.")
    }

    /** `POST /v1/rpc/<method>` with the arguments as a JSON array; returns the `ok` value. */
    suspend fun rpc(method: String, args: JSONArray?): Any? {
        val o = parse(request("v1/rpc/$method", "POST", args?.toString(), auth = true))
        o.optJSONObject("error")?.let { throw ApiError.Server(it.optString("message", "The server reported an error.")) }
        return if (o.isNull("ok")) null else o.get("ok")
    }

    suspend fun listApps(): List<AppSummary> {
        val a = rpc("list_apps", null) as? JSONArray ?: return emptyList()
        return List(a.length()) { AppSummary.from(a.getJSONObject(it)) }
    }

    suspend fun app(id: Int): CachedApp? {
        val o = rpc("get", JSONArray().put(id)) as? JSONObject ?: return null
        return CachedApp.from(o)
    }

    /** Records that the app was opened (feeds the "last used" order, as on the desktop). */
    suspend fun touch(id: Int) {
        runCatching { rpc("touch", JSONArray().put(id)) }
    }

    /** Saves a new app; returns its id. */
    suspend fun insertApp(prompt: String, title: String, html: String, provider: String, model: String, language: String): Int =
        rpc("insert_app", JSONArray().put(prompt).put(title).put(html).put(provider).put(model).put(language)) as? Int
            ?: throw ApiError.Server("Unexpected answer from the server.")
}
