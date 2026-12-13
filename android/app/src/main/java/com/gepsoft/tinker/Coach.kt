package com.gepsoft.tinker

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Close
import androidx.compose.material3.Button
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.delay
import uniffi.tinker_ffi.Clarifier
import uniffi.tinker_ffi.CoachChoice
import uniffi.tinker_ffi.CoachPick
import uniffi.tinker_ffi.CoachQuestion
import uniffi.tinker_ffi.CoachSuggestion
import uniffi.tinker_ffi.coachCompose
import uniffi.tinker_ffi.coachSuggest

// The prompt coach (Coach.swift; the desktop's ui/js/composer/coach.js): a few questions that
// turn a short first request ("a timer") into a good one. Each picked choice adds a sentence
// to the request in the box, which stays the person's to edit. The rules are the engine's
// (`tinker_core::coach`). Two ways to offer the questions (Settings, `/coach`):
// - suggested: a ✎ row among the suggestions opens a strip of questions under the
//   message box; sending is up to the person.
// - asked: sending a short first request opens the questions as buttons above the
//   message box instead, and the request goes only once every single-choice question is
//   answered (Send), or with "Do it anyway". "Anything else?" questions are never required.

/** The questions open for one request. */
data class CoachFlow(
    val suggestion: CoachSuggestion,
    /** The request as typed. */
    val base: String,
    val picks: List<CoachPick>,
    /** What the box holds: if it changes by typing, the questions go. */
    val text: String,
    /** Above the box, with Send and Do it anyway. */
    val ask: Boolean,
    val tried: Boolean = false,
) {
    fun picked(q: CoachQuestion, o: CoachChoice) = picks.any { it.question == q.id && it.option == o.id }

    /** A question is asked when it has no `after`, or one of its `after` choices is picked. */
    fun asked(q: CoachQuestion) = q.after.isEmpty() || q.after.any { a -> picks.any { "${it.question}.${it.option}" == a } }

    /** Asked mode: a single-choice question that is asked needs an answer. */
    fun missing(q: CoachQuestion) = !q.multi && asked(q) && picks.none { it.question == q.id }

    val complete get() = suggestion.questions.none(::missing)

    fun toggle(q: CoachQuestion, o: CoachChoice): CoachFlow {
        val was = picked(q, o)
        var next = picks.filterNot { if (q.multi) it.question == q.id && it.option == o.id else it.question == q.id }
        if (!was) next = next + CoachPick(q.id, o.id)
        val flow = copy(picks = next)
        // Picks of a question that is no longer asked go too.
        return flow.copy(picks = next.filter { p -> suggestion.questions.firstOrNull { it.id == p.question }?.let(flow::asked) ?: false })
    }

    /** The request with the picked choices' sentences. */
    val composed get() = coachCompose(base, suggestion, picks)

    companion object {
        /** The questions for what is in the box, when it would be the task's first request: what the
         *  server's prompt clarifier said about it, when it has answered (`ask`), else the coach's rules.
         *  `privately`: the request as the clarifier may see it (scrubbed with a database's privacy
         *  on and the clarifier elsewhere, as the turn will send it), null when it can't be. */
        fun match(request: String, clarifier: Clarifier?, privately: (String) -> String? = { it }): CoachSuggestion? {
            val q = asked(request) ?: return null
            if (clarifier != null) privately(q)?.let { sent -> clarifier.known(sent, StageSession.language)?.let { return it.questions } }
            return coachSuggest(q, StageSession.language)
        }

        /** Ask the prompt clarifier (TypeSafe's Jev) about what is in the box, so that `match` has its
         *  answer. Called after a pause in typing; at most `waitMs`, then the coach's rules stand. */
        suspend fun ask(request: String, clarifier: Clarifier, waitMs: Long = 600, privately: (String) -> String? = { it }) {
            val q = asked(request) ?: return
            val sent = privately(q) ?: return
            clarifier.suggest(sent, StageSession.language, waitMs.toULong())
        }

        /** The request as the coach reads it; null for a command or several lines. */
        private fun asked(request: String): String? {
            val q = request.trim()
            return if (q.isEmpty() || q.startsWith("/") || q.startsWith("\\") || q.contains('\n')) null else q
        }

        /** The questions with what the request already says picked; the box then holds `composed`. */
        fun open(suggestion: CoachSuggestion, request: String, ask: Boolean): CoachFlow {
            val picks = mutableListOf<CoachPick>()
            for (q in suggestion.questions) {
                for (o in q.options) {
                    if (o.chosen && (q.multi || picks.none { it.question == q.id })) picks += CoachPick(q.id, o.id)
                }
            }
            val flow = CoachFlow(suggestion, request.trim(), picks, request, ask)
            return flow.copy(text = flow.composed)
        }
    }
}

/** The composer's side of the coach (StageView.swift's Composer): the questions open, the ✎
 *  suggestion, and holding a short first request back when the coach asks before sending. */
class ComposerCoach(private val model: AppModel, private val session: StageSession) {
    var flow by mutableStateOf<CoachFlow?>(null)

    /** A short first request with nothing open: the coach may have questions for it. */
    private val first get() = model.config.coach && model.role.usesModel && session.shown == null && session.prompts.isEmpty()

    /** Bumped when the prompt clarifier has answered, so the ✎ suggestion is worked out again. */
    private var clarified by mutableStateOf(0)

    /** The questions for the ✎ suggestion (offered while typing, unless the coach asks before sending). */
    fun hint(text: String): CoachSuggestion? {
        clarified // read, so a new answer recomposes
        return if (first && flow == null && !model.config.coachAsks) CoachFlow.match(text, model.clarifier, model::forClarifier) else null
    }

    /** What is in the box changed: once typing pauses, ask the server's prompt clarifier about it, so
     *  that the ✎ suggestion and the send gate have its view. Cancelled by the next change. */
    suspend fun clarify(text: String) {
        val clarifier = model.clarifier ?: return
        if (!first || flow != null) return
        delay(300)
        CoachFlow.ask(text, clarifier, privately = model::forClarifier)
        clarified++
    }

    /** The ✎ suggestion was picked: returns what the box holds now. */
    fun suggest(s: CoachSuggestion, text: String): String = CoachFlow.open(s, text, ask = false).also { flow = it }.text

    /** A choice was picked: returns what the box holds now (the request with its sentences). */
    fun pick(q: CoachQuestion, o: CoachChoice): String? {
        val f = flow?.toggle(q, o) ?: return null
        flow = f.copy(text = f.composed)
        return flow?.text
    }

    /** What is in the box changed: typing takes over from the questions. */
    fun typed(text: String) {
        if (flow?.let { it.text != text } == true) flow = null
    }

    /** Whether sending `typed` stops at the coach (asking first): it opens its questions, putting
     *  the request with their sentences in the box (`set`), or says what is still unanswered.
     *  Flags such as /r and /w are left alone, as the sentences would follow them. */
    fun holds(typed: String, set: (String) -> Unit): Boolean {
        if (passing || session.busy || !first || !model.config.coachAsks || Regex("""(^|\s)[/\\][\w-]""").containsMatchIn(typed)) return false
        if (flow?.ask == true) return !send(anyway = false, submit = null)
        val s = CoachFlow.match(typed, model.clarifier, model::forClarifier) ?: return false
        flow = CoachFlow.open(s, typed, ask = true).also { set(it.text) }
        return true
    }

    /** Sending past the coach (`submit` does not stop at it again). */
    private var passing = false

    /** Send what the box holds, past the questions (Send, once they are answered, and Do it anyway).
     *  Returns whether it goes; `submit` null: the caller sends it. */
    fun send(anyway: Boolean, submit: (() -> Unit)?): Boolean {
        val f = flow ?: return true
        if (!anyway && !f.complete) {
            flow = f.copy(tried = true)
            model.show(tr("Answer the questions above, or press Do it anyway."))
            return false
        }
        flow = null
        if (submit != null) {
            passing = true
            try { submit() } finally { passing = false }
        }
        return true
    }
}

/** The questions, as chips; asking first, with Send and Do it anyway. */
@OptIn(ExperimentalLayoutApi::class)
@Composable
fun CoachStrip(flow: CoachFlow, pick: (CoachQuestion, CoachChoice) -> Unit, send: () -> Unit, sendAnyway: () -> Unit, close: () -> Unit,
               modifier: Modifier = Modifier) {
    val describe = tr("Questions that make the request clearer")
    Surface(modifier.fillMaxWidth().semantics { contentDescription = describe }, shape = RoundedCornerShape(18.dp), tonalElevation = 3.dp) {
        Box {
            Column(Modifier.padding(start = 12.dp, top = 12.dp, bottom = 12.dp, end = 40.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
                for (q in flow.suggestion.questions.filter(flow::asked)) {
                    val wanted = flow.ask && flow.tried && flow.missing(q)
                    Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                        Text(
                            q.text, style = MaterialTheme.typography.bodySmall,
                            color = if (wanted) MaterialTheme.colorScheme.error else MaterialTheme.colorScheme.onSurfaceVariant,
                            fontWeight = if (wanted) FontWeight.SemiBold else FontWeight.Normal,
                        )
                        FlowRow(horizontalArrangement = Arrangement.spacedBy(6.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                            for (o in q.options) Chip(o.label, flow.picked(q, o)) { pick(q, o) }
                        }
                    }
                }
                if (flow.ask) {
                    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        Button(onClick = send, Modifier.alpha(if (flow.complete) 1f else 0.45f)) { Text(tr("Send")) }
                        OutlinedButton(onClick = sendAnyway) { Text(tr("Do it anyway")) }
                    }
                }
            }
            IconButton(onClick = close, Modifier.align(Alignment.TopEnd)) {
                Icon(Icons.Default.Close, contentDescription = tr("Close the questions"), Modifier.size(16.dp),
                    tint = MaterialTheme.colorScheme.onSurfaceVariant)
            }
        }
    }
}

@Composable
private fun Chip(label: String, on: Boolean, tap: () -> Unit) {
    val colors = MaterialTheme.colorScheme
    Text(
        label,
        Modifier.clip(CircleShape).background(if (on) colors.primary else colors.surfaceVariant).clickable(onClick = tap)
            .padding(horizontal = 12.dp, vertical = 6.dp),
        color = if (on) colors.onPrimary else colors.onSurface, style = MaterialTheme.typography.bodyMedium,
    )
}
