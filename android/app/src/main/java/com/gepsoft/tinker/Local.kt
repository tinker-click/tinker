package com.gepsoft.tinker

import android.content.Context
import org.json.JSONArray
import org.json.JSONObject
import uniffi.tinker_ffi.CoreException
import uniffi.tinker_ffi.LocalLibrary
import java.io.File

// Tinker without a server (the desktop's `/app-mode local`, Local.swift): the
// library is a SQLite file on the device, the same one a server keeps for each
// person, and the engine answers each call the way the server would
// (`LocalLibrary`). So the client sends the same requests either way, and the
// rest of the app does not need to know. What only a server has (Discover,
// sharing apps with other people, ratings, a model chosen by an administrator)
// is not offered.

/** The address a client for the device's library reports (never fetched). */
const val ON_DEVICE_BASE = "tinker-device://library"

/** A client for the library on this device. */
fun onDeviceClient(context: Context): ApiClient {
    val file = File(context.filesDir, "Library/library.sqlite")
    val local = try {
        LocalLibrary.open(file.path)
    } catch (e: CoreException) {
        throw ApiError.Server(e.describe())
    }
    return ApiClient(ON_DEVICE_BASE, local = local)
}

/** The engine's error, in words for the person. */
fun CoreException.describe(): String = when (this) {
    is CoreException.Failed -> inOwnWords(reason)
}

/** A message from the server or the engine in the app's language, where the app knows it (iOS's
 *  `inOwnWords`, the desktop's table of server messages); anything else as it came. */
fun inOwnWords(message: String): String = when {
    // A metered model login with no credit left (the server's `OUT_OF_CREDIT`): the error line says so, and the
    // out-of-credit card offers to add some (CreditChrome), as the desktop's `err.out_of_credit` and `offerCredit`.
    message.contains(OutOfCredit.MARKER) -> {
        OutOfCredit.noticed = System.currentTimeMillis()
        tr("Sorry, your Tinker credit has run out. Please add some more in My account.")
    }
    else -> message
}

/** Whoever uses the library on this device: it is theirs, so they may do everything. */
val ON_DEVICE_USER = AuthUser(id = "device", email = "", name = "", role = Role.Administrator)

/** A request answered by the library on this device, as the server would. */
internal fun localResponse(local: LocalLibrary, path: String, body: String?): String {
    val parts = path.split("/").filter { it.isNotEmpty() }
    try {
        if (parts.size == 3 && parts[1] == "rpc") return local.rpc(parts[2], body ?: "")
        return when (path) {
            "v1/health" -> JSONObject().put("name", "tenkts-server").put("version", "")
                .put("protocol", ApiError.SUPPORTED_PROTOCOL).put("auth", JSONArray()).put("ratings", false).toString()
            "v1/auth/me" -> ON_DEVICE_USER.toJson()
            "v1/model-login", "v1/clarifier-login", "v1/auth/logout", "v1/errors" -> ""
            else -> throw ApiError.Server(tr("This needs a Tinker server; the library is on this device."))
        }
    } catch (e: CoreException) {
        throw ApiError.Server(e.describe())
    }
}
