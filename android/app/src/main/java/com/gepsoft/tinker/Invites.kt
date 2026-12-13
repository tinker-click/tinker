package com.gepsoft.tinker

import org.json.JSONObject
import org.json.JSONTokener
import java.net.URLEncoder

// Invite codes on `tenkts-server` (docs/INVITE-CODES-DESIGN.md, server/src/admin_invites.rs), as the
// desktop's `tools/exec/invites.rs` and iOS's Invites.swift: the model's `invites_*` tools and apps'
// `tinker.invites`, for an administrator signed in to a server only. Reading runs freely; making and
// withdrawing ask every time (Bridge.inviteTool). The codes of a new batch are in the answer once.

/** The tools, in the order the model gets them. */
val INVITE_TOOLS = listOf("invites_list", "invites_show", "invites_create", "invites_revoke", "invites_revoke_code")

/** Whether the invite tools are for this person: an administrator on a server. The library on this
 *  device has no accounts to invite to (and counts its owner as an administrator). */
val AppModel.managesInvites: Boolean get() = !onDevice && config.role == Role.Administrator

/** One call under /v1/admin/invites…: the JSON answer. A 403 is a refusal with its reason, not a lapsed
 *  session (`exchange` signs out on 401 only); a 404 with no reason is a server too old to have the routes. */
suspend fun ApiClient.invitesCall(path: String, method: String = "GET", body: JSONObject? = null): Any {
    if (isOnDevice) throw ApiError.Server("Invite codes need a Tinker server: this library is only on this device.")
    val (code, text) = exchange("v1/admin/invites$path", method, body?.toString())
    val reason = text.trim().take(300)
    return when {
        code in 200..299 -> try {
            JSONTokener(text).nextValue()
        } catch (e: Exception) {
            throw ApiError.Server("Unexpected answer from the server.")
        }
        code == 403 -> throw ApiError.Server(reason.ifEmpty { "Only an administrator can manage invite codes." })
        code == 404 && reason.isEmpty() -> throw ApiError.Server("This server cannot manage invite codes from the app; it needs updating.")
        else -> throw ApiError.Server(reason.ifEmpty { "The server answered $code." })
    }
}

/** A new batch as the user confirms it: the request's checked arguments and the approval's wording. */
data class NewInviteBatch(val body: JSONObject, val detail: String) {
    companion object {
        /** `invites_create`'s arguments, checked as on the desktop (`SysOp::InvitesCreate`). */
        fun from(args: JSONObject): NewInviteBatch {
            val name = (args.opt("name") as? String)?.trim().orEmpty()
            val user = (args.opt("user") as? String)?.trim().orEmpty()
            if (name.isEmpty() && user.isEmpty()) throw ApiError.Server("Give the batch a `name`, or the `user` (an address) it is for.")
            val count = whole(args, "count", 10) ?: throw ApiError.Server("`count` is 1 to 1000 codes.")
            if (count !in 1..1000) throw ApiError.Server("`count` is 1 to 1000 codes.")
            val days = whole(args, "days", 30) ?: throw ApiError.Server("`days` is 1 to 3650.")
            if (days !in 1..3650) throw ApiError.Server("`days` is 1 to 3650.")
            val credit = when (val c = args.opt("credit_usd")) {
                null, JSONObject.NULL -> "100"
                is Boolean -> null
                is Number -> if (c.toDouble() >= 0) c.toString() else null
                is String -> c.trim().ifEmpty { null }
                else -> null
            } ?: throw ApiError.Server("`credit_usd` is dollars, 0 or more, like 100 or 12.50.")
            val shown = credit.removePrefix("$")
            val codes = if (count == 1) {
                tr("One invite code. It makes a power-user account with $%@ of model credit, once, within %lld days.", shown, days)
            } else {
                tr("%lld invite codes. Each one makes a power-user account with $%@ of model credit, once, within %lld days.", count, shown, days)
            }
            val named = when {
                user.isEmpty() -> tr("Batch “%@”.", name)
                name.isEmpty() -> tr("For %@, to pass on to friends.", user)
                else -> tr("Batch “%@”, for %@, to pass on to friends.", name, user)
            }
            val body = JSONObject().put("name", name).put("user", user).put("count", count).put("days", days).put("credit_usd", credit)
            return NewInviteBatch(body, "$codes\n\n$named")
        }

        /** A whole number argument, `default` when missing; null when it is something else. */
        private fun whole(args: JSONObject, key: String, default: Int): Int? = when (val v = args.opt(key)) {
            null, JSONObject.NULL -> default
            is Int -> v
            is Long -> v.toInt()
            is Number -> v.toDouble().takeIf { it == Math.floor(it) }?.toInt()
            else -> null
        }
    }
}

/** `?user=<address>` for the list, or nothing. */
fun inviteListQuery(user: String?): String {
    val u = user?.trim().orEmpty()
    return if (u.isEmpty()) "" else "?user=" + URLEncoder.encode(u, "UTF-8")
}

/** The last four characters of a code as typed, for the approval. */
fun inviteCodeEnds(code: String): String = code.filter { it.isLetterOrDigit() && it.code < 128 }.takeLast(4)
