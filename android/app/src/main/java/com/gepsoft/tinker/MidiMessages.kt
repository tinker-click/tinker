package com.gepsoft.tinker

/**
 * The pure part of MIDI (docs/midi-protocol.md): validating what a page sends, and cutting
 * what a device delivers into whole messages. No Android types, so it has JVM unit tests.
 */
object MidiMessages {
    const val MAX_SIZE = 64 * 1024

    /** How long the message that starts with `status` is, or null when it is not one `midi_send` takes
     *  (a sysex message has no fixed length; 0xF4, 0xF5 and 0xF7 are not messages by themselves). */
    fun length(status: Int): Int? = when (status) {
        in 0x80..0xBF, in 0xE0..0xEF, 0xF2 -> 3
        in 0xC0..0xDF, 0xF1, 0xF3 -> 2
        0xF6, in 0xF8..0xFF -> 1
        else -> null
    }

    fun isSysex(data: ByteArray) = data.isNotEmpty() && data[0] == 0xF0.toByte()

    /** Why a page's message is refused, or null when it is a single whole message the host may send.
     *  `bytes` are the page's ints, not yet checked. */
    fun problem(bytes: List<Any?>, sysexAllowed: Boolean): String? {
        if (bytes.isEmpty()) return "The message is empty."
        if (bytes.size > MAX_SIZE) return "The message is too long."
        val data = IntArray(bytes.size)
        for ((i, b) in bytes.withIndex()) {
            val n = b as? Number ?: return "Each byte must be a number from 0 to 255."
            val v = n.toInt()
            if (v.toDouble() != n.toDouble() || v !in 0..255) return "Each byte must be a whole number from 0 to 255."
            data[i] = v
        }
        val status = data[0]
        if (status < 0x80) return "The first byte must be a status byte (running status is not accepted)."
        if (status == 0xF0) {
            if (!sysexAllowed) return "System exclusive was not allowed."
            if (data.size < 2 || data.last() != 0xF7) return "A system exclusive message must end with 0xF7."
            if ((1 until data.size - 1).any { data[it] >= 0x80 }) return "A system exclusive message has only data bytes between 0xF0 and 0xF7."
            return null
        }
        val expected = length(status) ?: return "0x${status.toString(16).uppercase()} does not start a message."
        if (data.size != expected) return "That status takes $expected byte${if (expected == 1) "" else "s"} in all."
        if ((1 until data.size).any { data[it] >= 0x80 }) return "A data byte is 0 to 127."
        return null
    }

    fun toBytes(ints: List<Any?>): ByteArray = ByteArray(ints.size) { (ints[it] as Number).toInt().toByte() }
}

/**
 * Cuts the raw bytes of one input into whole messages. Android hands over buffers that
 * hold several messages, a piece of one, or data bytes in running status; a system
 * exclusive message may take several buffers, with real-time bytes in between. Each
 * message comes out with its status byte (running status is expanded). Used by one thread.
 */
class MidiSplitter(var sysexAllowed: Boolean = false) {
    private var running = 0
    private var message = ByteArray(3)
    private var have = 0
    private var need = 0
    private var sysex: java.io.ByteArrayOutputStream? = null
    /** Inside a sysex message that is dropped (not allowed, or too long) up to its 0xF7. */
    private var skipping = false

    fun reset() {
        running = 0; have = 0; need = 0; sysex = null; skipping = false
    }

    /** The messages completed by `count` bytes of `buf` from `offset`. */
    fun feed(buf: ByteArray, offset: Int, count: Int): List<ByteArray> {
        val out = ArrayList<ByteArray>(2)
        for (i in offset until offset + count) {
            val b = buf[i].toInt() and 0xFF
            if (b >= 0xF8) { out.add(byteArrayOf(b.toByte())); continue } // real time: anywhere, changes nothing
            if (b >= 0x80) {
                // A new status ends whatever was in progress (a sysex message only by 0xF7).
                val wasSysex = sysex != null || skipping
                if (b == 0xF7) {
                    sysex?.let { s -> s.write(b); out.add(s.toByteArray()) }
                    sysex = null; skipping = false; have = 0; need = 0
                    continue
                }
                sysex = null; skipping = false; have = 0; need = 0
                if (wasSysex) running = 0
                if (b == 0xF0) {
                    running = 0
                    if (sysexAllowed) sysex = java.io.ByteArrayOutputStream().also { it.write(b) } else skipping = true
                    continue
                }
                val n = MidiMessages.length(b) ?: continue // 0xF4, 0xF5: undefined
                running = if (b < 0xF0) b else 0 // system common cancels running status
                if (n == 1) { out.add(byteArrayOf(b.toByte())); continue }
                message[0] = b.toByte(); have = 1; need = n
                continue
            }
            // A data byte.
            val s = sysex
            if (s != null) {
                if (s.size() >= MidiMessages.MAX_SIZE) { sysex = null; skipping = true } else s.write(b)
                continue
            }
            if (skipping) continue
            if (need == 0) { // running status: the same status again
                if (running == 0) continue
                message[0] = running.toByte(); have = 1; need = MidiMessages.length(running)!!
            }
            message[have++] = b.toByte()
            if (have == need) {
                out.add(message.copyOf(need))
                have = 0; need = 0
            }
        }
        return out
    }
}
