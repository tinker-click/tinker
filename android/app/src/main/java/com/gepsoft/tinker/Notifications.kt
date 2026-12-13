package com.gepsoft.tinker

import android.Manifest
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.os.Build
import androidx.core.app.NotificationCompat
import androidx.core.app.NotificationManagerCompat
import androidx.core.content.ContextCompat

/** A turn ended while the person was in another app: say so with a system notification, titled
 *  with the stage's name, as the desktop does (`notify_turn_end`). Nothing is shown while Tinker
 *  is on screen, or when the person stopped the turn. */
object TurnNotice {
    private const val CHANNEL = "turns"

    /** Tinker is on screen (MainActivity's onStart and onStop). */
    var visible = false

    /** Ask once, at the first request, for leave to notify (Android 13 and later). */
    suspend fun askOnce(context: Context) {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.TIRAMISU) return
        val prefs = context.getSharedPreferences("tinker", Context.MODE_PRIVATE)
        if (prefs.getBoolean("askedNotifications", false)) return
        prefs.edit().putBoolean("askedNotifications", true).apply()
        Permissions.request(context, listOf(Manifest.permission.POST_NOTIFICATIONS))
    }

    fun turnEnded(context: Context, title: String, failed: Boolean) {
        if (visible) return
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU &&
            ContextCompat.checkSelfPermission(context, Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED
        ) return
        val manager = context.getSystemService(NotificationManager::class.java)
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            manager.createNotificationChannel(NotificationChannel(CHANNEL, tr("Finished requests"), NotificationManager.IMPORTANCE_DEFAULT))
        }
        val open = PendingIntent.getActivity(
            context, 0,
            Intent(context, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP or Intent.FLAG_ACTIVITY_CLEAR_TOP),
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
        )
        val name = title.ifEmpty { "Tinker" }.let { if (it.length > 60) it.take(59) + "…" else it }
        val notice = NotificationCompat.Builder(context, CHANNEL)
            .setSmallIcon(R.mipmap.ic_launcher_foreground)
            .setContentTitle(name)
            .setContentText(if (failed) tr("Your request ran into a problem.") else tr("Your request is done."))
            .setContentIntent(open)
            .setAutoCancel(true)
            .build()
        runCatching { NotificationManagerCompat.from(context).notify(CHANNEL.hashCode(), notice) }
    }
}

/** Checking the inbox on the library's server for apps people sent you, every few minutes
 *  (Settings > Check the inbox every, never fewer than 3; the desktop's ui/js/inbox-watch.js):
 *  a system notification when one arrives while you are in another app, a message at the
 *  bottom of the screen when you are in this one. The apps already told about are kept on
 *  this device, so each one is told about once. Checks run while Android keeps Tinker alive.
 *  Invitations to groups and requests to join yours count and are told about too, and while
 *  anything waits its count sits on the message box (Stage.kt `InboxBadge`), which opens the
 *  inbox, as on the desktop. */
object InboxWatch {
    private const val CHANNEL = "inbox"
    const val MIN_MINUTES = 3
    const val MAX_MINUTES = 24 * 60

    private fun prefs(context: Context) = context.getSharedPreferences("tinker", Context.MODE_PRIVATE)

    fun minutes(context: Context): Int = prefs(context).getInt("inboxCheckMinutes", 10).coerceIn(MIN_MINUTES, MAX_MINUTES)
    fun setMinutes(context: Context, minutes: Int) = prefs(context).edit().putInt("inboxCheckMinutes", minutes.coerceIn(MIN_MINUTES, MAX_MINUTES)).apply()

    /** Something waiting: an id of its own kind (an app's number, `gi<id>` for an invitation,
     *  `gr<id>` for a request to join) and what to say about it alone. */
    data class Waiting(val id: String, val say: String)

    /** Everything waiting: the apps sent to you, then the groups' invitations and requests. */
    fun waiting(apps: List<InboxItem>, groups: GroupInbox): List<Waiting> {
        val where = tr("Share") + " > " + tr("View Inbox")
        return apps.map { Waiting(it.id.toString(), tr("%@ sent you “%@”. Open it from %@.", it.fromName.ifEmpty { it.fromEmail }, it.title, where)) } +
            groups.invitations.map { Waiting("gi${it.id}", tr("%@ invited you to “%@”. Open it from %@.", it.sender, it.groupName, where)) } +
            groups.requests.map { Waiting("gr${it.id}", tr("%@ asks to join “%@”. Open it from %@.", it.sender, it.groupName, where)) }
    }

    private fun told(context: Context): Set<String> =
        prefs(context).getString("inbox.told", "")!!.split(',').filter { it.isNotEmpty() }.toSet()

    private fun remember(context: Context, ids: List<String>) = prefs(context).edit().putString("inbox.told", ids.joinToString(",")).apply()

    /** What arrived since the last check, told about once; what left the inbox is forgotten. */
    fun fresh(context: Context, items: List<Waiting>): List<Waiting> {
        val known = told(context)
        remember(context, items.map { it.id })
        return items.filter { it.id !in known }
    }

    /** What to say about `fresh` (not empty). */
    fun message(fresh: List<Waiting>): String =
        if (fresh.size == 1) fresh.first().say else tr("Inbox: %lld waiting", fresh.size)

    /** A system notification, while Tinker is not on screen; false when it is (or notifications are off). */
    fun notify(context: Context, body: String): Boolean {
        if (TurnNotice.visible) return false
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU &&
            ContextCompat.checkSelfPermission(context, Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED
        ) return false
        val manager = context.getSystemService(NotificationManager::class.java)
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            manager.createNotificationChannel(NotificationChannel(CHANNEL, tr("Inbox"), NotificationManager.IMPORTANCE_DEFAULT))
        }
        val open = PendingIntent.getActivity(
            context, 1,
            Intent(context, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP or Intent.FLAG_ACTIVITY_CLEAR_TOP),
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
        )
        val notice = NotificationCompat.Builder(context, CHANNEL)
            .setSmallIcon(R.mipmap.ic_launcher_foreground)
            .setContentTitle(tr("Inbox"))
            .setContentText(body)
            .setStyle(NotificationCompat.BigTextStyle().bigText(body))
            .setContentIntent(open)
            .setAutoCancel(true)
            .build()
        return runCatching { NotificationManagerCompat.from(context).notify(CHANNEL.hashCode(), notice) }.isSuccess
    }
}
