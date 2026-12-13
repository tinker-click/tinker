package com.gepsoft.tinker

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Test

class MidiMessagesTest {
    private fun bytes(vararg v: Int) = ByteArray(v.size) { v[it].toByte() }
    private fun split(s: MidiSplitter, vararg v: Int) = s.feed(bytes(*v), 0, v.size).map { m -> m.map { it.toInt() and 0xFF } }

    @Test fun validNotesPass() {
        assertNull(MidiMessages.problem(listOf(0x90, 60, 100), false))
        assertNull(MidiMessages.problem(listOf(0xC0, 5), false))
        assertNull(MidiMessages.problem(listOf(0xF8), false))
        assertNull(MidiMessages.problem(listOf(0x90.toDouble(), 60, 100), false))
    }

    @Test fun badMessagesAreRefused() {
        assertNotNull(MidiMessages.problem(emptyList(), false))
        assertNotNull(MidiMessages.problem(listOf(60, 100), false)) // running status
        assertNotNull(MidiMessages.problem(listOf(0x90, 60), false)) // too short
        assertNotNull(MidiMessages.problem(listOf(0x90, 60, 100, 1), false)) // too long
        assertNotNull(MidiMessages.problem(listOf(0x90, 200, 100), false)) // not a data byte
        assertNotNull(MidiMessages.problem(listOf(0x90, 60, 256), false))
        assertNotNull(MidiMessages.problem(listOf(0x90, 60, -1), false))
        assertNotNull(MidiMessages.problem(listOf(0x90, 60.5, 1), false))
        assertNotNull(MidiMessages.problem(listOf(0x90, "60", 1), false))
        assertNotNull(MidiMessages.problem(listOf(0xF4), false))
        assertNotNull(MidiMessages.problem(listOf(0xF7), false))
    }

    @Test fun sysexNeedsPermissionAndFraming() {
        assertEquals("System exclusive was not allowed.", MidiMessages.problem(listOf(0xF0, 1, 2, 0xF7), false))
        assertNull(MidiMessages.problem(listOf(0xF0, 1, 2, 0xF7), true))
        assertNotNull(MidiMessages.problem(listOf(0xF0, 1, 2), true)) // no end
        assertNotNull(MidiMessages.problem(listOf(0xF0, 0x90, 2, 0xF7), true))
    }

    @Test fun sizeLimit() {
        val big = listOf(0xF0) + List(MidiMessages.MAX_SIZE - 1) { 1 } + listOf(0xF7)
        assertNotNull(MidiMessages.problem(big, true))
        val ok = listOf(0xF0) + List(MidiMessages.MAX_SIZE - 2) { 1 } + listOf(0xF7)
        assertNull(MidiMessages.problem(ok, true))
    }

    @Test fun severalMessagesInOneBuffer() {
        val s = MidiSplitter()
        assertEquals(listOf(listOf(0x90, 60, 100), listOf(0x80, 60, 0), listOf(0xC1, 7), listOf(0xFE)),
            split(s, 0x90, 60, 100, 0x80, 60, 0, 0xC1, 7, 0xFE))
    }

    @Test fun messageSplitAcrossBuffers() {
        val s = MidiSplitter()
        assertEquals(emptyList<List<Int>>(), split(s, 0x90, 60))
        assertEquals(listOf(listOf(0x90, 60, 100)), split(s, 100))
    }

    @Test fun runningStatusIsExpanded() {
        val s = MidiSplitter()
        assertEquals(listOf(listOf(0x90, 60, 100), listOf(0x90, 62, 90)), split(s, 0x90, 60, 100, 62, 90))
        // System common cancels it; data without a status is dropped.
        assertEquals(listOf(listOf(0xF6)), split(s, 0xF6, 1, 2))
    }

    @Test fun realTimeInsideAMessage() {
        val s = MidiSplitter()
        assertEquals(listOf(listOf(0xF8), listOf(0x90, 60, 100)), split(s, 0x90, 60, 0xF8, 100))
    }

    @Test fun sysexAcrossBuffersWithRealTime() {
        val s = MidiSplitter(sysexAllowed = true)
        assertEquals(emptyList<List<Int>>(), split(s, 0xF0, 1, 2))
        assertEquals(listOf(listOf(0xF8)), split(s, 0xF8, 3))
        assertEquals(listOf(listOf(0xF0, 1, 2, 3, 4, 0xF7), listOf(0x90, 1, 1)), split(s, 4, 0xF7, 0x90, 1, 1))
    }

    @Test fun sysexIsDroppedWhenNotAllowed() {
        val s = MidiSplitter(sysexAllowed = false)
        assertEquals(listOf(listOf(0x90, 60, 100)), split(s, 0xF0, 1, 2, 0xF7, 0x90, 60, 100))
        assertEquals(emptyList<List<Int>>(), split(s, 0xF0, 1))
        assertEquals(listOf(listOf(0xF8), listOf(0x80, 1, 2)), split(s, 0xF8, 3, 0xF7, 0x80, 1, 2))
    }

    @Test fun anInterruptedSysexIsDiscarded() {
        val s = MidiSplitter(sysexAllowed = true)
        assertEquals(listOf(listOf(0x90, 1, 2)), split(s, 0xF0, 1, 2, 0x90, 1, 2))
    }

    @Test fun anOversizedSysexIsDropped() {
        val s = MidiSplitter(sysexAllowed = true)
        val big = IntArray(MidiMessages.MAX_SIZE + 10) { 1 }
        assertEquals(emptyList<List<Int>>(), split(s, 0xF0, *big, 0xF7))
        assertEquals(listOf(listOf(0xF0, 5, 0xF7)), split(s, 0xF0, 5, 0xF7))
    }

    @Test fun respectsOffset() {
        val s = MidiSplitter()
        val buf = bytes(0, 0, 0x90, 60, 100, 9)
        assertEquals(1, s.feed(buf, 2, 3).size)
    }
}
