package org.byo.host.drawing

import android.graphics.Canvas
import android.graphics.Paint
import android.graphics.fonts.Font
import org.byo.host.engine.Assets
import org.byo.host.engine.DrawnText
import org.byo.host.engine.Four
import org.byo.host.engine.Mark

/** Letters that the engine has placed already. Android only draws their shapes. */
internal class Letters(text: DrawnText, scale: Float, assets: Assets) {
    private class Run(val font: Font, val glyphs: IntArray, val places: FloatArray, val paint: Paint, val color: Int)

    private val runs = text.runs.mapNotNull { run ->
        val font = assets.font(run.font) ?: return@mapNotNull null
        val places = FloatArray(run.places.size) { run.places[it] * scale }
        Run(font, run.glyphs, places, letters(run.size * scale), run.color.color)
    }
    private val shadow = text.shadow
    private val shadowX = (shadow?.x ?: 0f) * scale
    private val shadowY = (shadow?.y ?: 0f) * scale
    private val below = text.below.map { mark(it, scale) }
    private val above = text.above.map { mark(it, scale) }
    private val pictures = text.pictures.mapNotNull { picture ->
        assets.picture(picture.id)?.let { placed(it, picture.part, scale, Paint(Paint.FILTER_BITMAP_FLAG)) }
    }

    fun draw(canvas: Canvas) {
        below.forEach { it(canvas) }
        if (shadow != null) {
            canvas.save()
            canvas.translate(shadowX, shadowY)
            drawRuns(canvas, shadow.color.color)
            canvas.restore()
        }
        drawRuns(canvas, null)
        pictures.forEach { it(canvas) }
        above.forEach { it(canvas) }
    }

    private fun drawRuns(canvas: Canvas, color: Int?) {
        for (run in runs) {
            run.paint.color = color ?: run.color
            canvas.drawGlyphs(run.glyphs, 0, run.places, 0, run.glyphs.size, run.font, run.paint)
        }
    }
}

/** Each letter is where our layout has it, so Android mustn't move it to whole pixels. */
private fun letters(size: Float) =
    Paint(Paint.ANTI_ALIAS_FLAG or Paint.SUBPIXEL_TEXT_FLAG or Paint.LINEAR_TEXT_FLAG).also {
        it.textSize = size
        it.hinting = Paint.HINTING_OFF
    }

private fun mark(mark: Mark, scale: Float): Drawing {
    val rect = (mark.rect * scale).rect
    val corners = Corners.of(Four.all(mark.radius * scale), rect.width(), rect.height())
    val path = rounded(rect, corners)
    val paint = fill(mark.color.color)
    return { canvas -> canvas.drawPath(path, paint) }
}
