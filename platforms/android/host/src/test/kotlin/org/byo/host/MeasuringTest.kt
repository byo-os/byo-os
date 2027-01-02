package org.byo.host

import org.byo.host.engine.Measured
import org.byo.host.engine.Widget
import org.byo.host.system.Symbols
import org.byo.host.widgets.Measures
import org.byo.host.widgets.Measuring
import org.byo.host.widgets.shares
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner

@RunWith(RobolectricTestRunner::class)
class MeasuringTest {
    @get:Rule
    internal val onScreen = OnScreen()
    private val measuring by lazy { Measuring(onScreen.activity, Symbols(null)) }
    private val measures = Measures { widget, width -> measuring.ask(widget, width) }

    private fun measure(name: String, vararg props: Pair<String, String>) =
        measures.measure(Widget(name, mapOf(*props)))

    /** Nothing here lets the main thread do anything else, as the engine doesn't either. */
    @Test
    fun saysSizesAtOnce() {
        val short = measure("button", "label" to "OK")
        val long = measure("button", "label" to "Something that is longer")
        assertEquals(40f, short.height)
        assertTrue("$short $long", short.width > 40 && long.width > short.width + 50)
        assertEquals(short, measure("button", "label" to "OK"))
        val options = "options" to "a=One\nb=Two\nc=Three"
        val all = mapOf(
            "checkbox" to measure("checkbox", "label" to "Wrap lines"),
            "switch" to measure("switch", "label" to ""),
            "radio-group" to measure("radio-group", options),
            "segmented" to measure("segmented", options),
            "tabs" to measure("tabs", options),
            "select" to measure("select", options, "value" to "b"),
            "slider" to measure("slider", "label" to "Size", "value" to "4"),
            "stepper" to measure("stepper", "value" to "3", "text" to "3 px"),
            "progress-bar" to measure("progress-bar", "value" to "0.5"),
            "spinner" to measure("spinner", "label" to "Loading"),
            "hyperlink" to measure("hyperlink", "url" to "https://example.org"),
            "small" to measure("button", "label" to "OK", "size" to "sm"),
            "large" to measure("button", "label" to "OK", "size" to "lg"),
        )
        println(all.entries.joinToString("\n"))
        for ((name, size) in all) assertTrue("$name $size", size.width > 20 && size.height >= 4)
        assertEquals(60f, all.getValue("slider").least)
        assertEquals(120f, all.getValue("radio-group").height)
        assertEquals(Measured.NONE, measure("text-frame"))
        // All are as wide as the widest one, or else that would be cut off.
        val equal = measure("segmented", "options" to "a=Banana\nb=Banana\nc=Banana")
        assertEquals(equal, measure("segmented", "options" to "a=Fig\nb=Banana\nc=Fig"))
    }

    @Test
    fun sharesSpaceInARow() {
        assertEquals(listOf(100, 100, 100), shares(listOf(90, 20, 50), 300))
        assertEquals(listOf(34, 33, 33), shares(listOf(1, 1, 1), 100))
        // The first one needs more than a third, and the others have some left.
        assertEquals(listOf(140, 80, 80), shares(listOf(140, 70, 50), 300))
        assertEquals(listOf(50, 120, 130), shares(listOf(50, 120, 130), 300))
        // There isn't enough for all, so only those that need the most get less.
        assertEquals(listOf(125, 50, 125), shares(listOf(300, 50, 200), 300))
        assertEquals(listOf(0, 0), shares(listOf(10, 10), 0))
        assertEquals(emptyList<Int>(), shares(emptyList(), 10))
    }
}
