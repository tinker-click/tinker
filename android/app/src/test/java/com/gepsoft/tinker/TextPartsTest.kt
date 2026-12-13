package com.gepsoft.tinker

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class TextPartsTest {
    private fun rejoin(parts: List<TextPart>) = parts.joinToString("") { it.text }

    @Test fun shortTextIsOnePiece() {
        assertEquals(listOf(TextPart(0, "Hello there.")), textParts("Hello there.", 100))
    }

    @Test fun cutsAfterASentence() {
        val parts = textParts("One two three. Four five six seven.", 20)
        assertEquals("One two three.", parts[0].text)
        assertEquals(14, parts[1].offset)
    }

    @Test fun cutsAfterASpaceWhenNoSentenceEndsLateEnough() {
        val parts = textParts("Hi. aaaa bbbb cccc dddd eeee", 12)
        assertEquals("Hi. aaaa ", parts[0].text)
    }

    @Test fun piecesFitAndLoseNothing() {
        val text = "Lorem ipsum dolor sit amet. ".repeat(500)
        val parts = textParts(text, 3999)
        assertTrue(parts.all { it.text.length <= 3999 })
        assertEquals(text, rejoin(parts))
        parts.forEach { assertEquals(it.text, text.substring(it.offset, it.offset + it.text.length)) }
    }

    @Test fun aLongWordIsCutButNotAPair() {
        val text = "a".repeat(9) + "😀" + "b".repeat(9)
        val parts = textParts(text, 10)
        assertEquals("a".repeat(9), parts[0].text)
        assertEquals(text, rejoin(parts))
    }
}
