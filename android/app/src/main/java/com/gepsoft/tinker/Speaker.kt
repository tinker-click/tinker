package com.gepsoft.tinker

import android.content.Context
import android.os.Bundle
import android.speech.tts.TextToSpeech
import android.speech.tts.UtteranceProgressListener
import android.speech.tts.Voice
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeoutOrNull
import org.json.JSONArray
import org.json.JSONObject
import java.util.Locale

/**
 * `speechSynthesis` for the apps: Android's WebView has none, so the page's polyfill calls
 * `tts_voices`, `tts_speak` and `tts_stop` through the bridge (docs/speech-protocol.md), and the
 * host answers with `tts` events (`start`, `boundary`, `end`, `error`). The system's
 * `TextToSpeech` does the rest. The page keeps the queue; here one utterance is spoken at a time.
 *
 * One `Speaker` per window, started the first time its page reaches for speech and shut down with
 * it. The calls run in order off the main thread, because the engine answers over IPC and a
 * `tts_stop` must not overtake the `tts_speak` before it.
 */
class Speaker(context: Context, private val emit: (JSONObject) -> Unit) {
    /** What is being said: the page's id, and the pieces it was cut into (see `textParts`). */
    private class Speaking(val id: Long, val parts: List<TextPart>)

    private val context = context.applicationContext
    private val lock = Mutex()
    @Volatile private var engine: TextToSpeech? = null
    private var starting: CompletableDeferred<Boolean>? = null
    private var closed = false
    /** Written under `lock`, read by the engine's callbacks on their own thread. */
    @Volatile private var current: Speaking? = null

    private val progress = object : UtteranceProgressListener() {
        /** The utterance a callback is about, if it still is the one being said, and which piece. */
        private fun find(utterance: String?): Pair<Speaking, Int>? {
            val now = current ?: return null
            val (id, part) = utterance?.split(":")?.takeIf { it.size == 2 } ?: return null
            return if (id == now.id.toString()) part.toIntOrNull()?.let { now to it } else null
        }

        override fun onStart(utterance: String?) {
            val (now, part) = find(utterance) ?: return
            if (part == 0) send("start", now.id)
        }

        override fun onRangeStart(utterance: String?, start: Int, end: Int, frame: Int) {
            val (now, part) = find(utterance) ?: return
            val offset = now.parts.getOrNull(part)?.offset ?: return
            send("boundary", now.id) { it.put("charIndex", offset + start).put("charLength", end - start) }
        }

        override fun onDone(utterance: String?) {
            val (now, part) = find(utterance) ?: return
            if (part != now.parts.lastIndex) return
            current = null
            send("end", now.id)
        }

        @Deprecated("Deprecated in Java")
        override fun onError(utterance: String?) = onError(utterance, TextToSpeech.ERROR)

        override fun onError(utterance: String?, code: Int) {
            val (now, _) = find(utterance) ?: return
            current = null
            engine?.stop() // the pieces still queued
            fail(now.id, errorName(code))
        }
    }

    private fun send(ev: String, id: Long, more: (JSONObject) -> Unit = {}) =
        emit(JSONObject().put("__tenkts", "tts").put("ev", ev).put("id", id).also(more))

    private fun fail(id: Long, error: String) = send("error", id) { it.put("error", error) }

    /** The engine, started on first use. Binding to it can take a few seconds on a device just woken. */
    private suspend fun ready(): TextToSpeech {
        if (closed) throw ApiError.Server("Speaking has ended for this window.")
        val started = starting ?: CompletableDeferred<Boolean>().also { done ->
            starting = done
            engine = TextToSpeech(context) { status -> done.complete(status == TextToSpeech.SUCCESS) }
                .apply { setOnUtteranceProgressListener(progress) }
        }
        val ok = withTimeoutOrNull(START_TIMEOUT_MS) { started.await() }
        if (ok == false) {
            // Tried again on the next call: an engine may be installed or enabled meanwhile.
            engine?.shutdown()
            engine = null
            starting = null
        }
        return engine.takeIf { ok == true } ?: throw ApiError.Server("This device has no speech engine available.")
    }

    /** `tts_voices`: `[{name, voiceURI, lang, local, default}]`, without those that would need a download first. */
    suspend fun voices(): JSONArray = locked {
        val tts = ready()
        val default = runCatching { tts.defaultVoice?.name }.getOrNull()
        val list = JSONArray()
        // Some engines throw here, or answer null, while they load.
        runCatching { tts.voices }.getOrNull().orEmpty()
            .filter { TextToSpeech.Engine.KEY_FEATURE_NOT_INSTALLED !in it.features }
            .sortedWith(compareBy({ it.locale.toLanguageTag() }, { it.name }))
            .forEach { v ->
                list.put(JSONObject().put("name", label(v)).put("voiceURI", v.name).put("lang", v.locale.toLanguageTag())
                    .put("local", !v.isNetworkConnectionRequired).put("default", v.name == default))
            }
        list
    }

    /** `tts_speak`: `{id, text, lang?, voice? (voiceURI), rate?, pitch?, volume?}`. Answers at once; how it goes comes as events. */
    suspend fun speak(args: JSONObject) = locked {
        val tts = ready()
        val id = args.optLong("id")
        val text = args.optString("text")
        current = null
        if (text.isBlank()) {
            send("start", id)
            send("end", id)
            return@locked
        }
        if (!choose(tts, args.optString("voice"), args.optString("lang"))) {
            fail(id, if (args.optString("lang").isEmpty()) "voice-unavailable" else "language-unavailable")
            return@locked
        }
        // Normal is 1 in both; the engine refuses 0, and the web's range reaches 10, far past what can be followed.
        tts.setSpeechRate(args.optDouble("rate", 1.0).toFloat().coerceIn(0.1f, 4f))
        tts.setPitch(args.optDouble("pitch", 1.0).toFloat().coerceIn(0.1f, 2f))
        val params = Bundle().apply {
            putFloat(TextToSpeech.Engine.KEY_PARAM_VOLUME, args.optDouble("volume", 1.0).toFloat().coerceIn(0f, 1f))
        }
        val parts = textParts(text, TextToSpeech.getMaxSpeechInputLength() - 1)
        current = Speaking(id, parts)
        parts.forEachIndexed { i, part ->
            val mode = if (i == 0) TextToSpeech.QUEUE_FLUSH else TextToSpeech.QUEUE_ADD
            if (tts.speak(part.text, mode, params, "$id:$i") != TextToSpeech.SUCCESS) {
                current = null
                tts.stop()
                fail(id, "synthesis-unavailable")
                return@locked
            }
        }
    }

    /** `tts_stop`, and a page that loads again. Never starts the engine. */
    suspend fun stop() = locked {
        current = null
        engine?.stop()
        Unit
    }

    /** The window is gone. */
    suspend fun shutdown() = locked {
        closed = true
        current = null
        engine?.stop()
        engine?.shutdown()
        engine = null
        starting = null
    }

    private suspend fun <T> locked(block: suspend () -> T): T = lock.withLock { withContext(Dispatchers.IO) { block() } }

    /** Sets the voice asked for, else one for the language, else the person's default. False: not available. */
    private fun choose(tts: TextToSpeech, voice: String, lang: String): Boolean {
        val named = voice.ifEmpty { null }?.let { name -> runCatching { tts.voices }.getOrNull()?.firstOrNull { it.name == name } }
        if (named != null) return tts.setVoice(named) == TextToSpeech.SUCCESS
        if (lang.isNotEmpty()) return tts.setLanguage(Locale.forLanguageTag(lang.replace('_', '-'))) >= TextToSpeech.LANG_AVAILABLE
        // The voice an earlier utterance chose stays set otherwise.
        val default = runCatching { tts.defaultVoice }.getOrNull()
        return if (default != null) tts.setVoice(default) == TextToSpeech.SUCCESS else tts.setLanguage(Locale.getDefault()) >= TextToSpeech.LANG_AVAILABLE
    }

    private companion object {
        const val START_TIMEOUT_MS = 15_000L

        /** A name a person can pick from: "en-us-x-iob-network" reads "English (United States) iob, online". */
        fun label(v: Voice): String {
            val variant = Regex("-x-([^-]+)").find(v.name)?.groupValues?.get(1)
            val base = v.locale.displayName + (variant?.let { " $it" } ?: "")
            return if (v.isNetworkConnectionRequired) "$base, online" else base
        }

        /** The engine's error, as the web's name for it. */
        fun errorName(code: Int) = when (code) {
            TextToSpeech.ERROR_NETWORK, TextToSpeech.ERROR_NETWORK_TIMEOUT -> "network"
            TextToSpeech.ERROR_NOT_INSTALLED_YET -> "voice-unavailable"
            TextToSpeech.ERROR_OUTPUT -> "audio-hardware"
            TextToSpeech.ERROR_SERVICE -> "synthesis-unavailable"
            else -> "synthesis-failed"
        }
    }
}

/** A piece of a text, and where in the text it starts. */
data class TextPart(val offset: Int, val text: String)

/** Cuts `text` into pieces of at most `limit` characters, the most the engine takes at once:
 *  after a sentence where one ends in the second half of the piece, else after a space. */
fun textParts(text: String, limit: Int): List<TextPart> {
    val parts = mutableListOf<TextPart>()
    var start = 0
    while (text.length - start > limit) {
        val piece = text.substring(start, start + limit)
        val sentence = piece.indexOfLast { it in ".!?\n" }.takeIf { it >= limit / 2 }
        val space = piece.indexOfLast { it.isWhitespace() }.takeIf { it > 0 }
        // With neither, not in the middle of a surrogate pair.
        val cut = (sentence ?: space)?.plus(1) ?: if (piece.last().isHighSurrogate()) limit - 1 else limit
        parts.add(TextPart(start, piece.substring(0, cut)))
        start += cut
    }
    parts.add(TextPart(start, text.substring(start)))
    return parts
}
