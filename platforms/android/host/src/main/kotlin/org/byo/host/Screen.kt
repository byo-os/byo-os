package org.byo.host

import androidx.activity.compose.PredictiveBackHandler
import androidx.compose.animation.core.Animatable
import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.widthIn
import androidx.compose.material3.BottomSheetDefaults
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.focus.focusTarget
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.paneTitle
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.LayoutDirection
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.CancellationException
import org.byo.host.drawing.RootView
import org.byo.host.engine.Four
import org.byo.host.engine.Frame
import org.byo.host.engine.Input
import org.byo.host.engine.Item
import org.byo.host.engine.NodeID
import org.byo.host.engine.Session
import org.byo.host.engine.Typing
import org.byo.host.engine.WindowState
import org.byo.host.input.LastPlace
import org.byo.host.input.Typed
import org.byo.host.input.fingers
import org.byo.host.input.showKeyboard
import org.byo.host.input.typing
import org.byo.host.system.HostTheme
import org.byo.host.system.Picked
import org.byo.host.widgets.DialogView
import org.byo.host.widgets.Dialogs
import org.byo.host.widgets.MenuView
import org.byo.host.widgets.Menus
import kotlin.math.max
import kotlin.math.min
import kotlin.math.roundToInt

/** A window of the engine. The first one is all there is, and others come on top of it. */
internal class Pane(val item: Item, state: WindowState) {
    val id get() = item.id
    var state by mutableStateOf(state)

    /** It is only there until it has moved away. */
    var isLeaving by mutableStateOf(false)
    val last = LastPlace()

    /** A dialog about another one. All others are as large as the screen. */
    val isSheet get() = state.parent != null && state.isModal
}

/** What is on the screen. It stays if the activity is made again. */
internal class Screen(private val session: Session, picked: Picked? = null) {
    /** In the order in which they have come, so each is on top of those before it */
    val panes = mutableStateListOf<Pane>()
    val menus = Menus(session)
    val dialogs = Dialogs(session, picked)
    var typing by mutableStateOf<Typing?>(null)
        private set

    /** What we draw is dark. The app can have another opinion on that than the system. */
    var isDark by mutableStateOf<Boolean?>(null)
        private set

    /** People use the app now. */
    var isActive = false
        set(value) {
            field = value
            tellFocus()
        }
    private var focused: NodeID? = null
    val front get() = panes.lastOrNull { !it.isLeaving }

    fun take(frame: Frame) {
        frame.isDark?.let { isDark = it }
        for (state in frame.windows) {
            val pane = panes.firstOrNull { it.id == state.id && !it.isLeaving }
            if (pane != null) pane.state = state else panes += Pane(session.item(state.id), state)
        }
        for (id in frame.closed) {
            dialogs.windowCloses(id)
            panes.firstOrNull { it.id == id }?.isLeaving = true
        }
        menus.take(frame.menus, frame.menusGone)
        dialogs.take(frame.dialogs, frame.dialogsGone)
        frame.typing?.let { typing = it }
        for (left in frame.keys) if (left.isPlain) session.focused?.onKey?.invoke(left.key)
        tellFocus()
    }

    private fun tellFocus() {
        // While there is a question, the keyboard is for that.
        val new = if (isActive && dialogs.front == null) front?.id else null
        if (new == focused) return
        focused?.let { old -> if (panes.any { it.id == old && !it.isLeaving }) session.send(Input.focus(old, false)) }
        focused = new
        if (new != null) session.send(Input.focus(new, true))
    }

    /** There is something in the app to go back to. */
    val canGoBack get() = (front?.let { it !== panes.first() } ?: false) || session.wayBack != null

    fun goBack() {
        val front = front ?: return
        val bar = session.wayBack
        if (bar != null && (bar.root === front.item || front === panes.first())) {
            session.send(Input.widget(bar.id, "back"))
        } else {
            session.send(Input.close(front.id))
        }
    }
}

@Composable
internal fun ScreenView(screen: Screen, session: Session, isSystemDark: Boolean, typed: Typed) {
    HostTheme(screen.isDark ?: isSystemDark, session.symbols) {
        val focus = remember { FocusRequester() }
        // How far someone has swiped to go back
        var back by remember { mutableFloatStateOf(0f) }
        PredictiveBackHandler(screen.canGoBack) { progress ->
            try {
                progress.collect { back = it.progress }
                screen.goBack()
            } catch (e: CancellationException) {
                throw e
            } finally {
                back = 0f
            }
        }
        val root = Modifier.fillMaxSize().background(MaterialTheme.colorScheme.surface)
            .focusRequester(focus).focusTarget().typing(screen.typing, typed)
        Box(root) {
            for (pane in screen.panes) {
                key(pane.id) {
                    val isFront = pane === screen.front && pane !== screen.panes.first()
                    PaneView(pane, screen, session) { if (isFront) back else 0f }
                }
            }
        }
        DialogView(screen.dialogs)
        // Keys and what is typed only come to what has the focus.
        LaunchedEffect(Unit) { focus.requestFocus() }
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun PaneView(pane: Pane, screen: Screen, session: Session, back: () -> Float) {
    val isFirst = pane === screen.panes.first()
    // 0 is where it belongs, and 1 not there
    val away = remember { Animatable(if (isFirst) 0f else 1f) }
    val motion = MaterialTheme.motionScheme
    LaunchedEffect(pane.isLeaving) {
        if (!pane.isLeaving) {
            away.animateTo(0f, motion.defaultSpatialSpec())
        } else {
            if (!isFirst) away.animateTo(1f, motion.fastEffectsSpec())
            screen.panes -= pane
        }
    }
    if (!pane.isSheet) {
        val move = Modifier.graphicsLayer {
            val gone = away.value.coerceIn(0f, 1f)
            alpha = 1 - gone
            val size = (1 - 0.1f * back()) * (1 - 0.05f * gone)
            scaleX = size
            scaleY = size
        }
        Content(pane, screen, session, move.fillMaxSize())
        return
    }
    BoxWithConstraints(Modifier.fillMaxSize()) {
        Box(
            Modifier.fillMaxSize().graphicsLayer { alpha = (1 - away.value).coerceIn(0f, 1f) }
                .background(BottomSheetDefaults.ScrimColor)
                // The app decides whether it goes.
                .pointerInput(pane) { detectTapGestures { session.send(Input.close(pane.id)) } }
                .clearAndSetSemantics {},
        )
        val density = LocalDensity.current
        val insets = WindowInsets.safeDrawing
        val top = with(density) { insets.getTop(this).toDp() }
        val bottom = with(density) { insets.getBottom(this).toDp() }
        // Also with a keyboard below it, all of it can be seen if there is enough space.
        val height = min(pane.state.height + bottom.value, maxHeight.value - top.value - GAP).dp
        Content(
            pane, screen, session,
            Modifier.align(Alignment.BottomCenter)
                .graphicsLayer { translationY = size.height * max(0f, away.value + 0.1f * back()) }
                .widthIn(max = BottomSheetDefaults.SheetMaxWidth).fillMaxWidth().height(height)
                .clip(BottomSheetDefaults.ExpandedShape)
                .background(BottomSheetDefaults.ContainerColor),
        )
    }
}

/** What one sees of the window below a sheet, at least */
private const val GAP = 24f

@Composable
private fun Content(pane: Pane, screen: Screen, session: Session, modifier: Modifier) {
    val view = LocalView.current
    val density = LocalDensity.current
    val insets = WindowInsets.safeDrawing
    var size by remember { mutableStateOf(IntSize.Zero) }
    LaunchedEffect(size, density) {
        if (size.width == 0 || size.height == 0 || pane.isLeaving) return@LaunchedEffect
        val scale = density.density
        session.send(Input.resize(pane.id, size.width / scale, size.height / scale, scale))
    }
    LaunchedEffect(insets, density) {
        snapshotFlow { covered(pane, session, insets, density) }.collect {
            if (!pane.isLeaving) session.send(Input.covered(pane.id, it.toFloatArray()))
        }
    }
    val onTap = { x: Float, y: Float ->
        val typing = screen.typing?.takeIf { it.isOn }
        val (left, top, width, height) = typing?.node?.let(session::find)?.place ?: Nowhere
        if (x - left in 0f..width && y - top in 0f..height) showKeyboard(view)
    }
    val title = pane.state.title
    val spoken = if (pane.isSheet) Modifier.semantics { paneTitle = title } else Modifier
    Box(modifier.onSizeChanged { size = it }.then(spoken).fingers(pane.item, session, pane.last, onTap)) {
        RootView(pane.item, session.assets, Modifier.fillMaxSize())
        MenuView(screen.menus, pane.id) { pane.last.x to pane.last.y }
    }
}

private val Nowhere = Four(-1f, -1f, 0f, 0f)

/** The bars of the system, the keyboard and the tabs at the bottom: at the top, right, bottom and left */
private fun covered(pane: Pane, session: Session, insets: WindowInsets, density: Density): List<Float> {
    fun units(pixels: Int) = (pixels / density.density * 100).roundToInt() / 100f
    val bar = session.widgets("tab-bar").filter { it.root === pane.item && it.rect.d > 0 }
        .maxOfOrNull { pane.item.rect.d - it.place.b } ?: 0f
    val bottom = max(units(insets.getBottom(density)), bar)
    if (pane.isSheet) return listOf(0f, 0f, bottom, 0f)
    return listOf(
        units(insets.getTop(density)), units(insets.getRight(density, LayoutDirection.Ltr)), bottom,
        units(insets.getLeft(density, LayoutDirection.Ltr)),
    )
}
