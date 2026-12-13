package com.gepsoft.tinker

import android.content.Context
import android.content.Intent
import android.util.Base64
import android.webkit.MimeTypeMap
import androidx.core.content.FileProvider
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import org.json.JSONArray
import org.json.JSONObject
import uniffi.tinker_ffi.CoreException
import uniffi.tinker_ffi.fileSpot
import uniffi.tinker_ffi.isRawPhoto
import uniffi.tinker_ffi.pictureForUpload
import uniffi.tinker_ffi.uploadLimit
import java.io.File

// The account's meta entries (storage, allowed hosts) and its stored files
// (`tinker.files`), as Bridge.swift reaches them: on the server, or in the
// library on the device.

/** A method whose answer is any JSON, kept as org.json values to hand to an app as is. */
suspend fun ApiClient.rpcJson(method: String, vararg args: Any?): Any? =
    rpc(method, JSONArray().apply { args.forEach { put(it ?: JSONObject.NULL) } })

suspend fun ApiClient.metaGet(key: String): String? = rpcJson("meta_get", key) as? String
suspend fun ApiClient.metaSet(key: String, value: String) { rpcJson("meta_set", key, value) }
suspend fun ApiClient.metaDelete(key: String) { rpcJson("meta_delete", key) }

/** Web hosts allowed for good (kept on the server, as on the desktop). */
suspend fun ApiClient.allowedHosts(): Set<String> =
    (rpcJson("allowed_hosts") as? JSONArray)?.let { a -> List(a.length()) { a.getString(it) }.toSet() } ?: emptySet()

suspend fun ApiClient.allowHost(host: String) { rpcJson("allow_host", host) }
suspend fun ApiClient.removeHost(host: String) { rpcJson("remove_host", host) }

// MARK: stored files

suspend fun ApiClient.fileList(query: String, mime: String, tag: String, limit: Int): JSONArray =
    rpcJson("vfile_list", query, mime, tag, limit) as? JSONArray ?: JSONArray()

suspend fun ApiClient.fileInfo(id: Int): JSONObject? = rpcJson("vfile_get", id) as? JSONObject

suspend fun ApiClient.deleteFile(id: Int): Boolean = rpcJson("vfile_delete", id) as? Boolean ?: false

suspend fun ApiClient.fileData(id: Int): ByteArray {
    val data = local?.let { withContext(Dispatchers.IO) { it.fileData(id.toLong()) } } ?: download("v1/files/$id/data")
    return data ?: throw ApiError.Server("The file's data is missing.")
}

/** `POST /v1/files`: the bytes, with their metadata in the `X-TenKts-File` header.
 *  Answers the file and whether it is new. */
suspend fun ApiClient.saveFile(meta: JSONObject, data: ByteArray): Pair<JSONObject, Boolean> {
    val body = local?.let { l ->
        withContext(Dispatchers.IO) {
            try {
                l.filePut(meta.toString(), data)
            } catch (e: CoreException) {
                throw ApiError.Server(e.describe())
            }
        }
    } ?: upload("v1/files", data, mapOf("X-TenKts-File" to Base64.encodeToString(meta.toString().toByteArray(), Base64.NO_WRAP)))
    val o = runCatching { JSONObject(body) }.getOrNull() ?: throw ApiError.Server(body.take(300))
    o.optJSONObject("error")?.let { throw ApiError.Server(it.optString("message", "Failed.")) }
    val pair = o.optJSONArray("ok")
    val file = pair?.optJSONObject(0) ?: throw ApiError.Server("Unexpected answer from the server.")
    return file to pair.optBoolean(1, true)
}

/** Save bytes as a stored file, in `folder` (a path, made when missing; a slash in `name`
 *  works too) or in the folder with id `folderId`. Answers `{file, duplicate}` like the
 *  desktop, the file showing its folder's path. */
suspend fun AppModel.saveFile(
    name: String, data: ByteArray, mime: String?, description: String, tags: List<String>, source: String,
    folder: String = "", folderId: Int? = null,
): JSONObject {
    val spot = try { fileSpot(folder, name) } catch (e: CoreException) { throw ApiError.Server(e.describe()) }
    val type = mime?.ifEmpty { null }
        ?: MimeTypeMap.getSingleton().getMimeTypeFromExtension(spot.name.substringAfterLast('.', "").lowercase())
        ?: "application/octet-stream"
    var target = folderId
    if (folderId == null || spot.folders.isNotEmpty()) target = call { it.placeFolder(spot.folders, folderId) }
    val meta = JSONObject().put("name", spot.name).put("folder_id", target ?: JSONObject.NULL).put("mime", type)
        .put("description", description).put("tags", JSONArray(tags)).put("source", source)
        .put("source_path", JSONObject.NULL).put("original_modified_at", JSONObject.NULL)
    val (file, created) = call { it.saveFile(meta, data) }
    return JSONObject().put("file", call { it.withFolders(file) } ?: file).put("duplicate", !created)
}

/** The most bytes one stored file may have: the library on the device's, else what the server
 *  says in `v1/health`, else what a server that does not say takes. */
val AppModel.fileLimit: Long
    get() = if (onDevice) uploadLimit(true).toLong() else maxUpload ?: uploadLimit(false).toLong()

/** The pictures `fitPicture` may change: camera raw photos, and those it (or Android, for HEIC) can scale down. */
fun isFittablePicture(name: String): Boolean =
    isRawPhoto(name) || name.substringAfterLast('.', "").lowercase() in setOf("jpg", "jpeg", "png", "webp", "heic", "heif")

/** What to store for a picture a person adds, as the desktop does: a camera raw photo becomes the
 *  full-size JPEG in it, and a picture over the limit a smaller JPEG that fits, both named
 *  `<stem>.jpg`; anything else stays as it is. The engine reads only JPEG, PNG, WebP and raw, so a
 *  large HEIC picture is made a JPEG here first. Slow for a large photo, so off the main thread. */
suspend fun AppModel.fitPicture(name: String, data: ByteArray): Pair<String, ByteArray> {
    if (!isFittablePicture(name)) return name to data
    val limit = fileLimit
    return withContext(Dispatchers.Default) {
        var n = name
        var d = data
        if (d.size > limit && name.substringAfterLast('.', "").lowercase() in setOf("heic", "heif")) {
            heifToJpeg(d)?.let { n = name.substringBeforeLast('.') + ".jpg"; d = it }
        }
        val fitted = try {
            pictureForUpload(n, d, limit.toULong())
        } catch (e: CoreException) {
            throw ApiError.Server(e.describe())
        }
        fitted?.let { it.name to it.data } ?: (n to d)
    }
}

/** A HEIC or HEIF picture as a full-size JPEG, upright; null when Android cannot read it. */
private fun heifToJpeg(data: ByteArray): ByteArray? = runCatching {
    val bitmap = (if (android.os.Build.VERSION.SDK_INT >= android.os.Build.VERSION_CODES.P) {
        // ImageDecoder turns the photo upright as it reads it.
        android.graphics.ImageDecoder.decodeBitmap(android.graphics.ImageDecoder.createSource(java.nio.ByteBuffer.wrap(data))) { d, _, _ ->
            d.allocator = android.graphics.ImageDecoder.ALLOCATOR_SOFTWARE
        }
    } else {
        android.graphics.BitmapFactory.decodeByteArray(data, 0, data.size)
    }) ?: return@runCatching null
    java.io.ByteArrayOutputStream().use { out ->
        bitmap.compress(android.graphics.Bitmap.CompressFormat.JPEG, 92, out)
        bitmap.recycle()
        out.toByteArray()
    }
}.getOrNull()

/** While `count` pictures a person added are made fit to store: "Processing image…" with a spinner,
 *  in /files and under the message box (`AppModel.processing`). Nothing shows without pictures. */
suspend fun <T> AppModel.processingPictures(count: Int, block: suspend () -> T): T {
    if (count == 0) return block()
    val before = processing
    processing = if (count == 1) tr("Processing image…") else tr("Processing images…")
    try {
        return block()
    } finally {
        processing = before
    }
}

/** A stored file's bytes in a cache file named like it, to open or share. */
suspend fun AppModel.tempCopy(id: Int): File {
    val info = call { it.fileInfo(id) } ?: throw ApiError.Server("There is no stored file #$id.")
    val data = call { it.fileData(id) }
    val name = info.optString("name").substringAfterLast('/').ifEmpty { "file" }
    return withContext(Dispatchers.IO) {
        val dir = File(getApplication<android.app.Application>().cacheDir, "files/${System.nanoTime()}").apply { mkdirs() }
        File(dir, name).apply { writeBytes(data) }
    }
}

private fun uriFor(context: Context, file: File) = FileProvider.getUriForFile(context, "${context.packageName}.files", file)

/** A file, in the app the system picks for it (read only: changes there are not saved back). */
fun openFile(context: Context, file: File, mime: String?) {
    val view = Intent(Intent.ACTION_VIEW).setDataAndType(uriFor(context, file), mime ?: "*/*")
        .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
    context.startActivity(Intent.createChooser(view, file.name).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
}

/** A file, in the share sheet (save it, send it, …). */
fun shareFile(context: Context, file: File, mime: String?) {
    val send = Intent(Intent.ACTION_SEND).setType(mime ?: "*/*").putExtra(Intent.EXTRA_STREAM, uriFor(context, file))
        .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
    context.startActivity(Intent.createChooser(send, file.name).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
}
