package org.byo.host.drawing

import android.graphics.Canvas
import android.graphics.Color
import android.graphics.Paint
import android.graphics.Path
import android.graphics.RectF
import org.byo.host.engine.Form
import org.byo.host.engine.Four
import kotlin.math.max
import kotlin.math.min

/** As numbers between 0 and 1, which the alpha isn't multiplied into */
internal val Four.color: Int get() = Color.argb(d, a, b, c)

/** From a place and a size */
internal val Four.rect get() = RectF(a, b, a + c, b + d)

/** Smaller by top, right, bottom and left, but never inside out */
internal fun RectF.inset(by: Four) =
    RectF(left + by.d, top + by.a, max(left + by.d, right - by.b), max(top + by.a, bottom - by.c))

/** How round each corner is in both directions, clockwise from the top left one, as Android wants it */
internal class Corners(val radii: FloatArray) {
    val isSharp get() = radii.all { it == 0f }
    val largest get() = radii.max()

    /** Those of a box that is smaller by this much on each side, or larger if it is negative. Sharp ones stay sharp. */
    fun inset(by: Four): Corners {
        if (isSharp) return this
        // Left and top, top and right, and so on
        val sides = floatArrayOf(by.d, by.a, by.b, by.a, by.b, by.c, by.d, by.c)
        val new = FloatArray(8) { if (radii[it] > 0) max(0f, radii[it] - sides[it]) else 0f }
        for (corner in 0..<8 step 2) {
            if (new[corner] > 0 && new[corner + 1] > 0) continue
            new[corner] = 0f
            new[corner + 1] = 0f
        }
        return Corners(new)
    }

    fun inset(by: Float) = inset(Four.all(by))

    companion object {
        fun of(radii: Four, width: Float, height: Float): Corners {
            val most = max(0f, min(width, height) / 2)
            val all = floatArrayOf(radii.a, radii.b, radii.c, radii.d)
            return Corners(FloatArray(8) { min(all[it / 2], most) })
        }
    }
}

internal fun rounded(rect: RectF, corners: Corners) = Path().apply {
    if (corners.isSharp) {
        addRect(rect, Path.Direction.CW)
    } else {
        addRoundRect(rect, corners.radii, Path.Direction.CW)
    }
}

internal fun polygon(vararg points: Float) = Path().apply {
    moveTo(points[0], points[1])
    for (at in 2..<points.size step 2) lineTo(points[at], points[at + 1])
    close()
}

/** What is between a box and a smaller one in it */
internal class Band(rect: RectF, corners: Corners, by: Four) {
    private val outer = rect
    private val around = corners.radii
    private val inner = rect.inset(by)
    private val within = corners.inset(by).radii

    fun draw(canvas: Canvas, paint: Paint) =
        canvas.drawDoubleRoundRect(outer, around, inner, within, paint)
}

internal fun fill(color: Int) = Paint(Paint.ANTI_ALIAS_FLAG).also { it.color = color }

/** Cuts off what is outside of the border, only in the directions that are asked for. */
internal fun Canvas.clip(form: Form, width: Float, height: Float, scale: Float, border: Four) {
    val rect = RectF(0f, 0f, width, height)
    val inner = rect.inset(border)
    if (form.clipsX && form.clipsY && form.clipsCorners) {
        val corners = Corners.of(form.radii * scale, width, height).inset(border)
        if (!corners.isSharp) {
            clipPath(rounded(inner, corners))
            return
        }
    }
    val far = 1e6f
    clipRect(
        if (form.clipsX) inner.left else -far,
        if (form.clipsY) inner.top else -far,
        if (form.clipsX) inner.right else far,
        if (form.clipsY) inner.bottom else far,
    )
}
