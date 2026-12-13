package com.gepsoft.tinker

import android.os.Build
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.size
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Star
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.DialogProperties
import org.json.JSONObject

// "Send feedback…" (Feedback.swift, the desktop's Help menu): a few stars and some
// words about the app, sent to the server (`POST /v1/feedback`). Settings opens it;
// it needs a server.

/** `stars` is 1 to 5, or 0 when none were picked. */
suspend fun ApiClient.sendFeedback(stars: Int, message: String, version: String, os: String) {
    val body = JSONObject().put("stars", stars).put("message", message).put("app_version", version).put("os", os)
    request("v1/feedback", "POST", body.toString(), auth = true)
}

@Composable
fun FeedbackDialog(model: AppModel, dismiss: () -> Unit) {
    var stars by remember { mutableIntStateOf(0) }
    var message by remember { mutableStateOf("") }
    var sending by remember { mutableStateOf(false) }
    var error by remember { mutableStateOf<String?>(null) }
    val send = {
        sending = true
        error = null
        val os = "Android ${Build.VERSION.RELEASE} (${Build.MANUFACTURER} ${Build.MODEL})"
        model.launch {
            try {
                model.call { it.sendFeedback(stars, message, BuildConfigVersion.name, os) }
                model.show(tr("Thank you for your feedback!"))
                dismiss()
            } catch (e: ApiError) {
                error = e.message
                sending = false
            }
        }
    }
    AlertDialog(
        onDismissRequest = { if (!sending) dismiss() },
        properties = DialogProperties(dismissOnClickOutside = false),
        title = { Text(tr("Send feedback")) },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Text(tr("How would you rate this app?"), style = MaterialTheme.typography.labelLarge)
                Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.Center) {
                    for (n in 1..5) {
                        IconButton(onClick = { stars = n }) {
                            Icon(
                                Icons.Default.Star, contentDescription = tr("%lld stars", n), Modifier.size(30.dp),
                                tint = if (n <= stars) Color(0xFFFF9500) else MaterialTheme.colorScheme.outlineVariant,
                            )
                        }
                    }
                }
                OutlinedTextField(message, { message = it }, Modifier.fillMaxWidth().heightIn(min = 140.dp))
                Text(
                    tr("Let us know what you think of this app, the good points the bad points and any suggestions you can think of. Thanks!"),
                    style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
                error?.let { Text(it, color = MaterialTheme.colorScheme.error, style = MaterialTheme.typography.bodySmall) }
            }
        },
        confirmButton = {
            TextButton(onClick = send, enabled = !sending && (stars > 0 || message.isNotBlank())) {
                Text(if (sending) tr("Sending…") else tr("Send"))
            }
        },
        dismissButton = { TextButton(onClick = dismiss, enabled = !sending) { Text(tr("Close")) } },
    )
}
