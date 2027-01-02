package org.byo.host.engine

import android.os.Handler
import android.os.Looper
import android.util.Log
import android.view.Choreographer
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshots.Snapshot
import org.byo.host.playing.NowPlaying
import org.byo.host.playing.Players
import org.byo.host.system.Symbols
import org.byo.host.system.Tasks
import org.byo.host.widgets.ICON
import org.byo.host.widgets.missingIcon

/** What the engine is for this process. Tests have another one. */
internal interface Engine {
    /** The next frame, or nothing if it is broken */
    fun update(): String?

    fun send(input: Input)

    /** In how many milliseconds it needs an update by itself, or -1 */
    fun next(): Long
}

internal object RealEngine : Engine {
    override fun update() = Native.update()?.decodeToString()

    override fun send(input: Input) {
        if (!Native.input(input.bytes)) Log.w(TAG, "the engine doesn't take $input")
    }

    override fun next() = Native.next()
}

/** Has the engine and all elements, and says when there is an update. All of it is on the main thread. */
internal class Session(private val engine: Engine, val symbols: Symbols) {
    val assets = Assets()

    /** What plays, if anything can here */
    var players: Players? = null
    var nowPlaying: NowPlaying? = null
    var tasks: Tasks? = null

    /** What is on the screen around the content. The screen sets it. */
    var onFrame: (Frame) -> Unit = {}

    /** Nothing comes from the engine any more. */
    var onBroken: () -> Unit = {}

    /** Widgets can only be measured while there is a screen, so the engine waits for one. */
    var isReady = false
        set(value) {
            field = value
            if (value) updateSoon()
        }

    private val items = HashMap<NodeID, Item>()
    private val handler = Handler(Looper.getMainLooper())
    private val later = Runnable { updateSoon() }
    private val onDisplay = Choreographer.FrameCallback {
        isAsked = false
        update()
    }
    private var isAsked = false
    private var isUpdating = false

    /** Which bars at the top of a page have a button to go back, in the order in which they came */
    private val bars = LinkedHashSet<Item>()

    /** The widget to go back with, if someone can */
    var wayBack by mutableStateOf<Item?>(null)
        private set

    fun send(input: Input) {
        engine.send(input)
        updateSoon()
    }

    /** From any thread */
    fun wake() {
        if (Looper.myLooper() == handler.looper) updateSoon() else handler.post(later)
    }

    /** As soon as the display wants something new */
    fun updateSoon() {
        if (isAsked || !isReady) return
        isAsked = true
        Choreographer.getInstance().postFrameCallback(onDisplay)
    }

    fun update() {
        if (!isReady) return
        // What someone says during an update is for the next one.
        if (isUpdating) return updateSoon()
        isUpdating = true
        val frame = engine.update()?.let(Frame::read)
        isUpdating = false
        if (frame == null) {
            isReady = false
            return onBroken()
        }
        Snapshot.withMutableSnapshot { apply(frame) }
        onFrame(frame)
        handler.removeCallbacks(later)
        if (frame.isMoving) return updateSoon()
        val next = engine.next()
        if (next >= 0) handler.postDelayed(later, next)
    }

    /** The one with this number, which may only be told about later in the same frame */
    fun item(id: NodeID): Item = items.getOrPut(id) { Item(id, this) }

    fun find(id: NodeID): Item? = items[id]

    /** Everything that is a widget with this name */
    fun widgets(name: String) = items.values.filter { it.widget?.name == name }

    /** The widget that has the focus of the engine */
    val focused get() = items.values.firstOrNull { it.widget?.hasFocus == true }

    private fun apply(frame: Frame) {
        frame.fonts.forEach(assets::take)
        frame.images.forEach(assets::take)
        for (element in frame.changed) {
            val item = item(element.id)
            item.take(element)
            val widget = element.look.widget
            if (widget?.name == "toolbar" && widget.has("back")) bars += item else bars -= item
            if (widget != null) tellMissing(widget, item)
        }
        for (id in frame.removed) items.remove(id)?.let { bars -= it }
        for (id in frame.closed) items.remove(id)
        frame.unused.forEach(assets::drop)
        players?.take(frame.players, frame.playersGone)
        nowPlaying?.take(frame.playing, frame.playingGone)
        tasks?.take(frame.tasks, frame.tasksGone)
        wayBack = bars.lastOrNull { it.rect.c > 0 && it.rect.d > 0 }
    }

    /** Without a symbol for an icon, the daemon puts one of ours there. It is only asked once for each. */
    private fun tellMissing(widget: Widget, item: Item) {
        val icon = widget.missingIcon(symbols)
        if (icon == item.missingIcon) return
        item.missingIcon = icon
        if (icon == null) return
        send(Input.widget(item.id, "no-icon", listOf("icon" to icon, "size" to "$ICON")))
    }
}
