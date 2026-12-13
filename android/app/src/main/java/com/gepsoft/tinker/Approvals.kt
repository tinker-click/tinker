package com.gepsoft.tinker

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.DialogProperties
import kotlinx.coroutines.CompletableDeferred

// A question to the user before an app (or later the model) does something
// (approval.rs, Bridge.swift): allow it once, for longer, or not at all.

class ApprovalRequest(
    val title: String,
    val detail: String,
    /** "Always allow example.com", "Allow this session"; empty: only once. */
    val longerLabel: String,
    /** Who asks: an app, or the assistant. */
    val fromModel: Boolean,
    /** What an answer for longer also settles: other questions with the same key and grants, or the same host. */
    internal val key: String = "",
    internal val grants: Set<String>? = null,
    internal val host: String? = null,
    internal val answer: CompletableDeferred<Decision> = CompletableDeferred(),
) {
    enum class Decision { Once, Longer, Deny }
}

/**
 * Ask the user, unless already allowed: a web host allowed for good (kept on the
 * server, as on the desktop) or something allowed for this session (`grants`,
 * one set per running app).
 */
suspend fun AppModel.approve(
    title: String, detail: String, longerLabel: String, key: String, grants: MutableSet<String>,
    host: String? = null, fromModel: Boolean = false,
): Boolean {
    if (host != null) {
        val hosts = allowedHosts ?: runCatching { call { it.allowedHosts() } }.getOrDefault(emptySet()).toMutableSet()
            .also { allowedHosts = it }
        if (host in hosts) return true
    } else if (key in grants) {
        return true
    }
    val request = ApprovalRequest(title, detail, longerLabel, fromModel, key, grants, host)
    approvals = approvals + request
    val decision = try {
        request.answer.await()
    } finally {
        approvals = approvals - request
    }
    return when (decision) {
        ApprovalRequest.Decision.Deny -> false
        ApprovalRequest.Decision.Once -> true
        ApprovalRequest.Decision.Longer -> {
            if (host != null) {
                allowedHosts?.add(host)
                runCatching { call { it.allowHost(host) } }
            } else {
                grants += key
            }
            // The questions already waiting for the same thing are answered with this one.
            approvals.filter { other ->
                other !== request && if (host != null) other.host == host else other.host == null && other.key == key && other.grants === grants
            }.forEach { it.answer.complete(ApprovalRequest.Decision.Once) }
            true
        }
    }
}

/** The approval prompt, for the oldest question waiting; answered with its buttons only. */
@Composable
fun ApprovalDialog(model: AppModel) {
    val request = model.approvals.firstOrNull() ?: return
    val decide = { d: ApprovalRequest.Decision -> request.answer.complete(d); Unit }
    AlertDialog(
        onDismissRequest = {},
        properties = DialogProperties(dismissOnBackPress = false, dismissOnClickOutside = false),
        title = {
            Column {
                Text(
                    if (request.fromModel) tr("The assistant wants to") else tr("This app wants to"),
                    style = MaterialTheme.typography.labelLarge, color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
                Text(request.title, fontWeight = FontWeight.Bold)
            }
        },
        text = {
            SelectionContainer {
                Text(
                    request.detail,
                    Modifier.fillMaxWidth().heightIn(max = 200.dp)
                        .background(MaterialTheme.colorScheme.surfaceVariant, RoundedCornerShape(12.dp))
                        .verticalScroll(rememberScrollState()).padding(12.dp),
                    style = MaterialTheme.typography.bodySmall.copy(fontFamily = FontFamily.Monospace),
                )
            }
        },
        confirmButton = {
            Column(Modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Button(onClick = { decide(ApprovalRequest.Decision.Once) }, Modifier.fillMaxWidth()) { Text(tr("Allow once")) }
                if (request.longerLabel.isNotEmpty()) {
                    OutlinedButton(onClick = { decide(ApprovalRequest.Decision.Longer) }, Modifier.fillMaxWidth()) { Text(request.longerLabel) }
                }
                OutlinedButton(onClick = { decide(ApprovalRequest.Decision.Deny) }, Modifier.fillMaxWidth()) { Text(tr("Deny")) }
            }
        },
    )
}
