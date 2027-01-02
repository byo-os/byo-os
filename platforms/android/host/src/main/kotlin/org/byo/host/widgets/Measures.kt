package org.byo.host.widgets

import org.byo.host.engine.Measured
import org.byo.host.engine.Widget
import kotlin.math.ceil
import kotlin.math.min

/** Knows how large widgets want to be. `ask` has Compose say so, with the same composables as on the screen. */
internal class Measures(private val ask: (Widget, width: Float?) -> Measured) {
    private val known = HashMap<Widget, Measured>()

    /** As it was measured the last time, if it was */
    fun natural(widget: Widget): Measured? = known[key(widget)]

    fun measure(widget: Widget): Measured {
        // What is in them says how large they are, or we place them. The frame of a field is as large as that.
        if (!widget.isControl || widget.name == "tab-bar" || widget.name == "web") return Measured.NONE
        val key = key(widget)
        known[key]?.let { return it }
        val isBar = widget.name in bars
        val size = ask(key, if (isBar) WIDTH else null)
        // It must never be a bit too narrow for its text.
        val width = ceil(size.width)
        val canShrink = isBar || widget.name == "select"
        val measured = Measured(width, ceil(size.height), if (canShrink) min(LEAST, width) else null)
        if (known.size > 1000) known.clear()
        known[key] = measured
        return measured
    }

    /** Sizes may be others now. */
    fun forget() = known.clear()

    private fun key(widget: Widget): Widget {
        val isBar = widget.name in bars
        val props = HashMap<String, String>()
        for ((name, value) in widget.props) {
            if (name in others) continue
            when {
                // Only how high they are matters.
                isBar && name in texts -> props[name] = "0"
                name == "value" && !isBar && widget.name != "select" -> {}
                else -> props[name] = value
            }
        }
        return Widget(widget.name, props)
    }

    private companion object {
        /** Those that can have any width have the one that is usual in forms. */
        const val WIDTH = 160f
        const val LEAST = 60f
        val bars = setOf("slider", "progress-bar")
        val texts = setOf("label", "text", "detail", "value")

        /** These change often, and never the size. */
        val others = setOf(
            "checked", "mixed", "pressed", "focused", "disabled", "tooltip", "aria-label", "min",
            "max", "step", "mark", "from", "ticks", "default", "selected", "rtl", "paused", "visited",
        )
    }
}
