package com.gepsoft.tinker

import org.junit.Assert.assertEquals
import org.junit.Test

class VersionLineageTest {
    private fun v(n: Int, kind: String, request: String, from: Int? = null) =
        VersionSummary(n, n, kind, request, "App", 0, 0, "", n.toLong(), false, from)

    // v4 went back to v2, so v3 was left behind; v5 and v6 are two tries of one request;
    // v7 was deleted.
    private val history = listOf(
        v(8, "refined", "D"), v(6, "refined", "C"), v(5, "refined", "C"),
        v(4, "restored", "A", from = 2), v(3, "refined", "B"), v(2, "refined", "A"), v(1, "created", "start"),
    )

    @Test fun aRestoreHoldsWhatItCopiesAndSkipsWhatWasLeftBehind() {
        assertEquals(setOf(8, 6, 5, 2, 1), VersionLineage.changesIn(history, 8))
    }

    @Test fun goingBackListsWhatIsLostAndWhatComesBack() {
        val (loses, regains) = VersionLineage.plan(history, current = 8, target = 3)
        assertEquals(listOf("D" to 1, "C" to 2), loses.map { it.request to it.count })
        assertEquals(listOf("B"), regains.map { it.request })
    }

    @Test fun theSameChangesLoseNothing() {
        val (loses, regains) = VersionLineage.plan(history, current = 4, target = 2)
        assertEquals(emptyList<VersionLineage.Change>(), loses)
        assertEquals(emptyList<VersionLineage.Change>(), regains)
    }
}
