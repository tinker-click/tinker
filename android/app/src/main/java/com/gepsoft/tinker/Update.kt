package com.gepsoft.tinker

// Asking people to update when the server announces a newer version of the Android
// app (`releases.android` in /v1/health, `tinker-cli release set --platform android`),
// as the desktop (ui/js/update.js) and iOS (Update.swift) do for their own. "Later"
// waits a week, "Skip this version" waits for the next one; an update the server
// requires (older than its minimum) is asked about on every start.

import android.content.Context
import android.net.Uri
import androidx.compose.foundation.layout.Row
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.window.DialogProperties
import org.json.JSONObject

/** The newest release, as the server announces it (`Release` in store/src/api.rs). */
data class Release(
    /** The newest version, e.g. `0.3.0`. */
    val latest: String,
    /** Copies older than this must update (empty: none must). */
    val minimum: String = "",
    /** The https page to download it from. */
    val url: String = "",
    /** A line on what is new, shown as it is. */
    val notes: String = "",
) {
    /** The nudge for a copy at version `current`, or null when it is up to date (or
     *  either version cannot be read: better no nudge than a wrong one). `Release::nudge`. */
    fun nudge(current: String): UpdateNudge? {
        val now = parseVersion(current) ?: return null
        val newest = parseVersion(latest) ?: return null
        if (compareVersions(now, newest) >= 0) return null
        val required = parseVersion(minimum)?.let { compareVersions(now, it) < 0 } ?: false
        return UpdateNudge(current.trim(), latest.trim().trimStart('v', 'V'), url.trim(), notes.trim(), required)
    }

    companion object {
        /** `o` as the server sends it, or null when it says no release (or one the app cannot read). */
        fun from(o: JSONObject?): Release? {
            val latest = o?.optString("latest").orEmpty()
            if (latest.isEmpty()) return null
            return Release(latest, o!!.optString("minimum"), o.optString("url"), o.optString("notes"))
        }

        /** `1.2.3`, `v1.2`, `1.2.3-beta` → `[1, 2, 3]`, missing parts being 0. A
         *  pre-release or build suffix is ignored. */
        fun parseVersion(v: String): List<ULong>? {
            val core = v.trim().trimStart('v', 'V').takeWhile { it != '-' && it != '+' }
            if (core.isEmpty()) return null
            val parts = core.split('.')
            if (parts.size > 3) return null
            val out = MutableList(3) { 0uL }
            for ((i, part) in parts.withIndex()) {
                if (part.isEmpty() || !part.all { it in '0'..'9' }) return null
                out[i] = part.toULongOrNull() ?: return null
            }
            return out
        }

        private fun compareVersions(a: List<ULong>, b: List<ULong>): Int =
            a.zip(b).firstOrNull { (x, y) -> x != y }?.let { (x, y) -> x.compareTo(y) } ?: 0
    }
}

/** What to tell a copy of the app that is older than the newest release. */
data class UpdateNudge(
    val current: String,
    val latest: String,
    val url: String,
    val notes: String,
    /** Older than the minimum: the update is not optional. */
    val required: Boolean,
) {
    /** The person put this version off ("Later" a week ago at most, or "Skip this version"). */
    fun snoozed(context: Context): Boolean {
        val p = prefs(context)
        if (p.getString(KEY_VERSION, null) != latest) return false
        val until = p.getLong(KEY_UNTIL, -1)
        return until == 0L || System.currentTimeMillis() < until
    }

    /** Put this version off for `days`, or for good when null. */
    fun snooze(context: Context, days: Int?) {
        val until = days?.let { System.currentTimeMillis() + it * 86_400_000L } ?: 0L
        prefs(context).edit().putString(KEY_VERSION, latest).putLong(KEY_UNTIL, until).apply()
    }

    companion object {
        // { version, until }: until 0 = skipped for good
        private const val KEY_VERSION = "update.later.version"
        private const val KEY_UNTIL = "update.later.until"
        const val LATER_DAYS = 7

        private fun prefs(context: Context) = context.getSharedPreferences("tinker", Context.MODE_PRIVATE)
    }
}

/** The update prompt, over whatever is on screen once the library is shown. */
@Composable
fun UpdatePrompt(model: AppModel) {
    val n = model.update ?: return
    val context = LocalContext.current
    val later = {
        if (!n.required) n.snooze(context, UpdateNudge.LATER_DAYS)
        model.update = null
    }
    AlertDialog(
        onDismissRequest = later,
        properties = DialogProperties(dismissOnClickOutside = !n.required),
        title = { Text(if (n.required) tr("Please update the app") else tr("A new version is available")) },
        text = {
            val body = if (n.required) {
                tr("Version %@ is no longer supported. Download version %@ to keep using the app.", n.current, n.latest)
            } else {
                tr("You have version %@. Version %@ is ready to download.", n.current, n.latest)
            }
            Text(if (n.notes.isEmpty()) body else body + "\n\n" + n.notes)
        },
        confirmButton = {
            TextButton(onClick = {
                val uri = Uri.parse(n.url)
                if (uri.scheme?.lowercase() in setOf("https", "http")) openPage(context, uri)
                model.update = null
            }) { Text(tr("Download")) }
        },
        dismissButton = {
            Row {
                if (!n.required) {
                    TextButton(onClick = {
                        n.snooze(context, null)
                        model.update = null
                    }) { Text(tr("Skip this version")) }
                }
                TextButton(onClick = later) { Text(if (n.required) tr("Not now") else tr("Later")) }
            }
        },
    )
}
