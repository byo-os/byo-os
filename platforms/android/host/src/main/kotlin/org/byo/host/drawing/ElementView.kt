package org.byo.host.drawing

import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.key
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.CacheDrawScope
import androidx.compose.ui.draw.DrawResult
import androidx.compose.ui.draw.drawWithCache
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.graphics.nativeCanvas
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.platform.LocalLayoutDirection
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.LayoutDirection
import org.byo.host.engine.Assets
import org.byo.host.engine.Four
import org.byo.host.engine.Item
import org.byo.host.engine.Look
import org.byo.host.engine.matrix
import org.byo.host.widgets.WidgetView
import kotlin.math.max
import kotlin.math.roundToInt

/** All that is in a window */
@Composable
internal fun RootView(item: Item, assets: Assets, modifier: Modifier = Modifier) {
    // The engine has turned everything around already, if that is needed.
    CompositionLocalProvider(LocalLayoutDirection provides LayoutDirection.Ltr) {
        Exactly({ listOf(item) }, modifier) { ElementView(item, assets) }
    }
}

/**
 * An element with all that is in it. Our own drawing is a part of it, without a layout for that.
 *
 * Nothing here asks how large something wants to be, as the engine has said so.
 */
@Composable
internal fun ElementView(item: Item, assets: Assets) {
    val widget = item.widget
    val children = item.children
    val look = Modifier.spoken(item).faded(item).drawWithCache { drawn(item, assets) }
    Exactly({ if (widget == null) children else listOf(null) + children }, look, item) {
        if (widget != null) key("widget") { WidgetView(item, widget) }
        for (child in children) key(child.id) { ElementView(child, assets) }
    }
}

/** Puts each where it says that it belongs. One that is null is as large as all of it. */
@Composable
private fun Exactly(
    items: () -> List<Item?>,
    modifier: Modifier,
    around: Item? = null,
    content: @Composable () -> Unit,
) {
    Layout(content, modifier) { all, constraints ->
        val inside = items()
        val width = constraints.maxWidth
        val height = constraints.maxHeight
        val placed = all.mapIndexed { index, one ->
            val rect = inside.getOrNull(index)?.rect
            val size = if (rect == null) {
                Constraints.fixed(width, height)
            } else {
                Constraints.fixed(max(0, (rect.c * density).roundToInt()), max(0, (rect.d * density).roundToInt()))
            }
            one.measure(size)
        }
        layout(width, height) {
            // What is cut off is mostly scrolled, and only has to be moved then, not drawn again.
            val isScrolled = around?.form?.clips == true
            placed.forEachIndexed { index, one ->
                val rect = inside.getOrNull(index)?.rect ?: Four.ZERO
                val x = (rect.a * density).roundToInt()
                val y = (rect.b * density).roundToInt()
                if (isScrolled) one.placeWithLayer(x, y) else one.place(x, y)
            }
        }
    }
}

/** All of it together, so that what is below something doesn't show through */
private fun Modifier.faded(item: Item) =
    if (item.form.opacity < 1f) graphicsLayer { alpha = item.form.opacity } else this

private fun CacheDrawScope.drawn(item: Item, assets: Assets): DrawResult {
    val form = item.form
    val look = item.look
    val (width, height) = size
    val box = (look as? Look.Box)?.box
    val drawing = box?.let { Box(it, form.radii, width, height, density, it.image?.let { assets.picture(it.id) }) }
    val letters = (look as? Look.Letters)?.let { Letters(it.text, density, assets) }
    val matrix = form.matrix(width, height)
    val border = (box?.border ?: Four.ZERO) * density
    return onDrawWithContent {
        val canvas = drawContext.canvas.nativeCanvas
        canvas.save()
        if (matrix != null) canvas.concat(matrix)
        drawing?.drawBelow(canvas)
        letters?.draw(canvas)
        canvas.save()
        if (form.clips) canvas.clip(form, width, height, density, border)
        drawContent()
        canvas.restore()
        drawing?.drawAbove(canvas)
        canvas.restore()
    }
}
