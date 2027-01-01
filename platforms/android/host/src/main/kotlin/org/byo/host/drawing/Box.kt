package org.byo.host.drawing

import android.graphics.Bitmap
import android.graphics.BlendMode
import android.graphics.BlendModeColorFilter
import android.graphics.BlurMaskFilter
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.LinearGradient
import android.graphics.Matrix
import android.graphics.Paint
import android.graphics.Path
import android.graphics.RadialGradient
import android.graphics.Rect
import android.graphics.RectF
import android.graphics.Shader
import org.byo.host.engine.BoxLook
import org.byo.host.engine.Four
import org.byo.host.engine.GradientLook
import org.byo.host.engine.GradientShape
import org.byo.host.engine.ImageLook
import org.byo.host.engine.OutlineLook
import org.byo.host.engine.Part
import org.byo.host.engine.Ring
import org.byo.host.engine.ShadowLook
import kotlin.math.abs
import kotlin.math.max
import kotlin.math.min
import kotlin.math.roundToInt

/** Something that is made once, and drawn often */
internal typealias Drawing = (Canvas) -> Unit

/**
 * A box: shadows, background, gradients, a picture, rings and a border, as with CSS. It is `width` and `height` pixels large, with `scale`
 * of them for each unit of the layout.
 */
internal class Box(
    private val look: BoxLook,
    radii: Four,
    width: Float,
    height: Float,
    private val scale: Float,
    private val picture: Bitmap?,
) {
    private val rect = RectF(0f, 0f, width, height)
    private val corners = Corners.of(radii * scale, width, height)
    private val shape by lazy { rounded(rect, corners) }

    /** What is below all that is in the box */
    private val below: List<Drawing> = buildList {
        for (shadow in look.shadows.asReversed()) shadow(shadow)?.let(::add)
        if (look.background.d > 0) add(filled(fill(look.background.color)))
        for (gradient in look.gradients) gradient(gradient)?.let { add(filled(it)) }
        val image = look.image
        if (image != null && picture != null) add(image(picture, image))
        look.rings.forEachIndexed { index, ring -> ring(ring, index)?.let(::add) }
        addAll(border())
    }

    /** What is on top of it */
    private val above: List<Drawing> = look.outlines.map(::outline)

    fun drawBelow(canvas: Canvas) = below.forEach { it(canvas) }

    fun drawAbove(canvas: Canvas) = above.forEach { it(canvas) }

    private fun filled(paint: Paint): Drawing = when {
        corners.isSharp -> { canvas -> canvas.drawRect(rect, paint) }
        else -> { canvas -> canvas.drawPath(shape, paint) }
    }

    private fun shadow(shadow: ShadowLook): Drawing? {
        if (shadow.color.d <= 0) return null
        val spread = shadow.spread * scale
        val place = RectF(rect)
        place.inset(-spread, -spread)
        if (place.width() <= 0 || place.height() <= 0) return null
        place.offset(shadow.x * scale, shadow.y * scale)
        val path = rounded(place, corners.inset(-spread))
        val paint = fill(shadow.color.color)
        blur(shadow.blur * scale)?.let { paint.maskFilter = BlurMaskFilter(it, BlurMaskFilter.Blur.NORMAL) }
        return { canvas ->
            canvas.save()
            // Nothing is below the box itself, which one can see through.
            canvas.clipOutPath(shape)
            canvas.drawPath(path, paint)
            canvas.restore()
        }
    }

    private fun gradient(look: GradientLook): Paint? {
        if (look.stops.isEmpty()) return null
        // One that repeats begins again after its last color, not at the end of the line.
        var first = look.stops.first().at
        var last = look.stops.last().at
        if (last <= first) {
            first = min(0f, first)
            last = max(1f, last)
        }
        val stops = if (look.stops.size == 1) look.stops + look.stops else look.stops
        val colors = LongArray(stops.size) {
            val color = stops[it].color
            Color.pack(color.a, color.b, color.c, color.d)
        }
        val places = FloatArray(stops.size) { (stops[it].at - first) / (last - first) }
        val mode = if (look.repeats) Shader.TileMode.REPEAT else Shader.TileMode.CLAMP
        val shader = when (val shape = look.shape) {
            is GradientShape.Linear -> {
                fun x(at: Float) = (shape.fromX + (shape.toX - shape.fromX) * at) * scale
                fun y(at: Float) = (shape.fromY + (shape.toY - shape.fromY) * at) * scale
                LinearGradient(x(first), y(first), x(last), y(last), colors, places, mode)
            }
            is GradientShape.Radial -> {
                val radius = shape.radiusX * scale
                if (radius <= 0 || shape.radiusY <= 0) return null
                val from = max(0f, radius * first)
                val to = max(from + 0.001f, radius * last)
                // An ellipse is a circle that is stretched.
                RadialGradient(0f, 0f, from, 0f, 0f, to, colors, places, mode).apply {
                    val matrix = Matrix()
                    matrix.setScale(1f, shape.radiusY / shape.radiusX)
                    matrix.postTranslate(shape.x * scale, shape.y * scale)
                    setLocalMatrix(matrix)
                }
            }
        }
        return Paint(Paint.ANTI_ALIAS_FLAG or Paint.DITHER_FLAG).also { it.shader = shader }
    }

    private fun image(picture: Bitmap, look: ImageLook): Drawing {
        val paint = Paint(Paint.ANTI_ALIAS_FLAG or Paint.FILTER_BITMAP_FLAG)
        val tint = look.tint
        if (tint.a != 1f || tint.b != 1f || tint.c != 1f) {
            paint.colorFilter = BlendModeColorFilter(tint.copy(d = 1f).color, BlendMode.MODULATE)
        }
        paint.alpha = (tint.d * 255).roundToInt()
        val parts = look.parts.map { placed(picture, it, scale, paint) }
        if (corners.isSharp) return { canvas -> parts.forEach { it(canvas) } }
        return { canvas ->
            canvas.save()
            canvas.clipPath(shape)
            parts.forEach { it(canvas) }
            canvas.restore()
        }
    }

    /** Lines of one unit, each in the one before it. They are as thick as a whole number of pixels anyway. */
    private fun ring(ring: Ring, index: Int): Drawing? {
        val outer = rect.inset(Four.all(index * scale))
        if (outer.width() <= 0 || outer.height() <= 0) return null
        if (ring.isDotted) return dots(ring, outer)
        val band = Band(outer, corners.inset(index * scale), Four.all(scale))
        val start = fill(ring.start.color)
        if (ring.start == ring.end) return { canvas -> band.draw(canvas, start) }
        // The corners between both belong to the end.
        val half = min(outer.width(), outer.height()) / 2
        val edge = if (corners.isSharp) scale else 0f
        val reach = if (corners.isSharp) scale else half
        val part = polygon(
            outer.left, outer.top,
            outer.right - edge, outer.top,
            outer.right - reach, outer.top + reach,
            outer.left + reach, outer.top + reach,
            outer.left + reach, outer.bottom - reach,
            outer.left, outer.bottom - edge,
        )
        val end = fill(ring.end.color)
        return { canvas ->
            canvas.save()
            canvas.clipPath(part)
            band.draw(canvas, start)
            canvas.restore()
            canvas.save()
            canvas.clipOutPath(part)
            band.draw(canvas, end)
            canvas.restore()
        }
    }

    /** Every other square, like those of a chessboard */
    private fun dots(ring: Ring, outer: RectF): Drawing {
        val columns = (outer.width() / scale).roundToInt()
        val rows = (outer.height() / scale).roundToInt()
        val start = Path()
        val end = Path()
        for (row in 0..<rows) {
            val isEdge = row == 0 || row == rows - 1
            for (column in 0..<columns step if (isEdge) 1 else max(1, columns - 1)) {
                if ((row + column) % 2 != 0) continue
                val x = outer.left + column * scale
                val y = outer.top + row * scale
                val path = if (row == rows - 1 || column == columns - 1) end else start
                path.addRect(x, y, x + scale, y + scale, Path.Direction.CW)
            }
        }
        val (first, second) = fill(ring.start.color) to fill(ring.end.color)
        return { canvas ->
            canvas.drawPath(start, first)
            canvas.drawPath(end, second)
        }
    }

    private fun border(): List<Drawing> {
        val colors = look.borderColors
        if (look.border.isZero || colors.size != 4) return emptyList()
        val border = look.border * scale
        val band = Band(rect, corners, border)
        if (colors.all { it == colors[0] }) {
            val paint = fill(colors[0].color)
            return if (colors[0].d > 0) listOf { canvas -> band.draw(canvas, paint) } else emptyList()
        }
        val widths = listOf(border.a, border.b, border.c, border.d)
        return sides(border).mapIndexedNotNull { side, part ->
            if (widths[side] <= 0 || colors[side].d <= 0) return@mapIndexedNotNull null
            val paint = fill(colors[side].color);
            { canvas: Canvas ->
                canvas.save()
                canvas.clipPath(part)
                band.draw(canvas, paint)
                canvas.restore()
            }
        }
    }

    /** The parts of the box that belong to the top, right, bottom and left. They meet in the corners at an angle. */
    private fun sides(border: Four): List<Path> {
        val halfWidth = rect.width() / 2
        val halfHeight = rect.height() / 2
        // As far in as a round corner needs, but not beyond the middle
        fun inX(x: Float, y: Float) = (x * far(x, y)).coerceIn(-halfWidth, halfWidth)
        fun inY(x: Float, y: Float) = (y * far(x, y)).coerceIn(-halfHeight, halfHeight)
        val (left, top) = rect.left to rect.top
        val (right, bottom) = rect.right to rect.bottom
        val topLeft = left + inX(border.d, border.a) to top + inY(border.d, border.a)
        val topRight = right + inX(-border.b, border.a) to top + inY(-border.b, border.a)
        val bottomRight = right + inX(-border.b, -border.c) to bottom + inY(-border.b, -border.c)
        val bottomLeft = left + inX(border.d, -border.c) to bottom + inY(border.d, -border.c)
        fun side(x: Float, y: Float, x2: Float, y2: Float, to: Pair<Float, Float>, from: Pair<Float, Float>) =
            polygon(x, y, x2, y2, to.first, to.second, from.first, from.second)
        return listOf(
            side(left, top, right, top, topRight, topLeft),
            side(right, top, right, bottom, bottomRight, topRight),
            side(right, bottom, left, bottom, bottomLeft, bottomRight),
            side(left, bottom, left, top, topLeft, bottomLeft),
        )
    }

    private fun far(x: Float, y: Float) = max(1f, corners.largest / max(0.5f, min(abs(x), abs(y))))

    private fun outline(outline: OutlineLook): Drawing {
        val width = outline.width * scale
        val out = if (outline.isInside) 0f else width
        val band = Band(rect.inset(Four.all(-out)), corners.inset(-out), Four.all(width))
        val paint = fill(outline.color.color)
        return { canvas -> band.draw(canvas, paint) }
    }
}

/** The radius that Android wants for a blur of CSS, which has half of its number as the standard deviation */
private fun blur(size: Float): Float? = (size / 2).takeIf { it > 0 }?.let { max(0.01f, (it - 0.5f) / 0.57735f) }

/** A part of a picture, which is flipped if its width or height is negative */
internal fun placed(picture: Bitmap, part: Part, scale: Float, paint: Paint): Drawing {
    val to = (part.to * scale).rect
    val from = part.from.rect
    val flipX = from.width() < 0
    val flipY = from.height() < 0
    from.sort()
    if (from.isEmpty || to.isEmpty) return {}
    val whole = Rect()
    from.round(whole)
    val isWhole = RectF(whole) == from && whole.left >= 0 && whole.top >= 0 &&
        whole.right <= picture.width && whole.bottom <= picture.height
    val matrix = Matrix()
    matrix.setRectToRect(from, to, Matrix.ScaleToFit.FILL)
    return { canvas ->
        canvas.save()
        if (flipX || flipY) {
            canvas.scale(
                if (flipX) -1f else 1f, if (flipY) -1f else 1f, to.centerX(), to.centerY(),
            )
        }
        if (isWhole) {
            // Nothing of what is next to it gets into its edges.
            canvas.drawBitmap(picture, whole, to, paint)
        } else {
            canvas.clipRect(to)
            canvas.drawBitmap(picture, matrix, paint)
        }
        canvas.restore()
    }
}
