package org.byo.host.widgets

import org.byo.host.engine.Input
import org.byo.host.engine.Item
import org.byo.host.engine.Widget

/** What a widget does if someone uses it. platforms/WIDGETS.md has the events. There is no item while it is only measured. */
internal class Act(val item: Item?, private val pressed: String = "press") {
    fun press() = send(pressed)

    /** Show it at once. The next props say whether that is so. */
    fun change(key: String, value: String) {
        val item = item ?: return
        item.isHeld = false
        item.chosen = value
        send("change", key to value)
    }

    /** While someone drags it */
    fun move(value: String) {
        val item = item ?: return
        if (item.chosen == value) return
        item.isHeld = true
        item.chosen = value
        send("input", "value" to value)
    }

    private fun send(event: String, vararg props: Pair<String, String>) {
        val item = item ?: return
        val (x, y, width, height) = item.place
        val from = "from" to "$x $y $width $height"
        item.session?.send(Input.widget(item.id, event, props.toList() + from))
    }
}

/** One of `options` */
internal class Choice(
    val value: String,
    val label: String,
    val icon: String,
    val isSeparator: Boolean = false,
)

/** What it is called, whether one sees that or not */
internal val Widget.spoken: String get() = props["aria-label"] ?: text("label")

internal fun Widget.choices(withSeparators: Boolean = false): List<Choice> {
    val icons = text("icons").split('\n')
    var count = 0
    return text("options").split('\n').filter { it.isNotEmpty() }.map { line ->
        if (withSeparators && line == "-") return@map Choice("", "", "", isSeparator = true)
        val value = line.substringBefore('=')
        val icon = icons.getOrElse(count) { "" }
        count += 1
        Choice(value, line.substringAfter('=', value), icon)
    }
}

private val containers = setOf("toolbar", "button-group", "source-item")

/** Fingers on these are for the engine. All others are controls, which get what is for them from the system. */
internal val Widget.isControl get() = name !in containers && name != "text-frame" && name != "video"

/** How large an icon of ours in a widget is, in units of the layout */
internal const val ICON = 24
