package org.byo.host.engine

import android.util.JsonWriter
import java.io.StringWriter
import java.math.BigDecimal

/** What people do, as in system/compositor/src/engine/input.rs. Places are in the units of the layout. */
internal class Input private constructor(private val json: String) {
    val bytes get() = json.encodeToByteArray()

    override fun toString() = json

    enum class Phase { START, MOVE, END, CANCEL }

    private class Writing(type: String) {
        private val text = StringWriter()
        private val json = JsonWriter(text)

        init {
            json.beginObject()
            put("type", type)
        }

        fun put(name: String, value: String) = apply { json.name(name).value(value) }

        fun put(name: String, value: Boolean) = apply { json.name(name).value(value) }

        fun put(name: String, value: Float) = apply {
            json.name(name).value(if (value.isFinite()) value.toDouble() else 0.0)
        }

        fun put(name: String, value: Long) = apply { json.name(name).value(value) }

        fun id(name: String, id: NodeID) = apply {
            json.name(name).value(BigDecimal(id.toULong().toString()))
        }

        fun numbers(name: String, all: FloatArray) = apply {
            json.name(name).beginArray()
            for (one in all) json.value(if (one.isFinite()) one.toDouble() else 0.0)
            json.endArray()
        }

        fun pairs(name: String, all: List<Pair<String, String>>) = apply {
            json.name(name).beginArray()
            for ((key, value) in all) json.beginArray().value(key).value(value).endArray()
            json.endArray()
        }

        fun list(name: String, all: List<String>) = apply {
            json.name(name).beginArray()
            for (one in all) json.value(one)
            json.endArray()
        }

        fun words(name: String, all: Map<String, String>) = apply {
            json.name(name).beginObject()
            for ((key, value) in all) json.name(key).value(value)
            json.endObject()
        }

        fun end(): Input {
            json.endObject()
            return Input(text.toString())
        }
    }

    companion object {
        private fun of(type: String, window: NodeID) = Writing(type).id("window", window)

        fun pointer(window: NodeID, x: Float, y: Float) =
            of("pointer", window).put("x", x).put("y", y).end()

        /** `left`, `right`, `middle`, `back` or `forward` */
        fun button(window: NodeID, button: String, isDown: Boolean) =
            of("button", window).put("button", button).put("down", isDown).end()

        /** Something of others, for the app itself */
        fun open(paths: List<String>, urls: List<String>) = Writing("open").list("paths", paths).list("urls", urls).end()

        fun share(text: String?, url: String?, title: String?, paths: List<String>): Input {
            val all = Writing("share").list("paths", paths)
            for ((name, value) in listOf("text" to text, "url" to url, "title" to title)) {
                if (value != null) all.put(name, value)
            }
            return all.end()
        }

        fun leave(window: NodeID) = of("leave", window).end()

        /** Steps of a wheel. Up is above zero, as the content goes down then. */
        fun wheel(window: NodeID, x: Float, y: Float) =
            of("scroll", window).put("x", x).put("y", y).put("is_exact", false).phase(Phase.MOVE)

        private fun Writing.phase(phase: Phase) = put("phase", phase.name.lowercase()).end()

        fun touch(window: NodeID, finger: Long, phase: Phase, x: Float, y: Float) =
            of("touch", window).put("finger", finger).put("x", x).put("y", y).phase(phase)

        fun key(window: NodeID, key: Key, isDown: Boolean, isRepeated: Boolean = false): Input {
            val all = of("key", window).put("key", key.key).put("code", key.code)
            if (isDown && key.text != null) all.put("text", key.text)
            return all.put("down", isDown).put("repeat", isRepeated).end()
        }

        fun focus(window: NodeID, isFocused: Boolean) =
            of("focus", window).put("is_focused", isFocused).end()

        fun resize(window: NodeID, width: Float, height: Float, scale: Float) =
            of("resize", window).put("width", width).put("height", height).put("scale", scale).end()

        /** What the system has on top of the content: at the top, right, bottom and left */
        fun covered(window: NodeID, area: FloatArray) =
            of("covered", window).numbers("area", area).numbers("corners", FloatArray(4)).end()

        fun close(window: NodeID) = of("close", window).end()

        /** Finished text, for whatever has the focus */
        fun text(text: String) = Writing("text").put("text", text).end()

        /** What an input method hasn't finished. `caret` is how many characters are before that. */
        fun compose(text: String, caret: Int) =
            Writing("compose").put("text", text).put("caret", caret.toLong()).end()

        fun takeFocus(node: NodeID) = Writing("take-focus").id("node", node).end()

        /** The system has other sizes, so everything is measured again. */
        fun restyle() = Writing("restyle").end()

        /** What people have chosen in the system. `palette` has colors, by their names in themes. */
        fun surroundings(isDark: Boolean, accent: String?, palette: Map<String, String>): Input {
            val all = Writing("surroundings").put("is_dark", isDark)
            if (accent != null) all.put("accent", accent)
            return all.words("palette", palette).end()
        }

        /** Where an element is in its parent, and how large */
        fun place(node: NodeID, at: Four): Input {
            val all = Writing("place").id("node", node)
            return all.numbers("at", floatArrayOf(at.a, at.b))
                .numbers("size", floatArrayOf(at.c, at.d)).end()
        }

        /** How much space there is before an element, for what we have there */
        fun room(node: NodeID, start: Float) = Writing("room").id("node", node).put("start", start).end()

        fun widget(node: NodeID, event: String, props: List<Pair<String, String>> = emptyList()) =
            Writing("widget").id("node", node).put("event", event).pairs("props", props).end()
    }
}

/** A key with the names of the W3C */
internal data class Key(
    val key: String,
    val code: String,
    /** What it writes, if anything */
    val text: String? = null,
)
