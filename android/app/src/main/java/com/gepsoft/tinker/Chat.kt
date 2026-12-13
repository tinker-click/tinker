package com.gepsoft.tinker

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Close
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.FilterChip
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.VerticalDivider
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.input.key.Key
import androidx.compose.ui.input.key.KeyEventType
import androidx.compose.ui.input.key.isShiftPressed
import androidx.compose.ui.input.key.key
import androidx.compose.ui.input.key.onPreviewKeyEvent
import androidx.compose.ui.input.key.type
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import uniffi.tinker_ffi.ChatApp
import uniffi.tinker_ffi.ChatTurn
import uniffi.tinker_ffi.chatAsk

// Ask a question (the desktop's File > Ask a question, ui/js/commands/chat.js): a small chat with the
// model about the app on screen, Tinker, or anything else. The questions are listed newest first; the
// one picked shows with its answer. Answers come in text under the Chat system prompt (`chatAsk` in the
// engine), with the app on screen going with each question. The chat is kept in the library (the `chat`
// meta entry, as on the desktop), so it outlasts quitting and follows the person to every device on the
// same server; New chat empties it.

/** The chat's questions, kept on the model so they outlast the dialog. */
class Chat {
    class Turn(val question: String, answer: String = "", busy: Boolean = true) {
        var answer by mutableStateOf(answer)
        var error by mutableStateOf<String?>(null)
        var busy by mutableStateOf(busy)
    }

    val turns = mutableStateListOf<Turn>()
    /** The one shown with its answer. */
    var picked by mutableStateOf<Turn?>(null)
    val busy get() = turns.any { it.busy }

    companion object {
        /** Meta entry holding the chat: a JSON array of `{question, answer}`, oldest first. */
        const val KEY = "chat"
        /** How many turns are kept; older ones are dropped. */
        const val MAX_TURNS = 100

        fun decode(raw: String?): List<ChatTurn> = runCatching {
            val a = org.json.JSONArray(raw ?: "[]")
            (0 until a.length()).mapNotNull { a.optJSONObject(it) }.map { ChatTurn(it.optString("question"), it.optString("answer")) }
        }.getOrDefault(emptyList())

        fun encode(turns: List<ChatTurn>): String =
            org.json.JSONArray(turns.map { org.json.JSONObject().put("question", it.question).put("answer", it.answer) }).toString()
    }
}

/** The saved chat, unless a question is still waiting for its answer. */
suspend fun AppModel.loadChat() {
    if (chat.busy) return
    val saved = try {
        Chat.decode(call { it.metaGet(Chat.KEY) })
    } catch (e: ApiError) {
        return show(e.message ?: "")
    }
    if (chat.busy) return
    chat.turns.clear()
    chat.turns += saved.map { Chat.Turn(it.question, it.answer, busy = false) }
    chat.picked = chat.turns.lastOrNull()
}

/** New chat: forget the saved one. */
fun AppModel.clearChat() {
    if (chat.busy) return
    launch {
        try {
            call { it.metaSet(Chat.KEY, "[]") }
        } catch (e: ApiError) {
            return@launch show(e.message ?: "")
        }
        chat.turns.clear()
        chat.picked = null
    }
}

/** Drop one question and its answer, here and from the saved chat; not while a question is being answered. */
fun AppModel.deleteTurn(turn: Chat.Turn) {
    if (chat.busy) return
    launch {
        try {
            // A question that failed was never saved. Read just before, so another device's questions stay.
            if (turn.error == null) {
                val saved = Chat.decode(call { it.metaGet(Chat.KEY) })
                val i = saved.indexOfLast { it.question == turn.question && it.answer == turn.answer }
                if (i >= 0) call { it.metaSet(Chat.KEY, Chat.encode(saved.filterIndexed { j, _ -> j != i })) }
            }
        } catch (e: ApiError) {
            return@launch show(e.message ?: "")
        }
        chat.turns.remove(turn)
        if (chat.picked === turn) chat.picked = chat.turns.lastOrNull()
    }
}

/** The library's id of the Chat system prompt (`tinker_core::prompts::CHAT_ID`). */
private const val CHAT_PROMPT = "chat"

/** Send a question; false when there is none, or one is still being answered. */
private fun AppModel.ask(chat: Chat, question: String, session: StageSession?): Boolean {
    if (question.isBlank() || chat.busy) return false
    val turn = Chat.Turn(question.trim())
    chat.turns += turn
    chat.picked = turn
    val shown = session?.shown
    val app = shown?.let { ChatApp(it.title, session.prompts.firstOrNull() ?: it.title, it.html) }
    launch {
        try {
            val settings = when (val r = resolveModel()) {
                is Resolved.Ready -> r.settings
                is Resolved.Problem -> throw ApiError.Server(r.text)
            }
            val system = config.prompts.text(CHAT_PROMPT) ?: config.prompts.builtinText(CHAT_PROMPT) ?: ""
            // The saved chat goes before the question (another device may have added to it), and the answer is saved with it.
            val saved = Chat.decode(call { it.metaGet(Chat.KEY) })
            // With a database's privacy on and the model elsewhere, the chat goes scrubbed (the
            // same text the same way each time) and the question is logged; it is kept, and
            // shown, with the real values.
            val sent = { t: String -> scrubbedFor(settings, t) }
            val past = saved.map { ChatTurn(sent(it.question), sent(it.answer)) }
            val shownApp = app?.let { ChatApp(sent(it.title), sent(it.prompt), sent(it.html)) }
            val asked = sent(turn.question)
            if (guards(settings)) privacy.record(0UL, "chat", "", "${settings.provider}/${settings.model}", asked)
            turn.answer = revealed(chatAsk(settings, system, past, asked, shownApp, StageSession.language))
            val kept = (saved + ChatTurn(turn.question, turn.answer)).takeLast(Chat.MAX_TURNS)
            call { it.metaSet(Chat.KEY, Chat.encode(kept)) }
        } catch (e: uniffi.tinker_ffi.CoreException) {
            turn.error = e.describe()
        } catch (e: ApiError) {
            turn.error = e.message
        } finally {
            turn.busy = false
        }
    }
    return true
}

@Composable
fun ChatView(model: AppModel, session: StageSession?) {
    val chat = model.chat
    var text by remember { mutableStateOf("") }
    var deleting by remember { mutableStateOf<Chat.Turn?>(null) }
    val send = { if (model.ask(chat, text, session)) text = "" }
    androidx.compose.runtime.LaunchedEffect(Unit) { model.loadChat() }
    val title = session?.shown?.title?.ifEmpty { null }
    Column(Modifier.fillMaxSize()) {
        Text(
            if (title != null) tr("About “%@”, the app on screen, or anything else.", title)
            else tr("About the app you are building, Tinker, or anything else."),
            Modifier.padding(horizontal = 16.dp, vertical = 4.dp),
            style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant,
        )
        if (model.wideScreen) {
            Row(Modifier.weight(1f).fillMaxWidth()) {
                QuestionList(chat, Modifier.width(260.dp).fillMaxHeight()) { deleting = it }
                VerticalDivider()
                Thread(chat, Modifier.weight(1f).fillMaxHeight())
            }
        } else {
            // A phone: the questions in a row above the one picked.
            if (chat.turns.isNotEmpty()) LazyRow(
                Modifier.fillMaxWidth().padding(vertical = 4.dp),
                horizontalArrangement = Arrangement.spacedBy(6.dp),
                contentPadding = androidx.compose.foundation.layout.PaddingValues(horizontal = 16.dp),
            ) {
                items(chat.turns.reversed(), key = { System.identityHashCode(it) }) { t ->
                    FilterChip(
                        chat.picked == t, { chat.picked = t },
                        label = { Text(t.question, maxLines = 1, overflow = TextOverflow.Ellipsis) },
                        trailingIcon = {
                            Icon(Icons.Default.Close, contentDescription = tr("Delete"), Modifier.size(18.dp).clickable(enabled = !chat.busy) { deleting = t })
                        },
                    )
                }
            }
            HorizontalDivider()
            Thread(chat, Modifier.weight(1f).fillMaxWidth())
        }
        HorizontalDivider()
        Row(Modifier.fillMaxWidth().padding(12.dp), verticalAlignment = Alignment.Bottom) {
            OutlinedTextField(
                text, { text = it },
                Modifier.weight(1f).onPreviewKeyEvent { e ->
                    if (e.key == Key.Enter && !e.isShiftPressed) {
                        if (e.type == KeyEventType.KeyDown) send()
                        true
                    } else false
                },
                placeholder = { Text(tr("Type a question…")) }, maxLines = 5,
                keyboardOptions = KeyboardOptions(imeAction = ImeAction.Send),
                keyboardActions = KeyboardActions(onSend = { send() }),
            )
            Button(onClick = { send() }, enabled = text.isNotBlank() && !chat.busy, modifier = Modifier.padding(start = 8.dp, bottom = 4.dp)) {
                Text(tr("Ask"))
            }
        }
    }
    deleting?.let { t ->
        AlertDialog(
            onDismissRequest = { deleting = null },
            text = { Text(tr("Delete this question and its answer? This can't be undone.")) },
            confirmButton = {
                TextButton(onClick = { deleting = null; model.deleteTurn(t) }) { Text(tr("Delete"), color = MaterialTheme.colorScheme.error) }
            },
            dismissButton = { TextButton(onClick = { deleting = null }) { Text(tr("Cancel")) } },
        )
    }
}

/** The questions, newest at the top. */
@Composable
private fun QuestionList(chat: Chat, modifier: Modifier, delete: (Chat.Turn) -> Unit) {
    if (chat.turns.isEmpty()) {
        Box(modifier.padding(16.dp)) {
            Text(tr("No questions yet."), color = MaterialTheme.colorScheme.onSurfaceVariant)
        }
        return
    }
    LazyColumn(modifier.padding(8.dp), verticalArrangement = Arrangement.spacedBy(2.dp)) {
        items(chat.turns.reversed(), key = { System.identityHashCode(it) }) { t ->
            val on = chat.picked == t
            Row(
                Modifier.fillMaxWidth().clip(RoundedCornerShape(10.dp))
                    .background(if (on) MaterialTheme.colorScheme.primary.copy(alpha = 0.15f) else androidx.compose.ui.graphics.Color.Transparent)
                    .clickable { chat.picked = t }.padding(start = 12.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Text(
                    t.question,
                    Modifier.weight(1f).padding(vertical = 10.dp),
                    maxLines = 2, overflow = TextOverflow.Ellipsis,
                    fontWeight = if (on) FontWeight.SemiBold else FontWeight.Normal,
                    color = if (t.busy) MaterialTheme.colorScheme.onSurfaceVariant else MaterialTheme.colorScheme.onSurface,
                )
                IconButton(onClick = { delete(t) }, Modifier.size(36.dp), enabled = !chat.busy) {
                    Icon(Icons.Default.Close, contentDescription = tr("Delete"), Modifier.size(16.dp))
                }
            }
        }
    }
}

/** The question picked, and its answer. */
@Composable
private fun Thread(chat: Chat, modifier: Modifier) {
    val t = chat.picked ?: return Box(modifier)
    Column(modifier.verticalScroll(rememberScrollState()).padding(16.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
        Text(
            t.question,
            Modifier.clip(RoundedCornerShape(14.dp)).background(MaterialTheme.colorScheme.primary.copy(alpha = 0.12f))
                .padding(horizontal = 14.dp, vertical = 10.dp),
            style = MaterialTheme.typography.bodyLarge,
        )
        val error = t.error
        when {
            t.busy -> Row(verticalAlignment = Alignment.CenterVertically) {
                CircularProgressIndicator(Modifier.padding(end = 10.dp).width(18.dp), strokeWidth = 2.dp)
                Text(tr("Thinking…"), color = MaterialTheme.colorScheme.onSurfaceVariant)
            }
            error != null -> Text(error, color = MaterialTheme.colorScheme.error)
            else -> MarkdownText(t.answer)
        }
    }
}

/** The dialog's own action: start over. */
@Composable
fun NewChatButton(model: AppModel) {
    TextButton(onClick = { model.clearChat() }, enabled = !model.chat.busy && model.chat.turns.isNotEmpty()) { Text(tr("New chat")) }
}

/** The desktop's speech bubble with a question mark, for Ask a question beside the message box. */
val AskIcon: androidx.compose.ui.graphics.vector.ImageVector by lazy {
    androidx.compose.ui.graphics.vector.ImageVector.Builder("Ask", 24.dp, 24.dp, 24f, 24f).addPath(
        androidx.compose.ui.graphics.vector.addPathNodes("M20 11.5a7.5 7.5 0 0 1-11 6.6L4 19.5l1.4-4.5A7.5 7.5 0 1 1 20 11.5z"),
        stroke = androidx.compose.ui.graphics.SolidColor(androidx.compose.ui.graphics.Color.Black), strokeLineWidth = 1.8f,
        strokeLineCap = androidx.compose.ui.graphics.StrokeCap.Round, strokeLineJoin = androidx.compose.ui.graphics.StrokeJoin.Round,
    ).addPath(
        androidx.compose.ui.graphics.vector.addPathNodes("M10.2 9.4a2 2 0 1 1 2.6 1.9c-.5.2-.8.6-.8 1.1v.4M12 15.2v.1"),
        stroke = androidx.compose.ui.graphics.SolidColor(androidx.compose.ui.graphics.Color.Black), strokeLineWidth = 1.8f,
        strokeLineCap = androidx.compose.ui.graphics.StrokeCap.Round, strokeLineJoin = androidx.compose.ui.graphics.StrokeJoin.Round,
    ).build()
}
