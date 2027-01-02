package org.byo.host.engine

import android.util.JsonReader
import android.util.JsonToken
import androidx.compose.runtime.Immutable
import java.io.StringReader
import java.util.Arrays

// A frame as it comes from the engine. Everything has the names and meanings of system/compositor/src/engine/scene.rs.

/** It can have all 64 bits, so it is negative here if it is very large. */
internal typealias NodeID = Long

internal class Frame(
    val windows: List<WindowState>,
    val closed: List<NodeID>,
    val changed: List<Element>,
    val removed: List<NodeID>,
    val images: List<NewImage>,
    val fonts: List<NewFont>,
    val unused: List<Long>,
    val isDark: Boolean?,
    /** Keys that nobody had a use for */
    val keys: List<KeyLeft>,
    /** Whether text can be typed now, if that has changed */
    val typing: Typing?,
    /** Those that are new or different, each with all that is in it */
    val menus: List<MenuState>,
    val menusGone: List<NodeID>,
    /** The same for questions */
    val dialogs: List<DialogState>,
    val dialogsGone: List<NodeID>,
    /** What plays */
    val players: List<PlayerState>,
    val playersGone: List<NodeID>,
    /** What the app says about what it plays, for the lock screen */
    val playing: List<PlayerState>,
    val playingGone: List<NodeID>,
    /** What we have to do, and then to tell about */
    val tasks: List<PlayerState>,
    val tasksGone: List<NodeID>,
    val isMoving: Boolean,
) {
    companion object {
        fun read(json: String): Frame = JsonReader(StringReader(json)).use { Reading(it).frame() }
    }
}

internal class NewImage(val id: Long, val width: Int, val height: Int)

internal class NewFont(val id: Long, val index: Int, val family: String, val axes: List<Pair<String, Float>>)

internal data class WindowState(
    val id: NodeID,
    val title: String,
    val width: Float,
    val height: Float,
    val parent: NodeID?,
    val isModal: Boolean,
)

internal class KeyLeft(val key: String, val isPlain: Boolean)

/** Whether something of ours that has the focus takes text, so that there is a keyboard on the screen */
internal data class Typing(
    val isOn: Boolean,
    /** What has the focus */
    val node: NodeID?,
    /** Such as `password`, `email`, `number` or `search` */
    val purpose: String?,
    /** Where the caret is drawn in `node`, if anybody knows */
    val caret: Four?,
) {
    /** Only the caret is somewhere else, if anything is. */
    fun isSameField(other: Typing?) =
        isOn == other?.isOn && node == other.node && purpose == other.purpose
}

/** Props with words, where a flag is there without a value */
internal interface Props {
    val props: Map<String, String>

    fun text(key: String): String = props[key].orEmpty()

    fun has(key: String): Boolean = props[key].let { it != null && it != "false" }

    fun number(key: String): Float? = props[key]?.toFloatOrNull()?.takeIf { it.isFinite() }
}

/** See platforms/WIDGETS.md. */
@Immutable
internal data class Widget(
    val name: String,
    override val props: Map<String, String>,
    val hasFocus: Boolean = false,
) : Props

/** A menu next to something */
internal data class MenuState(
    val id: NodeID,
    val window: NodeID,
    val isBar: Boolean,
    /** What it opens next to, in the window */
    val at: Four,
    override val props: Map<String, String>,
    val items: List<MenuEntry>,
) : Props

@Immutable
internal data class MenuEntry(
    val id: NodeID,
    override val props: Map<String, String>,
    /** What is in its submenu */
    val items: List<MenuEntry>,
) : Props {
    val isSeparator get() = text("type") == "separator"
}

/** A question. See “Dialogs” in platforms/WIDGETS.md. */
internal data class DialogState(
    val id: NodeID,
    val window: NodeID?,
    val kind: String,
    override val props: Map<String, String>,
    /** Its buttons */
    val items: List<MenuEntry>,
) : Props

/** Something that plays, or a `media-player` object that says so. See “Players” in platforms/WIDGETS.md. */
internal data class PlayerState(
    val id: NodeID,
    /** How a `video` refers to it */
    val name: String,
    override val props: Map<String, String>,
) : Props {
    val source get() = text("source")
    val isPlaying get() = text("status") == "playing"
    val isRemote get() = "://" in source
    /** Another number for each time that something is opened */
    val opened get() = text("opened")
    /** In seconds */
    val start get() = props["start"]?.toDoubleOrNull() ?: 0.0
    /** How many times it had to go somewhere in this file, and where to */
    val seek: Pair<Long, Double>
        get() {
            val (count, position) = (text("seek") + "  ").split(' ')
            return (count.toLongOrNull() ?: 0) to (position.toDoubleOrNull() ?: 0.0)
        }
}

internal data class Element(
    val id: NodeID,
    /** What it is in a widget that it is in, such as `start` */
    val slot: String?,
    val children: List<NodeID>,
    val rect: Four,
    val form: Form,
    /** `role` and what else begins with `aria-`, for screen readers */
    val aria: Map<String, String>,
    val look: Look,
)

/** How something is drawn as a whole, with all that is in it */
@Immutable
internal data class Form(
    /** As for a matrix, around the center */
    val transform: Four? = null,
    val opacity: Float = 1f,
    val clipsX: Boolean = false,
    val clipsY: Boolean = false,
    val clipsCorners: Boolean = false,
    val radii: Four = Four.ZERO,
    /** Neither pointers nor screen readers see it itself. */
    val isInert: Boolean = false,
) {
    val clips get() = clipsX || clipsY
}

/** Four numbers: a rectangle, a color, or something for each side or corner in the order of CSS */
@Immutable
internal data class Four(val a: Float, val b: Float, val c: Float, val d: Float) {
    val isZero get() = a == 0f && b == 0f && c == 0f && d == 0f
    val isSame get() = a == b && b == c && c == d

    operator fun times(by: Float) = Four(a * by, b * by, c * by, d * by)

    companion object {
        val ZERO = Four(0f, 0f, 0f, 0f)

        fun all(one: Float) = Four(one, one, one, one)
    }
}

internal sealed interface Look {
    val widget: Widget? get() = null

    data object Nothing : Look

    data class Box(val box: BoxLook) : Look

    data class Letters(val text: DrawnText) : Look

    data class Control(override val widget: Widget) : Look
}

internal data class BoxLook(
    val shadows: List<ShadowLook> = emptyList(),
    val background: Four = Four.ZERO,
    val gradients: List<GradientLook> = emptyList(),
    val image: ImageLook? = null,
    val border: Four = Four.ZERO,
    val borderColors: List<Four> = emptyList(),
    val rings: List<Ring> = emptyList(),
    val outlines: List<OutlineLook> = emptyList(),
)

internal data class ShadowLook(
    val color: Four,
    val x: Float,
    val y: Float,
    val blur: Float,
    val spread: Float,
)

internal data class OutlineLook(val color: Four, val width: Float, val isInside: Boolean)

/** A line of one pixel, in two colors */
internal data class Ring(val start: Four, val end: Four, val isDotted: Boolean)

internal data class GradientLook(val shape: GradientShape, val stops: List<Stop>, val repeats: Boolean)

internal data class Stop(val at: Float, val color: Four)

internal sealed interface GradientShape {
    data class Linear(val fromX: Float, val fromY: Float, val toX: Float, val toY: Float) : GradientShape

    data class Radial(val x: Float, val y: Float, val radiusX: Float, val radiusY: Float) : GradientShape
}

internal data class ImageLook(val id: Long, val tint: Four, val parts: List<Part>)

/** Which part of a picture goes where. Its width or height is negative if it is flipped. */
internal data class Part(val from: Four, val to: Four)

internal data class DrawnText(
    val content: String,
    val below: List<Mark>,
    val runs: List<GlyphRun>,
    val pictures: List<TextPicture>,
    val above: List<Mark>,
    val shadow: TextShadow?,
)

internal data class Mark(val rect: Four, val color: Four, val radius: Float)

internal data class TextPicture(val id: Long, val part: Part)

internal data class TextShadow(val x: Float, val y: Float, val color: Four)

/** Letters with the same style, by their numbers in the font. `places` has two numbers for each. */
internal class GlyphRun(
    val font: Long,
    val size: Float,
    val color: Four,
    val glyphs: IntArray,
    val places: FloatArray,
) {
    override fun equals(other: Any?) =
        other is GlyphRun && font == other.font && size == other.size && color == other.color &&
            Arrays.equals(glyphs, other.glyphs) && Arrays.equals(places, other.places)

    override fun hashCode() = 31 * glyphs.contentHashCode() + font.hashCode()
}

/** Reads values where the reader is now. What it doesn't know is left out. */
internal class Reading(private val json: JsonReader) {
    /** Calls `take` with each name. It reads the value, or returns false. */
    private inline fun all(take: (String) -> Boolean) {
        json.beginObject()
        while (json.hasNext()) {
            val name = json.nextName()
            if (json.peek() == JsonToken.NULL || !take(name)) json.skipValue()
        }
        json.endObject()
    }

    private inline fun <T> list(one: () -> T): List<T> {
        json.beginArray()
        if (!json.hasNext()) {
            json.endArray()
            return emptyList()
        }
        val all = ArrayList<T>()
        while (json.hasNext()) all.add(one())
        json.endArray()
        return all
    }

    private inline fun <T> tuple(read: () -> T): T {
        json.beginArray()
        val value = read()
        while (json.hasNext()) json.skipValue()
        json.endArray()
        return value
    }

    private fun id(): Long = json.nextString().toULong().toLong()

    /** JSON has no numbers without an end, and one of them must not cost us the whole frame. */
    private fun number(): Float {
        if (json.peek() != JsonToken.NULL) return json.nextDouble().toFloat()
        json.nextNull()
        return 0f
    }

    private fun four() = tuple { Four(number(), number(), number(), number()) }

    private fun words(): Map<String, String> {
        val found = LinkedHashMap<String, String>()
        all { name ->
            found[name] = json.nextString()
            true
        }
        return found
    }

    /** What doesn't matter here isn't in `true`. */
    private inline fun take(read: () -> Unit): Boolean {
        read()
        return true
    }

    fun frame(): Frame {
        var windows = emptyList<WindowState>()
        var closed = emptyList<NodeID>()
        var changed = emptyList<Element>()
        var removed = emptyList<NodeID>()
        var images = emptyList<NewImage>()
        var fonts = emptyList<NewFont>()
        var unused = emptyList<Long>()
        var isDark: Boolean? = null
        var keys = emptyList<KeyLeft>()
        var typing: Typing? = null
        var menus = emptyList<MenuState>()
        var menusGone = emptyList<NodeID>()
        var dialogs = emptyList<DialogState>()
        var dialogsGone = emptyList<NodeID>()
        var players = emptyList<PlayerState>()
        var playersGone = emptyList<NodeID>()
        var playing = emptyList<PlayerState>()
        var playingGone = emptyList<NodeID>()
        var tasks = emptyList<PlayerState>()
        var tasksGone = emptyList<NodeID>()
        var isMoving = false
        all { name ->
            when (name) {
                "windows" -> take { windows = list { window() } }
                "closed" -> take { closed = list { id() } }
                "changed" -> take { changed = list { element() } }
                "removed" -> take { removed = list { id() } }
                "images" -> take { images = list { image() } }
                "fonts" -> take { fonts = list { font() } }
                "unused" -> take { unused = list { id() } }
                "is_dark" -> take { isDark = json.nextBoolean() }
                "keys" -> take { keys = list { key() } }
                "typing" -> take { typing = typing() }
                "menus" -> take { menus = list { menu() } }
                "menus_gone" -> take { menusGone = list { id() } }
                "dialogs" -> take { dialogs = list { dialog() } }
                "dialogs_gone" -> take { dialogsGone = list { id() } }
                "players" -> take { players = list { player() } }
                "players_gone" -> take { playersGone = list { id() } }
                "playing" -> take { playing = list { player() } }
                "playing_gone" -> take { playingGone = list { id() } }
                "tasks" -> take { tasks = list { player() } }
                "tasks_gone" -> take { tasksGone = list { id() } }
                "is_moving" -> take { isMoving = json.nextBoolean() }
                else -> false
            }
        }
        return Frame(
            windows, closed, changed, removed, images, fonts, unused, isDark, keys, typing, menus,
            menusGone, dialogs, dialogsGone, players, playersGone, playing, playingGone, tasks,
            tasksGone, isMoving,
        )
    }

    private fun window(): WindowState {
        var id = 0L
        var title = ""
        var width = 0f
        var height = 0f
        var parent: NodeID? = null
        var isModal = false
        all { name ->
            when (name) {
                "id" -> take { id = id() }
                "title" -> take { title = json.nextString() }
                "size" -> take {
                    tuple {
                        width = number()
                        height = number()
                    }
                }
                "parent" -> take { parent = id() }
                "is_modal" -> take { isModal = json.nextBoolean() }
                else -> false
            }
        }
        return WindowState(id, title, width, height, parent, isModal)
    }

    private fun image() = tuple {
        val id = id()
        var width = 0
        var height = 0
        all { name ->
            when (name) {
                "width" -> take { width = json.nextInt() }
                "height" -> take { height = json.nextInt() }
                else -> false
            }
        }
        NewImage(id, width, height)
    }

    private fun font() = tuple {
        val id = id()
        var index = 0
        var family = ""
        var axes = emptyList<Pair<String, Float>>()
        all { name ->
            when (name) {
                "index" -> take { index = json.nextInt() }
                "family" -> take { family = json.nextString() }
                "axes" -> take { axes = list { tuple { json.nextString() to number() } } }
                else -> false
            }
        }
        NewFont(id, index, family, axes)
    }

    private fun key(): KeyLeft {
        var key = ""
        var isPlain = true
        all { name ->
            when (name) {
                "key" -> take { key = json.nextString() }
                "shift", "ctrl", "alt", "meta" -> take { if (json.nextBoolean()) isPlain = false }
                else -> false
            }
        }
        return KeyLeft(key, isPlain)
    }

    private fun typing(): Typing {
        var isOn = false
        var node: NodeID? = null
        var purpose: String? = null
        var caret: Four? = null
        all { name ->
            when (name) {
                "is_on" -> take { isOn = json.nextBoolean() }
                "node" -> take { node = id() }
                "purpose" -> take { purpose = json.nextString() }
                "caret" -> take { caret = four() }
                else -> false
            }
        }
        return Typing(isOn, node, purpose, caret)
    }

    private fun menu(): MenuState {
        var id = 0L
        var window = 0L
        var isBar = false
        var at = Four.ZERO
        var props = emptyMap<String, String>()
        var items = emptyList<MenuEntry>()
        all { name ->
            when (name) {
                "id" -> take { id = id() }
                "window" -> take { window = id() }
                "is_bar" -> take { isBar = json.nextBoolean() }
                "at" -> take { at = four() }
                "props" -> take { props = words() }
                "items" -> take { items = list { entry() } }
                else -> false
            }
        }
        return MenuState(id, window, isBar, at, props, items)
    }

    private fun entry(): MenuEntry {
        var id = 0L
        var props = emptyMap<String, String>()
        var items = emptyList<MenuEntry>()
        all { name ->
            when (name) {
                "id" -> take { id = id() }
                "props" -> take { props = words() }
                "items" -> take { items = list { entry() } }
                else -> false
            }
        }
        return MenuEntry(id, props, items)
    }

    private fun dialog(): DialogState {
        var id = 0L
        var window: NodeID? = null
        var kind = ""
        var props = emptyMap<String, String>()
        var items = emptyList<MenuEntry>()
        all { name ->
            when (name) {
                "id" -> take { id = id() }
                "window" -> take { window = id() }
                "kind" -> take { kind = json.nextString() }
                "props" -> take { props = words() }
                "items" -> take { items = list { entry() } }
                else -> false
            }
        }
        return DialogState(id, window, kind, props, items)
    }

    private fun player(): PlayerState {
        var id = 0L
        var name = ""
        var props = emptyMap<String, String>()
        all { key ->
            when (key) {
                "id" -> take { id = id() }
                "name" -> take { name = json.nextString() }
                "props" -> take { props = words() }
                else -> false
            }
        }
        return PlayerState(id, name, props)
    }

    private fun element(): Element {
        var id = 0L
        var slot: String? = null
        var children = emptyList<NodeID>()
        var rect = Four.ZERO
        var transform: Four? = null
        var opacity = 1f
        var clipsX = false
        var clipsY = false
        var clipsCorners = false
        var radii = Four.ZERO
        var isInert = false
        var aria = emptyMap<String, String>()
        var look: Look = Look.Nothing
        all { name ->
            when (name) {
                "id" -> take { id = id() }
                "slot" -> take { slot = json.nextString() }
                "children" -> take { children = list { id() } }
                "rect" -> take { rect = four() }
                "transform" -> take { transform = four() }
                "opacity" -> take { opacity = number() }
                "clips" -> take {
                    tuple {
                        clipsX = json.nextBoolean()
                        clipsY = json.nextBoolean()
                    }
                }
                "clips_corners" -> take { clipsCorners = json.nextBoolean() }
                "radii" -> take { radii = four() }
                "is_inert" -> take { isInert = json.nextBoolean() }
                "aria" -> take { aria = words() }
                "look" -> take { look = look() }
                else -> false
            }
        }
        val form = Form(transform, opacity, clipsX, clipsY, clipsCorners, radii, isInert)
        return Element(id, slot, children, rect, form, aria, look)
    }

    private fun look(): Look {
        // It is only a word if there is nothing.
        if (json.peek() == JsonToken.STRING) {
            json.nextString()
            return Look.Nothing
        }
        var look: Look = Look.Nothing
        all { name ->
            when (name) {
                "box" -> take { look = Look.Box(box()) }
                "text" -> take { look = Look.Letters(letters()) }
                "widget" -> take { look = Look.Control(widget()) }
                else -> false
            }
        }
        return look
    }

    private fun widget(): Widget {
        var kind = ""
        var props = emptyMap<String, String>()
        var hasFocus = false
        all { name ->
            when (name) {
                "name" -> take { kind = json.nextString() }
                "props" -> take { props = words() }
                "has_focus" -> take { hasFocus = json.nextBoolean() }
                else -> false
            }
        }
        return Widget(kind, props, hasFocus)
    }

    /** What the host is asked about */
    fun asked(): Widget = widget()

    private fun box(): BoxLook {
        var shadows = emptyList<ShadowLook>()
        var background = Four.ZERO
        var gradients = emptyList<GradientLook>()
        var image: ImageLook? = null
        var border = Four.ZERO
        var borderColors = emptyList<Four>()
        var rings = emptyList<Ring>()
        var outlines = emptyList<OutlineLook>()
        all { name ->
            when (name) {
                "shadows" -> take { shadows = list { shadow() } }
                "background" -> take { background = four() }
                "gradients" -> take { gradients = list { gradient() } }
                "image" -> take { image = picture() }
                "border" -> take { border = four() }
                "border_colors" -> take { borderColors = list { four() } }
                "rings" -> take { rings = list { tuple { Ring(four(), four(), json.nextBoolean()) } } }
                "outlines" -> take { outlines = list { outline() } }
                else -> false
            }
        }
        return BoxLook(shadows, background, gradients, image, border, borderColors, rings, outlines)
    }

    private fun shadow(): ShadowLook {
        var color = Four.ZERO
        var x = 0f
        var y = 0f
        var blur = 0f
        var spread = 0f
        all { name ->
            when (name) {
                "color" -> take { color = four() }
                "x" -> take { x = number() }
                "y" -> take { y = number() }
                "blur" -> take { blur = number() }
                "spread" -> take { spread = number() }
                else -> false
            }
        }
        return ShadowLook(color, x, y, blur, spread)
    }

    private fun outline(): OutlineLook {
        var color = Four.ZERO
        var width = 0f
        var isInside = false
        all { name ->
            when (name) {
                "color" -> take { color = four() }
                "width" -> take { width = number() }
                "is_inside" -> take { isInside = json.nextBoolean() }
                else -> false
            }
        }
        return OutlineLook(color, width, isInside)
    }

    private fun gradient(): GradientLook {
        var shape: GradientShape = GradientShape.Linear(0f, 0f, 0f, 0f)
        var stops = emptyList<Stop>()
        var repeats = false
        all { name ->
            when (name) {
                "shape" -> take { shape = shape() }
                "stops" -> take { stops = list { tuple { Stop(number(), four()) } } }
                "repeats" -> take { repeats = json.nextBoolean() }
                else -> false
            }
        }
        return GradientLook(shape, stops, repeats)
    }

    private fun two() = tuple { number() to number() }

    private fun shape(): GradientShape {
        var found: GradientShape = GradientShape.Linear(0f, 0f, 0f, 0f)
        all { kind ->
            val all = HashMap<String, Pair<Float, Float>>()
            all { name -> take { all[name] = two() } }
            fun of(name: String) = all[name] ?: (0f to 0f)
            found = if (kind == "radial") {
                val (x, y) = of("center")
                val (radiusX, radiusY) = of("radius")
                GradientShape.Radial(x, y, radiusX, radiusY)
            } else {
                val (fromX, fromY) = of("from")
                val (toX, toY) = of("to")
                GradientShape.Linear(fromX, fromY, toX, toY)
            }
            true
        }
        return found
    }

    private fun picture(): ImageLook {
        var id = 0L
        var tint = Four.all(1f)
        var parts = emptyList<Part>()
        all { name ->
            when (name) {
                "id" -> take { id = id() }
                "tint" -> take { tint = four() }
                "parts" -> take { parts = list { tuple { Part(four(), four()) } } }
                else -> false
            }
        }
        return ImageLook(id, tint, parts)
    }

    private fun letters(): DrawnText {
        var content = ""
        var below = emptyList<Mark>()
        var runs = emptyList<GlyphRun>()
        var pictures = emptyList<TextPicture>()
        var above = emptyList<Mark>()
        var shadow: TextShadow? = null
        all { name ->
            when (name) {
                "content" -> take { content = json.nextString() }
                "below" -> take { below = list { mark() } }
                "runs" -> take { runs = list { run() } }
                "pictures" -> take {
                    pictures = list { tuple { TextPicture(id(), Part(four(), four())) } }
                }
                "above" -> take { above = list { mark() } }
                "shadow" -> take {
                    shadow = tuple {
                        val (x, y) = two()
                        TextShadow(x, y, four())
                    }
                }
                else -> false
            }
        }
        return DrawnText(content, below, runs, pictures, above, shadow)
    }

    private fun mark(): Mark {
        var rect = Four.ZERO
        var color = Four.ZERO
        var radius = 0f
        all { name ->
            when (name) {
                "rect" -> take { rect = four() }
                "color" -> take { color = four() }
                "radius" -> take { radius = number() }
                else -> false
            }
        }
        return Mark(rect, color, radius)
    }

    private fun run(): GlyphRun {
        var font = 0L
        var size = 0f
        var color = Four.ZERO
        var glyphs = IntArray(32)
        var places = FloatArray(64)
        var count = 0
        all { name ->
            when (name) {
                "font" -> take { font = id() }
                "size" -> take { size = number() }
                "color" -> take { color = four() }
                "glyphs" -> take {
                    json.beginArray()
                    while (json.hasNext()) {
                        if (count == glyphs.size) {
                            glyphs = glyphs.copyOf(2 * count)
                            places = places.copyOf(4 * count)
                        }
                        tuple {
                            glyphs[count] = json.nextInt()
                            places[2 * count] = number()
                            places[2 * count + 1] = number()
                        }
                        count += 1
                    }
                    json.endArray()
                }
                else -> false
            }
        }
        return GlyphRun(font, size, color, glyphs.copyOf(count), places.copyOf(2 * count))
    }
}
