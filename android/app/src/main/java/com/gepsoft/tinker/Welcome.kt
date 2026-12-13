package com.gepsoft.tinker

import android.content.Context
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp

/**
 * The welcome tour (Welcome.swift; the desktop's /welcome, ui/js/onboarding.js):
 * sample apps made earlier and shipped with Tinker (src-tauri/samples, copied into
 * the assets), which open on an empty stage even before a model is set up.
 */
data class Sample(
    val id: String,
    val icon: String,
    val title: String,
    /** What the chip says. */
    val chip: String,
    /** The request it answers, as if typed. */
    val prompt: String,
    /** A change worth asking for next. */
    val refine: String,
) {
    fun html(context: Context): String? =
        runCatching { context.assets.open("samples/$id.html").use { it.readBytes().decodeToString() } }.getOrNull()

    companion object {
        val all = listOf(
            Sample("fireworks", "🎆", "Fireworks", "Fireworks over a city", "fireworks over a city at night", "make the fireworks heart-shaped"),
            Sample("cat-catch", "🐟", "Cat Catch", "A cat-and-fish game", "a game where a cat catches falling fish", "add a power-up that slows time"),
            Sample("loan", "📈", "Loan Calculator", "Loan calculator", "a loan calculator with a chart", "add extra monthly payments"),
            Sample("split", "🧾", "Dinner Bill Splitter", "Split a dinner bill", "a dinner bill splitter with tip", "add a button to round up the tip"),
        )
    }
}

/** The samples as chips under the wordmark on an empty stage. */
@OptIn(ExperimentalLayoutApi::class)
@Composable
fun SampleChips(model: AppModel, session: StageSession, modifier: Modifier = Modifier) {
    Column(modifier, horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(12.dp)) {
        Text(tr("See what it makes:"), style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
        FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp, Alignment.CenterHorizontally), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            // The animated tutorial (Tutorial.kt), the desktop's "How it works" chip.
            WelcomeChip("🎓 ${tr("How it works")}") { Onboarding.tutorial = true }
            for (s in Sample.all) WelcomeChip("${s.icon} ${tr(s.chip)}") { session.openSample(s) }
        }
        TextButton(onClick = { model.welcome(done = true) }) {
            Text(tr("Skip intro"), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
        }
    }
}

/** One chip of the tour; the tutorial's mock of this screen shows the same ones. */
@Composable
internal fun WelcomeChip(text: String, onClick: () -> Unit) {
    Surface(onClick = onClick, shape = RoundedCornerShape(50), tonalElevation = 2.dp, shadowElevation = 1.dp) {
        Text(text, Modifier.padding(horizontal = 14.dp, vertical = 9.dp), style = MaterialTheme.typography.bodyMedium)
    }
}
