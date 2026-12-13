package com.gepsoft.tinker

import android.annotation.SuppressLint
import android.content.Context
import android.webkit.WebView
import android.webkit.WebViewClient
import androidx.activity.compose.BackHandler
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.Crossfade
import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.VectorConverter
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.snap
import androidx.compose.animation.core.tween
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.scaleIn
import androidx.compose.animation.scaleOut
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.defaultMinSize
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.Send
import androidx.compose.material.icons.filled.Share
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.shadow
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.compositeOver
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.drawscope.scale
import androidx.compose.ui.graphics.drawscope.translate
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.layout.boundsInRoot
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.viewinterop.AndroidView
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import kotlin.math.max
import kotlin.math.min
import kotlin.math.roundToInt

private val TYPED_COLOR = Color(0xFFDC2626) // the demo text is red, so it is clear it is not the person typing
private val GAP_ABOVE = 26.dp // from a bubble above what it points at: its pointer, and a little air
private val GAP_BELOW = 34.dp // the same below, with room for the mouse pointer too
private val BUBBLE_MARGIN = 8.dp

private enum class TutorialTarget { Input, Send, Share, Chips, Card }
private enum class TutorialScene { Empty, Thinking, App, Chips }

/** What a bubble says, and where. `inside` lies over the target's foot with no pointer (the app it speaks of). */
private class Say(val text: String, val target: TutorialTarget, val below: Boolean = false, val inside: Boolean = false)

/**
 * The "How it works" chip of the welcome tour (Tutorial.swift, the desktop's ui/js/tutorial.js): a short animation on
 * a mock of the main screen, as on iOS. A pointer shows where to tap, the request types itself, a real app made earlier
 * appears (Solar System, src-tauri/samples), gets changed, and the Share button lights up. At the end it points at the
 * sample chips. Nothing here needs a model. A tap anywhere stops it. The bubbles are the desktop's (onboarding.css).
 */
@OptIn(ExperimentalLayoutApi::class)
@Composable
fun TutorialView(model: AppModel, done: () -> Unit) {
    BackHandler(onBack = done)
    val reduced = Motion.reduced
    val latestDone by rememberUpdatedState(done)
    val context = LocalContext.current
    val tokens = model.themes.current?.tokens(isSystemInDarkTheme()) ?: emptyMap()
    val pages by produceState<Pair<String, String>?>(null) {
        value = withContext(Dispatchers.IO) { tutorialPage(context, false, tokens) to tutorialPage(context, true, tokens) }
    }

    var typed by remember { mutableStateOf("") }
    var scene by remember { mutableStateOf(TutorialScene.Empty) }
    var demo by remember { mutableStateOf(false) }
    var smaller by remember { mutableStateOf(false) }
    var shareShown by remember { mutableStateOf(false) }
    var shared by remember { mutableStateOf(false) }
    var say by remember { mutableStateOf<Say?>(null) }
    var pointerOn by remember { mutableStateOf(false) }
    var taps by remember { mutableIntStateOf(0) }
    // In the root's coordinates, which are this screen's: it fills the window.
    val frames = remember { mutableStateMapOf<TutorialTarget, Rect>() }
    val pointerAt = remember { Animatable(Offset.Zero, Offset.VectorConverter) }
    val ripple = remember { Animatable(1f) }
    val sharePulse = remember { Animatable(1f) }

    LaunchedEffect(Unit) {
        suspend fun wait(ms: Long) = delay(if (reduced) min(ms, 600L) else ms)

        suspend fun point(target: TutorialTarget, bubble: Say? = null, tap: Boolean = false) {
            frames[target]?.let { r ->
                if (!pointerOn || reduced) pointerAt.snapTo(r.center)
                else launch { pointerAt.animateTo(r.center, tween(800)) }
                pointerOn = true
            }
            if (bubble != null) say = bubble
            wait(900)
            if (tap) {
                taps++
                launch {
                    ripple.snapTo(0f)
                    ripple.animateTo(1f, tween(500))
                }
                wait(350)
            }
        }

        suspend fun type(text: String, ms: Long) {
            typed = ""
            for (i in 1..text.length) {
                typed = text.take(i)
                if (!reduced) delay(ms)
            }
        }

        delay(400) // the layout settles, so the targets have frames

        // 1. Say what you want, in the message box.
        point(TutorialTarget.Input, Say(tr("Start here: tell Tinker.click what you want, in plain words"), TutorialTarget.Input))
        type(tr("Build me an accurate 3D model of the solar system"), 90)
        wait(600)

        // 2. Send it; the app is built.
        point(TutorialTarget.Send, Say(tr("Press send…"), TutorialTarget.Send), tap = true)
        typed = ""
        pointerOn = false
        say = null
        scene = TutorialScene.Thinking
        wait(1400)
        scene = TutorialScene.App
        say = Say(tr("And just like that, your app is ready!"), TutorialTarget.Card, inside = true)
        wait(2800)

        // 3. Ask for a change in the same box.
        point(TutorialTarget.Input, Say(tr("Want it different? Just ask again"), TutorialTarget.Input))
        type(tr("Make the application 20% smaller and zoom in on the Earth"), 55)
        wait(500)
        point(TutorialTarget.Send, tap = true)
        typed = ""
        pointerOn = false
        say = null
        demo = true
        smaller = true
        wait(5000) // the Earth turning up close

        // 4. Share it.
        shareShown = true
        if (!reduced) launch {
            repeat(3) {
                sharePulse.animateTo(1.15f, tween(500))
                sharePulse.animateTo(1f, tween(500))
            }
        }
        wait(250)
        point(TutorialTarget.Share, Say(tr("Love it? Share it with the world in one click"), TutorialTarget.Share), tap = true)
        shared = true
        wait(2600)

        // 5. Back on the first screen: where the ready-made apps are.
        pointerOn = false
        say = null
        shared = false
        shareShown = false
        smaller = false
        demo = false
        scene = TutorialScene.Chips
        wait(900)
        point(TutorialTarget.Chips, Say(tr("Tap one of these to see a ready-made app"), TutorialTarget.Chips, below = true))
        wait(3200)
        latestDone()
    }

    fun Modifier.target(t: TutorialTarget) = onGloballyPositioned { frames[t] = it.boundsInRoot() }

    Surface(Modifier.fillMaxSize(), color = MaterialTheme.colorScheme.background) {
        Box(Modifier.fillMaxSize()) {
            Column(
                Modifier.fillMaxSize().windowInsetsPadding(WindowInsets.safeDrawing).padding(16.dp),
                verticalArrangement = Arrangement.spacedBy(12.dp),
                horizontalAlignment = Alignment.CenterHorizontally,
            ) {
                Row(Modifier.fillMaxWidth().defaultMinSize(minHeight = 36.dp), verticalAlignment = Alignment.CenterVertically) {
                    Text(tr("Tap anywhere to stop"), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                    Spacer(Modifier.weight(1f))
                    AnimatedVisibility(shareShown, enter = Motion.enter(fadeIn() + scaleIn()), exit = Motion.exit(fadeOut() + scaleOut())) {
                        Row(
                            Modifier.target(TutorialTarget.Share)
                                .graphicsLayer { scaleX = sharePulse.value; scaleY = sharePulse.value }
                                .background(MaterialTheme.colorScheme.primary, RoundedCornerShape(50))
                                .padding(horizontal = 14.dp, vertical = 8.dp),
                            horizontalArrangement = Arrangement.spacedBy(6.dp),
                            verticalAlignment = Alignment.CenterVertically,
                        ) {
                            Icon(Icons.Default.Share, contentDescription = null, Modifier.size(18.dp), tint = MaterialTheme.colorScheme.onPrimary)
                            Text(tr("Share"), style = MaterialTheme.typography.labelLarge, color = MaterialTheme.colorScheme.onPrimary)
                        }
                    }
                }

                Crossfade(scene, Modifier.weight(1f).fillMaxWidth(), animationSpec = if (reduced) snap() else tween(600), label = "tutorial") { shown ->
                    Box(Modifier.fillMaxSize(), Alignment.Center) {
                        when (shown) {
                            TutorialScene.Empty -> Wordmark(Modifier.height(56.dp))
                            TutorialScene.Thinking -> Column(horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(10.dp)) {
                                CircularProgressIndicator()
                                Text(tr("Thinking…"), style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
                            }
                            TutorialScene.App -> TutorialCard(
                                pages, demo, smaller, shared, reduced, gone = { latestDone() },
                                Modifier.fillMaxSize().target(TutorialTarget.Card),
                            )
                            TutorialScene.Chips -> Column(horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(14.dp)) {
                                Wordmark(Modifier.height(56.dp))
                                FlowRow(
                                    Modifier.widthIn(max = 720.dp).target(TutorialTarget.Chips),
                                    horizontalArrangement = Arrangement.spacedBy(8.dp, Alignment.CenterHorizontally),
                                    verticalArrangement = Arrangement.spacedBy(8.dp),
                                ) {
                                    for (s in Sample.all) WelcomeChip("${s.icon} ${tr(s.chip)}") { }
                                }
                            }
                        }
                    }
                }

                val pressed by animateFloatAsState(if (taps % 2 == 0) 1f else 0.88f, if (reduced) snap() else tween(200), label = "send")
                Row(
                    Modifier.widthIn(max = 720.dp).fillMaxWidth(),
                    horizontalArrangement = Arrangement.spacedBy(10.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Text(
                        typed.ifEmpty { " " },
                        Modifier.weight(1f).defaultMinSize(minHeight = 44.dp).target(TutorialTarget.Input)
                            .background(MaterialTheme.colorScheme.surfaceContainerHigh, RoundedCornerShape(22.dp))
                            .padding(horizontal = 14.dp, vertical = 10.dp),
                        color = TYPED_COLOR, maxLines = 3,
                    )
                    Box(
                        Modifier.size(44.dp).target(TutorialTarget.Send)
                            .graphicsLayer { scaleX = pressed; scaleY = pressed }
                            .background(MaterialTheme.colorScheme.primary, CircleShape),
                        Alignment.Center,
                    ) {
                        Icon(Icons.AutoMirrored.Filled.Send, contentDescription = null, Modifier.size(20.dp), tint = MaterialTheme.colorScheme.onPrimary)
                    }
                }
            }

            TutorialPointer(pointerOn, pointerAt.value, ripple.value)
            say?.let { s -> frames[s.target]?.let { r -> key(s) { TutorialBubble(s, r, reduced) } } }

            // A tap anywhere stops it; TalkBack gets a button for that.
            Box(
                Modifier.fillMaxSize().clickable(
                    remember { MutableInteractionSource() }, indication = null,
                    onClickLabel = tr("Tap anywhere to stop"), onClick = { latestDone() },
                ),
            )
        }
    }
}

/** The Solar System, as a card. "20% smaller" is a scale; the change itself is the app's own `#demo` state. */
@Composable
private fun TutorialCard(
    pages: Pair<String, String>?, demo: Boolean, smaller: Boolean, shared: Boolean, reduced: Boolean,
    gone: () -> Unit, modifier: Modifier,
) {
    val shape = RoundedCornerShape(16.dp)
    val scale by animateFloatAsState(if (smaller) 0.8f else 1f, if (reduced) snap() else tween(800), label = "smaller")
    val edge = if (shared) MaterialTheme.colorScheme.primary.copy(alpha = 0.5f) else MaterialTheme.colorScheme.outline.copy(alpha = 0.3f)
    Box(modifier) {
        Box(
            Modifier.fillMaxSize()
                .graphicsLayer { scaleX = scale; scaleY = scale }
                .shadow(16.dp, shape)
                .clip(shape)
                .border(if (shared) 4.dp else 1.dp, edge, shape),
        ) {
            if (pages != null) {
                Crossfade(demo, animationSpec = if (reduced) snap() else tween(800), label = "demo") { changed ->
                    TutorialApp(if (changed) pages.second else pages.first, gone)
                }
            }
        }
    }
}

/** The app itself, only to watch: on its own, without the bridge, like a page shared to the web. */
@SuppressLint("SetJavaScriptEnabled")
@Composable
private fun TutorialApp(html: String, gone: () -> Unit) {
    val latestGone by rememberUpdatedState(gone)
    AndroidView(
        modifier = Modifier.fillMaxSize(),
        factory = { ctx ->
            WebView(ctx).apply {
                setBackgroundColor(android.graphics.Color.BLACK)
                settings.javaScriptEnabled = true
                settings.blockNetworkLoads = true
                settings.allowFileAccess = false
                settings.allowContentAccess = false
                webViewClient = object : WebViewClient() {
                    override fun shouldOverrideUrlLoading(view: WebView, request: android.webkit.WebResourceRequest) = true

                    override fun onRenderProcessGone(view: WebView, detail: android.webkit.RenderProcessGoneDetail?): Boolean {
                        latestGone()
                        return true
                    }
                }
                loadDataWithBaseURL("https://widget.tenkts.invalid/", html, "text/html", "utf-8", null)
            }
        },
        onRelease = { it.destroy() },
    )
}

/** The pointer (the desktop's #tut-pointer), its point on what it shows, and the ripple of a tap. */
@Composable
private fun TutorialPointer(on: Boolean, at: Offset, ripple: Float) {
    val fill = MaterialTheme.colorScheme.onSurface
    val outline = MaterialTheme.colorScheme.surface
    val accent = MaterialTheme.colorScheme.primary
    val arrow = remember {
        Path().apply {
            moveTo(0f, 0f)
            relativeLineTo(14f, 8f)
            relativeLineTo(-6f, 2f)
            relativeLineTo(4f, 7f)
            relativeLineTo(-3f, 1.5f)
            relativeLineTo(-4f, -7f)
            relativeLineTo(-5f, 4f)
            close()
        }
    }
    if (!on) return
    Canvas(Modifier.fillMaxSize()) {
        translate(at.x, at.y) {
            if (ripple < 1f) {
                drawCircle(
                    accent.copy(alpha = 1f - ripple),
                    radius = 7.dp.toPx() * (0.5f + 2.7f * ripple),
                    center = Offset.Zero,
                    style = Stroke(2.dp.toPx()),
                )
            }
            val k = 28.dp.toPx() / 24f
            scale(k, k, pivot = Offset.Zero) {
                translate(0f, 3f / k) { drawPath(arrow, Color.Black.copy(alpha = 0.25f)) }
                drawPath(arrow, fill)
                drawPath(arrow, outline, style = Stroke(1.5f))
            }
        }
    }
}

/**
 * The desktop's bubble (#tut-bubble in ui/css/onboarding.css): above what it speaks of, or under it when there is no
 * room above, with a slanted pointer at it, its text in the weight of the chips. It rises into place as it appears.
 */
@Composable
private fun TutorialBubble(say: Say, target: Rect, reduced: Boolean) {
    val rise = remember { Animatable(if (reduced) 1f else 0f) }
    LaunchedEffect(Unit) { rise.animateTo(1f, tween(400)) }
    val shape = RoundedCornerShape(22.dp)
    val surface = MaterialTheme.colorScheme.surface
    val accent = MaterialTheme.colorScheme.primary
    val edge = accent.copy(alpha = 0.35f).compositeOver(MaterialTheme.colorScheme.outlineVariant)
    Layout(
        content = {
            Text(
                say.text,
                Modifier.semantics { liveRegion = LiveRegionMode.Polite }
                    .shadow(8.dp, shape, ambientColor = accent, spotColor = accent)
                    .background(surface, shape)
                    .border(1.dp, edge, shape)
                    .padding(horizontal = 19.dp, vertical = 12.dp),
                color = MaterialTheme.colorScheme.onSurface,
                style = MaterialTheme.typography.bodyMedium.copy(fontSize = 17.sp, lineHeight = 24.sp),
                textAlign = TextAlign.Center,
            )
            BubbleTail(down = true, edge, surface)
            BubbleTail(down = false, edge, surface)
        },
        modifier = Modifier.fillMaxSize().graphicsLayer {
            alpha = rise.value
            translationY = (1f - rise.value) * 8.dp.toPx()
        },
    ) { parts, constraints ->
        val margin = BUBBLE_MARGIN.roundToPx()
        val bubble = parts[0].measure(Constraints(maxWidth = min(384.dp.roundToPx(), constraints.maxWidth - 2 * margin)))
        val tailDown = parts[1].measure(Constraints())
        val tailUp = parts[2].measure(Constraints())
        layout(constraints.maxWidth, constraints.maxHeight) {
            val w = bubble.width
            val h = bubble.height
            val left = (target.center.x - w / 2f).roundToInt().coerceIn(margin, max(margin, constraints.maxWidth - w - margin))
            val above = target.top.roundToInt() - GAP_ABOVE.roundToPx() - h
            val under = target.bottom.roundToInt() + GAP_BELOW.roundToPx()
            val bottomLimit = constraints.maxHeight - h - margin
            val isUnder = !say.inside && (if (say.below) under <= bottomLimit || above < margin else above < margin)
            val top = when {
                say.inside -> target.bottom.roundToInt() - 16.dp.roundToPx() - h
                isUnder -> under
                else -> above
            }.coerceIn(margin, max(margin, bottomLimit))
            bubble.place(left, top)
            if (!say.inside) {
                val low = 22.dp.roundToPx()
                val tip = (target.center.x.roundToInt() - left).coerceIn(low, max(low, w - 46.dp.roundToPx()))
                val border = 1.dp.roundToPx()
                if (isUnder) tailUp.place(left + tip, top + border - tailUp.height)
                else tailDown.place(left + tip, top + h - border)
            }
        }
    }
}

/** The bubble's pointer: a slanted triangle with its point under its left edge. The second triangle, 1dp inside the
 *  first, is the fill: it leaves the outline and covers the bubble's border where they join. */
@Composable
private fun BubbleTail(down: Boolean, edge: Color, fill: Color) {
    Canvas(Modifier.size(24.dp, 20.dp)) {
        val u = 1.dp.toPx()
        fun triangle(left: Float, right: Float, span: Float) = Path().apply {
            val join = if (down) 0f else 20f * u
            val point = if (down) span * u else (20f - span) * u
            moveTo(left * u, join)
            lineTo(right * u, join)
            lineTo(left * u, point)
            close()
        }
        drawPath(triangle(0f, 24f, 20f), edge)
        drawPath(triangle(1f, 22.44f, 17.86f), fill)
    }
}

/** The Solar System as shipped, with its three.js inline (it works offline), in this theme and, for `demo`, already
 *  changed ("zoom in on the Earth": the app reads `#demo` from the address). */
private fun tutorialPage(context: Context, demo: Boolean, tokens: Map<String, String>): String {
    fun asset(path: String) = runCatching { context.assets.open(path).use { it.readBytes().decodeToString() } }.getOrNull()
    val sample = asset("samples/solar-system.html") ?: return "<body></body>"
    var html = Runtime.standalone(context, sample)
    val theme = tokens.entries.joinToString("") { (name, value) -> "$name:$value;" }
    if (theme.isNotEmpty()) html = html.replaceFirst("</head>", "<style>:root{$theme}</style></head>")
    asset("runtime/three.min.js")?.let { three ->
        html = html.replace("<script src=\"https://cdnjs.cloudflare.com/ajax/libs/three.js/r128/three.min.js\"></script>", "<script>$three</script>")
    }
    if (demo) html = html.replace("location.hash===\"#demo\"", "true")
    return html
}
