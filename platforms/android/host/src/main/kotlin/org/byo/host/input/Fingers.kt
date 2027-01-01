package org.byo.host.input

import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.input.pointer.PointerEvent
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.PointerEventType
import androidx.compose.ui.input.pointer.PointerId
import androidx.compose.ui.input.pointer.PointerInputChange
import androidx.compose.ui.input.pointer.PointerType
import androidx.compose.ui.input.pointer.isBackPressed
import androidx.compose.ui.input.pointer.isForwardPressed
import androidx.compose.ui.input.pointer.isPrimaryPressed
import androidx.compose.ui.input.pointer.isSecondaryPressed
import androidx.compose.ui.input.pointer.isTertiaryPressed
import androidx.compose.ui.input.pointer.pointerInput
import org.byo.host.engine.Input
import org.byo.host.engine.Item
import org.byo.host.engine.Session
import kotlin.math.abs

/** Where a finger or the mouse was last in a window, in units of the layout */
internal class LastPlace(var x: Float = 0f, var y: Float = 0f)

/**
 * Controls get the fingers that are on them, and the engine all others. It sees them before anything in the window does. `onTap` is told
 * where a finger of the engine was let go.
 */
internal fun Modifier.fingers(item: Item, session: Session, last: LastPlace, onTap: (Float, Float) -> Unit) =
    pointerInput(item, session) {
        val fingers = Fingers(item, session, last, density, viewConfiguration.touchSlop, onTap)
        awaitPointerEventScope {
            while (true) fingers.take(awaitPointerEvent(PointerEventPass.Initial))
        }
    }

private class Fingers(
    private val item: Item,
    private val session: Session,
    private val last: LastPlace,
    private val density: Float,
    private val slop: Float,
    private val onTap: (Float, Float) -> Unit,
) {
    private enum class Owner { ENGINE, CONTROL, UNDECIDED }

    private class Finger(val id: Long, val start: Offset, var owner: Owner, val isSlider: Boolean)

    private val fingers = HashMap<PointerId, Finger>()
    private var count = 0L

    /** Buttons of the mouse that the engine has got */
    private val held = LinkedHashSet<String>()

    /** Whether the left button is down on a control */
    private var isOnControl = false
    private val id get() = item.id

    fun take(event: PointerEvent) {
        for (change in event.changes) {
            when {
                event.type == PointerEventType.Scroll -> scroll(change)
                change.type == PointerType.Mouse -> move(event, change)
                else -> touch(change)
            }
        }
    }

    private fun Offset.inUnits() = (x / density) to (y / density)

    private fun isControl(x: Float, y: Float) = item.front(x, y)?.hasControl(x, y) == true

    private fun touch(change: PointerInputChange) {
        val (x, y) = change.position.inUnits()
        last.x = x
        last.y = y
        if (change.pressed && !change.previousPressed) return start(change, x, y)
        val finger = fingers[change.id] ?: return
        if (!change.pressed) {
            fingers -= change.id
            if (finger.owner != Owner.ENGINE) return
            // The system has taken it, such as to go back.
            val isCancel = change.isConsumed
            tell(finger, if (isCancel) Input.Phase.CANCEL else Input.Phase.END, x, y)
            change.consume()
            if (!isCancel) onTap(x, y)
            return
        }
        if (finger.owner == Owner.UNDECIDED) decide(finger, change.position)
        if (finger.owner != Owner.ENGINE) return
        tell(finger, Input.Phase.MOVE, x, y)
        change.consume()
    }

    private fun start(change: PointerInputChange, x: Float, y: Float) {
        count += 1
        val front = item.front(x, y)
        val isControl = front?.hasControl(x, y) == true
        val owner = if (isControl) Owner.UNDECIDED else Owner.ENGINE
        val finger = Finger(count, change.position, owner, front?.widget?.name == "slider")
        fingers[change.id] = finger
        if (isControl) return
        tell(finger, Input.Phase.START, x, y)
        change.consume()
    }

    /** What a control is in can be scrolled with a finger that began on it, unless the control itself is dragged. */
    private fun decide(finger: Finger, now: Offset) {
        val way = now - finger.start
        if (way.getDistance() <= slop) return
        if (finger.isSlider && abs(way.y) < 2 * abs(way.x)) {
            finger.owner = Owner.CONTROL
            return
        }
        finger.owner = Owner.ENGINE
        val (x, y) = finger.start.inUnits()
        tell(finger, Input.Phase.START, x, y)
    }

    private fun tell(finger: Finger, phase: Input.Phase, x: Float, y: Float) =
        session.send(Input.touch(id, finger.id, phase, x, y))

    private fun move(event: PointerEvent, change: PointerInputChange) {
        val (x, y) = change.position.inUnits()
        last.x = x
        last.y = y
        if (event.type == PointerEventType.Exit) {
            if (held.isEmpty()) session.send(Input.leave(id))
            return
        }
        session.send(Input.pointer(id, x, y))
        val buttons = event.buttons
        val down = buildSet {
            if (buttons.isPrimaryPressed) add("left")
            if (buttons.isSecondaryPressed) add("right")
            if (buttons.isTertiaryPressed) add("middle")
            if (buttons.isBackPressed) add("back")
            if (buttons.isForwardPressed) add("forward")
        }
        if ("left" !in down) {
            isOnControl = false
        } else if ("left" !in held && !isOnControl && isControl(x, y)) {
            isOnControl = true
        }
        for (button in held - down) session.send(Input.button(id, button, isDown = false))
        val own = if (isOnControl) down - "left" else down
        val wasHeld = held.isNotEmpty()
        for (button in own - held) session.send(Input.button(id, button, isDown = true))
        held.retainAll(own)
        held.addAll(own)
        if (wasHeld || held.isNotEmpty()) change.consume()
    }

    private fun scroll(change: PointerInputChange) {
        val (x, y) = change.position.inUnits()
        session.send(Input.pointer(id, x, y))
        session.send(Input.wheel(id, -change.scrollDelta.x, -change.scrollDelta.y))
        change.consume()
    }
}
