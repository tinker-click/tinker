package com.gepsoft.tinker

import org.json.JSONArray
import org.json.JSONObject

// Sharing an app beyond the library, on `tenkts-server` (server/src/lib.rs, "published
// apps" and the inbox; SharingAPI.swift): a web page at tinker.click/<handle>/<name>, and
// a copy sent to someone on the same server. The desktop's Share menu does the same
// (ui/js/share.js, publish.js, commands/published.js, commands/inbox.js).

/** The person's name on the web and what they have published (`GET /v1/site/me`). */
data class SiteInfo(
    val handle: String?,
    /** Where pages are served, `https://tinker.click`. */
    val site: String,
    val pages: List<SitePage>,
    /** A handle to offer while there is none, made from the person's name or email. */
    val handleSuggestion: String?,
) {
    companion object {
        fun from(o: JSONObject) = SiteInfo(
            o.optStringOrNull("handle"), o.optString("site"),
            o.optJSONArray("pages")?.objects()?.map(SitePage::from) ?: emptyList(),
            o.optStringOrNull("handle_suggestion"),
        )
    }
}

/** Where a page's shared data is: space `owner`/`uid` on GUN. */
data class SiteSpace(val owner: String, val uid: String) {
    companion object {
        fun from(o: JSONObject) = o.optString("owner").takeIf { it.isNotEmpty() }?.let { SiteSpace(it, o.optString("uid")) }
    }
}

/** One published page. */
data class SitePage(
    val slug: String,
    val title: String,
    val publishedAt: Long,
    val url: String?,
    /** The page's shared data on GUN, for a page that shares some. */
    val gun: SiteSpace? = null,
) {
    /** The address without `https://`, as shown. */
    val shownAddress get() = (url ?: slug).replace("https://", "").replace("http://", "")

    companion object {
        fun from(o: JSONObject) = SitePage(
            o.optString("slug"), o.optString("title"), o.optLong("published_at"), o.optStringOrNull("url"),
            o.optJSONObject("gun")?.let(SiteSpace::from),
        )
    }
}

/** An app someone sent (`InboxItem`). */
data class InboxItem(
    val id: Int,
    val fromName: String,
    val fromEmail: String,
    val title: String,
    val prompt: String,
    val note: String,
    val sentAt: Long,
    /** The app's picture (an image data URL). */
    val thumb: String?,
    /** The sender's data space on GUN (`<owner>/<uid>`), when they shared the app's data with you. */
    val gun: String? = null,
) {
    val sender get() = fromName.ifEmpty { fromEmail }

    companion object {
        fun from(o: JSONObject) = InboxItem(
            o.getInt("id"), o.optString("from_name"), o.optString("from_email"), o.optString("title"),
            o.optString("prompt"), o.optString("note"), o.optLong("sent_at"), o.optStringOrNull("thumb"),
            o.optStringOrNull("gun"),
        )
    }
}

/** An inbox item with the app itself, to copy into the library on accepting. */
data class InboxApp(val title: String, val prompt: String, val html: String, val windows: Any?, val thumb: String?, val gun: String? = null)

private fun unexpected() = ApiError.Server("Unexpected answer from the server.")

/** Your handle and what you have published. */
suspend fun ApiClient.siteInfo(): SiteInfo =
    runCatching { SiteInfo.from(JSONObject(request("v1/site/me", auth = true))) }
        .getOrElse { if (it is ApiError) throw it else throw unexpected() }

/** Claim a handle (it can change only while nothing is published). Returns it as the server keeps it. */
suspend fun ApiClient.setHandle(handle: String): String {
    val o = parse(request("v1/site/handle", "PUT", JSONObject().put("handle", handle).toString(), auth = true))
    return o.optStringOrNull("handle") ?: throw unexpected()
}

/** Publish a snapshot of an app as `slug`, replacing the page already there. For an app that
 *  shares data, `app` (its lasting id, `appTag`) and `gunOwner` name its space on GUN. `files`:
 *  the pictures the page lists by SHA-256, on a server that keeps them (`siteFilesMissing`). */
suspend fun ApiClient.publish(
    slug: String, title: String, html: String, app: String? = null, gunOwner: String? = null,
    files: List<String> = emptyList(),
): SitePage {
    val shared = JSONObject()
    // Shared data on GUN: the server has the super node keep the owner's space for this app.
    if (gunOwner != null && app != null) shared.put("gun", JSONObject().put("owner", gunOwner).put("uid", app))
    val body = JSONObject().put("title", title).put("html", html).put("shared", shared)
    if (files.isNotEmpty()) body.put("files", JSONArray(files))
    return SitePage.from(parse(request("v1/site/apps/$slug", "PUT", body.toString(), auth = true)))
}

/** Which of these pictures (by SHA-256) the server does not have yet (`POST /v1/site/files/missing`);
 *  null for an older server, which keeps no pictures apart from the pages (the page then carries
 *  them inside it). An empty list asks only whether the server keeps them. */
suspend fun ApiClient.siteFilesMissing(files: List<String>): List<String>? {
    if (isOnDevice) return null
    val body = JSONObject().put("files", JSONArray(files)).toString()
    val (text, status) = response("v1/site/files/missing", "POST", body, auth = true, allowMissing = true, allow = setOf(405))
    if (status == 404 || status == 405) return null
    val missing = parse(text).optJSONArray("missing") ?: throw unexpected()
    return List(missing.length()) { missing.getString(it) }
}

/** Send one picture of a page, as `publishPreparePage` made it (`PUT /v1/site/files/<sha256>`). */
suspend fun ApiClient.putSiteFile(sha256: String, data: ByteArray) {
    upload("v1/site/files/$sha256", data, emptyMap(), method = "PUT")
}

/** `deleteData` also deletes what visitors sent; otherwise the server keeps it for 30 days. */
suspend fun ApiClient.unpublish(slug: String, deleteData: Boolean = false) {
    response("v1/site/apps/$slug" + if (deleteData) "?data=delete" else "", "DELETE", auth = true, allowMissing = true)
}

/** Send a copy of one of your apps to the person with this address; `gun` (`<owner>/<uid>`)
 *  when its data is shared with them too, so the copy they accept uses it. */
suspend fun ApiClient.sendApp(id: Int, to: String, note: String, gun: String? = null) {
    val body = JSONObject().put("to", to).put("app", id).put("note", note)
    if (gun != null) body.put("gun", gun)
    request("v1/inbox/send", "POST", body.toString(), auth = true)
}

/** Email through the server, from its address in your name; answers come to you. */
suspend fun ApiClient.sendMail(to: List<String>, subject: String, body: String) {
    val o = JSONObject().put("to", JSONArray(to)).put("subject", subject).put("body", body)
    request("v1/mail/send", "POST", o.toString(), auth = true)
}

/** `pictures`: with theirs; checking for new ones needs none. */
suspend fun ApiClient.inbox(pictures: Boolean = true): List<InboxItem> =
    runCatching { JSONArray(request(if (pictures) "v1/inbox" else "v1/inbox?pictures=false", auth = true)).objects().map(InboxItem::from) }
        .getOrElse { if (it is ApiError) throw it else throw unexpected() }

/** The picture of one app of the inbox (an image data URL); null when it has none. */
suspend fun ApiClient.inboxThumb(id: Int): String? {
    val (text, status) = response("v1/inbox/$id/thumb", auth = true, allowMissing = true)
    return if (status == 404) null else text
}

/** One app of the inbox with its HTML; null when it is gone. */
suspend fun ApiClient.inboxApp(id: Int): InboxApp? {
    val (text, status) = response("v1/inbox/$id", auth = true, allowMissing = true)
    if (status == 404) return null
    val o = runCatching { JSONObject(text) }.getOrNull() ?: return null
    if (!o.has("html")) return null
    return InboxApp(
        o.optString("title"), o.optString("prompt"), o.getString("html"),
        if (o.isNull("windows")) null else o.opt("windows"), o.optStringOrNull("thumb"), o.optStringOrNull("gun"),
    )
}

/** Take an app out of the inbox: after copying it, or to decline it. */
suspend fun ApiClient.removeInbox(id: Int) {
    response("v1/inbox/$id", "DELETE", auth = true, allowMissing = true)
}
