package com.gepsoft.tinker

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class RangeReplyTest {
    private val size = 200L

    @Test fun rangeHeaderOnlyWhenResuming() {
        assertNull(RangeReply.header(0))
        assertEquals("bytes=100-", RangeReply.header(100))
    }

    @Test fun contentRangeIsParsed() {
        assertEquals(100L to 200L, RangeReply.parse("bytes 100-199/200"))
        assertEquals(100L to null, RangeReply.parse("bytes 100-199/*"))
        assertNull(RangeReply.parse("bytes */200"))
        assertNull(RangeReply.parse(null))
    }

    @Test fun partialReplyFromWhereWeAskedAppends() {
        assertEquals(RangeReply.Plan.Append, RangeReply.plan(size, 100, 206, "bytes 100-199/200"))
        assertEquals(RangeReply.Plan.Append, RangeReply.plan(size, 100, 206, "bytes 100-199/*"))
    }

    @Test fun partialReplyFromElsewhereOrOfAnotherFileStartsOver() {
        assertEquals(RangeReply.Plan.Restart, RangeReply.plan(size, 100, 206, "bytes 50-199/200"))
        assertEquals(RangeReply.Plan.Restart, RangeReply.plan(size, 100, 206, "bytes 100-299/300"))
        assertEquals(RangeReply.Plan.Restart, RangeReply.plan(size, 100, 206, null))
    }

    @Test fun wholeReplyReplacesTheKeptFile() {
        assertEquals(RangeReply.Plan.Fresh, RangeReply.plan(size, 100, 200, null))
        assertEquals(RangeReply.Plan.Fresh, RangeReply.plan(size, 0, 200, null))
        assertEquals(RangeReply.Plan.Fresh, RangeReply.plan(size, 0, 206, "bytes 0-199/200"))
    }

    @Test fun unsatisfiableRange() {
        assertEquals(RangeReply.Plan.Complete, RangeReply.plan(size, 200, 416, null))
        assertEquals(RangeReply.Plan.Restart, RangeReply.plan(size, 150, 416, null))
        // a model the person added, of no known size, with nothing kept yet
        assertEquals(RangeReply.Plan.Restart, RangeReply.plan(0, 0, 416, null))
        assertEquals(RangeReply.Plan.Fresh, RangeReply.plan(0, 0, 200, null))
    }

    @Test fun otherAnswersFail() {
        assertEquals(RangeReply.Plan.Failed, RangeReply.plan(size, 0, 404, null))
        assertEquals(RangeReply.Plan.Failed, RangeReply.plan(size, 100, 503, null))
    }
}
