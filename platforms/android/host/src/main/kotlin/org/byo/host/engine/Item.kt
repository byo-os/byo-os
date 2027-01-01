package org.byo.host.engine

import android.graphics.Matrix
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import org.byo.host.widgets.isControl

/** An element with a composable of its own. It is changed in place, so only what shows something else is drawn again. */
@Stable
internal class Item(val id: NodeID, val session: Session?) {
    var rect by mutableStateOf(Four.ZERO)
        private set
    var form by mutableStateOf(Form())
        private set
    var aria by mutableStateOf(emptyMap<String, String>())
        private set
    var look by mutableStateOf<Look>(Look.Nothing)
        private set
    var children by mutableStateOf(emptyList<Item>())
        private set

    /** What it is in a widget that it is in, such as `start` */
    var slot by mutableStateOf<String?>(null)
        private set

    /** What someone has chosen in a widget, until its props say what is so */
    var chosen by mutableStateOf<String?>(null)

    /** Someone drags it, so its value waits. */
    var isHeld = false

    /** What its widget does with a key that nobody else wants */
    var onKey: ((String) -> Unit)? = null

    /** Where a button of ours is that the engine doesn't know of, such as to go back */
    var ownButton: Four? = null

    /** The icon that we have said there is no symbol for */
    var missingIcon: String? = null
    var parent: Item? = null
        private set
    private var element: Element? = null

    val widget get() = look.widget

    fun take(new: Element) {
        val old = element
        element = new
        rect = new.rect
        form = new.form
        aria = new.aria
        slot = new.slot
        if (old?.children != new.children) {
            val next = new.children.mapNotNull { session?.item(it) }
            for (child in next) child.parent = this
            children = next
        }
        // If all is the same, nobody has answered, and it goes back. If only something else has changed, such as its place or
        // the focus, the answer is still to come.
        val isAnswer = old == new || old?.look?.widget?.props != new.look.widget?.props
        if (isAnswer && !isHeld) chosen = null
        look = new.look
    }

    /** Where it is in its window. Nothing that has a widget in it is turned. */
    val place: Four
        get() {
            var x = rect.a
            var y = rect.b
            var next = parent
            while (next != null) {
                x += next.rect.a
                y += next.rect.b
                next = next.parent
            }
            return Four(x, y, rect.c, rect.d)
        }

    /** That of its window, which has the same number */
    val root: Item
        get() {
            var root = this
            while (true) root = root.parent ?: return root
        }

    /** Whether something of the system is at this point of the window, which gets what happens there */
    fun hasControl(x: Float, y: Float): Boolean {
        if (widget?.isControl == true) return true
        val own = ownButton ?: return false
        val place = place
        return x - place.a - own.a in 0f..own.c && y - place.b - own.b in 0f..own.d
    }

    /** What is in front at a point of its parent, as for a pointer */
    fun front(x: Float, y: Float): Item? {
        var (inX, inY) = (x - rect.a) to (y - rect.b)
        form.matrix(rect.c, rect.d)?.let { matrix ->
            val back = Matrix()
            if (!matrix.invert(back)) return null
            val point = floatArrayOf(inX, inY)
            back.mapPoints(point)
            inX = point[0]
            inY = point[1]
        }
        val isInX = inX >= 0 && inX < rect.c
        val isInY = inY >= 0 && inY < rect.d
        if ((isInX || !form.clipsX) && (isInY || !form.clipsY)) {
            for (child in children.asReversed()) child.front(inX, inY)?.let { return it }
        }
        return takeIf { isInX && isInY && !form.isInert }
    }
}

/** How something of this size is turned and stretched around its center, if it is */
internal fun Form.matrix(width: Float, height: Float): Matrix? {
    val (a, b, c, d) = transform ?: return null
    val x = width / 2
    val y = height / 2
    return Matrix().apply {
        setValues(floatArrayOf(a, c, x - (a * x + c * y), b, d, y - (b * x + d * y), 0f, 0f, 1f))
    }
}

/** As if someone had pressed it in its middle */
internal fun Item.click() {
    val session = session ?: return
    val window = root.id
    val (x, y, width, height) = place
    val middle = x + width / 2 to y + height / 2
    session.send(Input.touch(window, SPOKEN_FINGER, Input.Phase.START, middle.first, middle.second))
    session.send(Input.touch(window, SPOKEN_FINGER, Input.Phase.END, middle.first, middle.second))
}

/** A key for it, wherever the focus was */
internal fun Item.press(name: String) {
    val session = session ?: return
    val window = root.id
    session.send(Input.takeFocus(id))
    // Keys go to what has the focus when they come.
    session.update()
    session.send(Input.key(window, Key(name, name), isDown = true))
    session.send(Input.key(window, Key(name, name), isDown = false))
}

/** No real finger has this number. */
private const val SPOKEN_FINGER = 1L shl 40
