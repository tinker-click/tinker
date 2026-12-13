package com.gepsoft.tinker

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.IntrinsicSize
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontStyle
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.delay
import uniffi.tinker_ffi.ChatterRow
import uniffi.tinker_ffi.chatterOpen
import uniffi.tinker_ffi.chatterRows

// The chatter box (Chatter.swift; the desktop's ui/js/stage/chatter.js): tapping the busy
// badge opens a small live view of what the model is streaming (thinking, text, tool calls),
// "Waiting for the model…" until something comes, and it closes when the turn ends. The engine
// keeps only the tail of the few rows that fit (`chatterRows`, ffi/src/debug.rs), and this polls
// it only while open, so a long answer costs the screen nothing.

@Composable
fun ChatterBox(modifier: Modifier = Modifier) {
    var rows by remember { mutableStateOf<List<ChatterRow>>(emptyList()) }
    DisposableEffect(Unit) {
        chatterOpen(true)
        onDispose { chatterOpen(false) }
    }
    LaunchedEffect(Unit) {
        var version = 0UL
        while (true) {
            val snap = chatterRows(version)
            if (snap.version != version) {
                version = snap.version
                rows = snap.rows
            }
            delay(150)
        }
    }
    Surface(modifier.widthIn(max = 520.dp).fillMaxWidth(), shape = RoundedCornerShape(12.dp), tonalElevation = 3.dp) {
        Column(Modifier.padding(10.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
            if (rows.isEmpty()) {
                Text(tr("Waiting for the model…"), fontStyle = FontStyle.Italic, style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant)
            }
            for (row in rows) {
                Row(Modifier.height(IntrinsicSize.Min), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    Box(Modifier.width(2.dp).fillMaxHeight().background(color(row.kind)))
                    Column {
                        Text(label(row).uppercase(), style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                        Text(row.text.takeLast(400), style = MaterialTheme.typography.bodySmall.copy(fontFamily = FontFamily.Monospace),
                            maxLines = 5, overflow = TextOverflow.Ellipsis)
                    }
                }
            }
        }
    }
}

private fun label(row: ChatterRow) = when (row.kind) {
    "tool" -> if (row.name.isEmpty()) tr("tool call") else tr("tool call · %@", row.name)
    "thinking" -> tr("thinking")
    else -> tr("text")
}

@Composable
private fun color(kind: String) = when (kind) {
    "thinking" -> Color(0xFFAF52DE)
    "tool" -> Color(0xFFFF9500)
    else -> MaterialTheme.colorScheme.onSurfaceVariant
}
