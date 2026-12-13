package com.gepsoft.tinker

import android.provider.Settings
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.size
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.runtime.withFrameMillis
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.BlendMode
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.CompositingStrategy
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import kotlin.math.PI
import kotlin.math.cos
import kotlin.math.min
import kotlin.math.sin

// The desktop's thinking animation (ui/fire.js): a swirl of thin, glowing light trails, like a
// long-exposure photo of a spun sparkler, in the theme's two fire colours. Shown while pictures a
// person added are made fit to store.

/** The fire's two colours: the theme's `--fire` and `--fire-2` (themes.json's `fire`). */
@Immutable
data class FireColors(val base: Color, val hot: Color) {
    companion object {
        /** The desktop's own (ui/css/base.css), for a theme without them. */
        fun default(dark: Boolean) =
            if (dark) FireColors(Color(0xFFFF7A3D), Color(0xFFFFC07A)) else FireColors(Color(0xFFD9532B), Color(0xFFF5A65B))
    }
}

val LocalFireColors = staticCompositionLocalOf { FireColors.default(false) }

/** One light trail; the same 56 every time, as fire.js makes them. */
private class Strand(
    val r: Float, val squash: Float, val tilt: Float, val speed: Float, val start: Float, val span: Float,
    val amp: Float, val k: Int, val phase: Float, val drift: Float, val width: Float, val mix: Float, val alpha: Float,
)

private val strands: List<Strand> = run {
    var seed = 7L
    fun rnd(): Float {
        seed = (seed * 16807L) % 2147483647L
        return (seed / 2147483647.0).toFloat()
    }
    fun between(a: Float, b: Float) = a + (b - a) * rnd()
    List(56) {
        val r = between(0.38f, 0.92f)
        val squash = between(0.8f, 1f)
        val tilt = between(0f, PI.toFloat())
        val speed = between(0.12f, 0.55f).let { s -> if (rnd() < 0.8f) s else -s }
        val start = between(0f, 2 * PI.toFloat())
        val span = between(1.4f, 2.2f) * PI.toFloat()
        val amp = between(0.02f, 0.13f)
        val k = 2 + (rnd() * 3).toInt()
        Strand(r, squash, tilt, speed, start, span, amp, k, between(0f, 2 * PI.toFloat()), between(0.2f, 0.8f),
            between(0.5f, 1.5f), rnd(), between(0.3f, 0.95f))
    }
}

/** The swirl, `size` across. Still (drawn once) when the system's animations are off. */
@Composable
fun Fire(modifier: Modifier = Modifier, size: Dp = 200.dp) {
    val colors = LocalFireColors.current
    val context = LocalContext.current
    val still = remember {
        Settings.Global.getFloat(context.contentResolver, Settings.Global.ANIMATOR_DURATION_SCALE, 1f) == 0f
    }
    var time by remember { mutableFloatStateOf(0.6f) }
    if (!still) {
        LaunchedEffect(Unit) {
            val t0 = withFrameMillis { it }
            while (true) withFrameMillis { time = (it - t0) / 1000f }
        }
    }
    // Its own layer, so the strands add up with each other (fire.js's "lighter") and not with the screen beneath.
    Canvas(modifier.size(size).graphicsLayer(compositingStrategy = CompositingStrategy.Offscreen)) { drawFire(time, colors) }
}

/** The fire over what is beneath, faded behind it, with `label` under it ("Processing image…").
 *  What is beneath takes no taps meanwhile, so nothing moves under the work; a tap goes to `onTap`
 *  instead, when there is one (lifting the veil over an app while the model works). */
@Composable
fun FireVeil(label: String?, modifier: Modifier = Modifier, onTap: (() -> Unit)? = null) {
    Box(
        modifier.fillMaxSize().background(MaterialTheme.colorScheme.background.copy(alpha = 0.62f))
            .pointerInput(onTap) {
                awaitPointerEventScope {
                    while (true) {
                        val event = awaitPointerEvent()
                        event.changes.forEach { it.consume() }
                        if (onTap != null && event.changes.any { !it.pressed && it.previousPressed }) onTap()
                    }
                }
            },
        contentAlignment = Alignment.Center,
    ) {
        Column(horizontalAlignment = Alignment.CenterHorizontally) {
            Fire(size = 180.dp)
            if (label != null) {
                Spacer(Modifier.height(12.dp))
                Text(label, color = MaterialTheme.colorScheme.onSurfaceVariant)
            }
        }
    }
}

private fun mix(colors: FireColors, m: Float, a: Float) = Color(
    red = colors.base.red + (colors.hot.red - colors.base.red) * m,
    green = colors.base.green + (colors.hot.green - colors.base.green) * m,
    blue = colors.base.blue + (colors.hot.blue - colors.base.blue) * m,
    alpha = a.coerceIn(0f, 1f),
)

private fun DrawScope.drawFire(t: Float, colors: FireColors) {
    // fire.js draws on 440 × 440; here the same, scaled to the canvas.
    val scale = min(size.width, size.height) / 440f
    val half = 220f * scale
    val center = Offset(size.width / 2, size.height / 2)
    // A slow heartbeat, 0..1: the swirl breathes in size, brightness and glow.
    val pulse = 0.5f + 0.5f * sin(t * 2.6f)
    // The haze under the strands swells with the pulse.
    val outer = half * (0.9f + 0.08f * pulse)
    val inner = (half * 0.3f / outer).coerceIn(0f, 1f)
    drawCircle(
        Brush.radialGradient(
            0f to Color.Transparent,
            inner to Color.Transparent,
            inner + (1 - inner) * 0.6f to colors.base.copy(alpha = 0.08f + 0.14f * pulse),
            1f to Color.Transparent,
            center = center, radius = outer,
        ),
        radius = outer, center = center,
    )
    val glow = 1 + 0.6f * pulse
    for (s in strands) strand(s, t, half * 0.9f, center, scale, pulse, glow, colors)
}

private fun DrawScope.strand(
    s: Strand, t: Float, half: Float, center: Offset, scale: Float, pulse: Float, glow: Float, colors: FireColors,
) {
    val chunks = 4
    val per = 18
    val cosT = cos(s.tilt)
    val sinT = sin(s.tilt)
    val head = s.start + s.speed * t
    for (c in 0 until chunks) {
        val path = Path()
        for (j in 0..per) {
            val f = (c * per + j).toFloat() / (chunks * per)
            val a = head - s.span * f // the trail fades behind its head
            val r = s.r * (1 + 0.04f * pulse) * (1 + s.amp * sin(s.k * a + s.phase + t * s.drift))
            val x = cos(a) * r * half
            val y = sin(a) * r * s.squash * half
            val px = center.x + x * cosT - y * sinT
            val py = center.y + x * sinT + y * cosT
            if (j == 0) path.moveTo(px, py) else path.lineTo(px, py)
        }
        val fade = 1 - c.toFloat() / chunks
        val alpha = s.alpha * fade * fade * (0.8f + 0.2f * pulse)
        val width = s.width * (0.6f + 0.4f * fade) * (1 + 0.25f * pulse) * scale
        // The glow fire.js gets from a canvas shadow: a wide faint stroke under the thin bright one.
        drawPath(path, mix(colors, s.mix, alpha * 0.22f), style = Stroke(width * 4 * glow, cap = StrokeCap.Round), blendMode = BlendMode.Plus)
        drawPath(path, mix(colors, s.mix, alpha), style = Stroke(width.coerceAtLeast(0.6f), cap = StrokeCap.Round), blendMode = BlendMode.Plus)
    }
}
