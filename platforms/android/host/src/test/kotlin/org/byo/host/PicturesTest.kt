package org.byo.host

import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.Paint
import android.graphics.Typeface
import android.graphics.text.TextRunShaper
import androidx.activity.compose.setContent
import org.byo.host.engine.NewFont
import org.json.JSONArray
import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import java.nio.ByteBuffer

/** Draws with Android's own drawing. With BYO_PICTURES, the pictures are written into that folder, to look at them. */
@RunWith(RobolectricTestRunner::class)
class PicturesTest {
    @get:Rule
    internal val onScreen = OnScreen()
    private val activity get() = onScreen.activity
    private val said = Said()
    private val session = sessionWith(said, materialSymbols)
    private val screen = Screen(session).also { screen -> session.onFrame = screen::take }

    private fun show(name: String, isDark: Boolean, vararg frames: String): Bitmap {
        activity.setContent { ScreenView(screen, session, isDark, Nobody) }
        for (frame in frames) {
            said.waiting += frame
            session.update()
            onScreen.settle()
        }
        val view = activity.window.decorView
        val picture = Bitmap.createBitmap(view.width, view.height, Bitmap.Config.ARGB_8888)
        view.draw(Canvas(picture))
        picture.keep(name)
        return picture
    }

    private val scale get() = activity.resources.displayMetrics.density

    private fun Bitmap.at(x: Number, y: Number) = getPixel((x.toFloat() * scale).toInt(), (y.toFloat() * scale).toInt())

    /** As our text engine would place them, in the font of the system */
    private fun text(content: String, size: Float, color: String): JSONObject {
        val paint = Paint().apply {
            textSize = size
            typeface = Typeface.DEFAULT
        }
        val glyphs = TextRunShaper.shapeTextRun(content, 0, content.length, 0, content.length, 0f, size, false, paint)
        val font = glyphs.getFont(0)
        val buffer = font.buffer
        session.assets.put(NewFont(7, font.ttcIndex, "Roboto", font.axes.orEmpty().map { it.tag to it.styleValue }), buffer)
        val all = (0..<glyphs.glyphCount()).map {
            JSONArray(listOf(glyphs.getGlyphId(it), glyphs.getGlyphX(it).toDouble(), glyphs.getGlyphY(it).toDouble()))
        }
        val run = JSONObject(mapOf("font" to 7, "size" to size, "color" to JSONArray(color), "glyphs" to JSONArray(all)))
        return JSONObject(mapOf("content" to content, "runs" to JSONArray(listOf(run))))
    }

    @Test
    fun boxes() {
        val made = Made(411, 891)
        made.box(listOf(0, 0, 411, 891), """{"background":[0.93,0.93,0.95,1]}""")
        val shadow = """{"color":[0,0,0,0.35],"x":0,"y":4,"blur":12,"spread":0}"""
        made.box(listOf(20, 20, 80, 80), """{"background":[1,1,1,1],"shadows":[$shadow]}""", more = mapOf("radii" to JSONArray("[16,16,16,16]")))
        // One can see through it, but there is no shadow below it.
        made.box(listOf(120, 20, 80, 80), """{"background":[1,0,0,0.3],"shadows":[$shadow]}""", more = mapOf("radii" to JSONArray("[40,0,40,0]")))
        made.box(listOf(220, 20, 80, 80), """{"background":[1,1,1,1],"border":[2,2,2,2],"border_colors":[[0,0,1,1],[0,0,1,1],[0,0,1,1],[0,0,1,1]]}""", more = mapOf("radii" to JSONArray("[12,12,12,12]")))
        made.box(listOf(320, 20, 80, 80), """{"background":[1,1,1,1],"border":[4,8,12,16],"border_colors":[[1,0,0,1],[0,0.6,0,1],[0,0,1,1],[1,0.7,0,1]]}""")
        val stops = """[[0,[1,0,0,1]],[0.5,[1,1,0,1]],[1,[0,0,1,1]]]"""
        made.box(listOf(20, 120, 80, 80), """{"gradients":[{"shape":{"linear":{"from":[0,0],"to":[80,80]}},"stops":$stops,"repeats":false}]}""")
        made.box(listOf(120, 120, 80, 80), """{"gradients":[{"shape":{"radial":{"center":[40,40],"radius":[40,20]}},"stops":$stops,"repeats":false}]}""")
        made.box(listOf(220, 120, 80, 80), """{"gradients":[{"shape":{"linear":{"from":[0,0],"to":[20,0]}},"stops":[[0,[1,1,1,1]],[0.5,[1,1,1,1]],[0.5,[0,0,0,1]],[1,[0,0,0,1]]],"repeats":true}]}""")
        made.box(listOf(320, 120, 80, 80), """{"gradients":[{"shape":{"linear":{"from":[0,0],"to":[0,80]}},"stops":[[0,[0,0,0,1]],[1,[0,0,0,0]]],"repeats":false}],"outlines":[{"color":[0,0.5,1,1],"width":3,"is_inside":false}]}""", more = mapOf("radii" to JSONArray("[20,20,20,20]")))
        val rings = """[[[1,1,1,1],[0.2,0.2,0.2,1],false],[[0.9,0.9,0.9,1],[0.5,0.5,0.5,1],false]]"""
        made.box(listOf(20, 220, 80, 30), """{"background":[0.75,0.75,0.75,1],"rings":$rings}""")
        made.box(listOf(120, 220, 80, 30), """{"background":[0.75,0.75,0.75,1],"rings":[[[0,0,0,1],[0,0,0,1],true]]}""")
        made.box(listOf(220, 220, 80, 30), """{"background":[0.75,0.75,0.75,1],"rings":$rings}""", more = mapOf("radii" to JSONArray("[15,15,15,15]")))
        // What is in it is cut off at its corners, half of it is faded, and it is turned.
        val clip = made.box(
            listOf(20, 280, 120, 120), """{"background":[1,1,1,1],"border":[4,4,4,4],"border_colors":[[0,0,0,1],[0,0,0,1],[0,0,0,1],[0,0,0,1]]}""",
            more = mapOf("radii" to JSONArray("[30,30,30,30]"), "clips" to JSONArray("[true,true]"), "clips_corners" to true),
        )
        made.box(listOf(-10, 60, 140, 80), """{"background":[0,0.6,0.3,1]}""", clip)
        val faded = made.nothing(listOf(160, 280, 100, 100), more = mapOf("opacity" to 0.5))
        made.box(listOf(0, 0, 70, 70), """{"background":[1,0,0,1]}""", faded)
        made.box(listOf(30, 30, 70, 70), """{"background":[0,0,1,1]}""", faded)
        made.box(listOf(300, 300, 80, 40), """{"background":[0.5,0,0.5,1]}""", more = mapOf("transform" to JSONArray("[0.866,0.5,-0.5,0.866]")))
        // Nine parts of a picture, and one that is flipped and tinted
        val (a, b, c) = Triple("[0,0,2,2]", "[2,0,4,2]", "[6,0,2,2]")
        made.box(listOf(20, 420, 100, 20), """{"image":{"id":3,"tint":[1,1,1,1],"parts":[[$a,[0,0,20,20]],[$b,[20,0,60,20]],[$c,[80,0,20,20]]]}}""")
        made.box(listOf(140, 420, 100, 20), """{"image":{"id":3,"tint":[1,0.5,0.5,0.8],"parts":[[[8,0,-8,8],[0,0,100,20]]]}}""")
        val shown = text("Glyphs: Ähnlich, 12.5 €", 20f, "[0.1,0.1,0.3,1]")
        shown.put("below", JSONArray("""[{"rect":[0,0,70,26],"color":[1,0.9,0.3,1],"radius":4}]"""))
        shown.put("above", JSONArray("""[{"rect":[72,2,2,22],"color":[1,0,0,1],"radius":1}]"""))
        shown.put("shadow", JSONArray("""[[1,1],[1,1,1,1]]"""))
        made.text(listOf(20, 460, 300, 26), shown)
        val pixels = ByteBuffer.allocateDirect(8 * 8 * 4)
        for (at in 0..<64) {
            val x = at % 8
            pixels.put(if (x < 2) -1 else 0).put(if (x in 2..5) -1 else 0).put(if (x > 5) -1 else 0).put(-1)
        }
        pixels.flip()
        session.assets.put(3, 8, 8, pixels)
        val picture = show("boxes", false, made.frame())
        assertEquals(Color.WHITE, picture.at(60, 60))
        assertTrue("a shadow", Color.red(picture.at(60, 104)) < 225)
        // 30% red on top of what is below it
        assertEquals("no shadow in it", 166, Color.green(picture.at(160, 60)), 2)
        assertEquals(Color.RED, picture.at(360, 22))
        assertEquals("left", Color.rgb(255, 179, 0), picture.at(325, 60))
        assertEquals("cut off at the corner", Color.rgb(237, 237, 242), picture.at(23, 397))
        assertEquals(Color.rgb(0, 153, 77), picture.at(80, 380))
        assertEquals("half of the red one", 246, Color.red(picture.at(165, 285)), 2)
        assertEquals("the blue one only", 118, Color.red(picture.at(210, 330)), 2)
        assertEquals("one part", Color.GREEN, picture.at(60, 430))
        assertEquals("the mark", Color.RED, picture.at(93, 470))
    }

    private fun assertEquals(why: String, expected: Int, found: Int, by: Int) =
        assertTrue("$why: $expected $found", found in expected - by..expected + by)

    private fun controls(): String {
        val made = Made(411, 891)
        val options = "options" to "a=One\nb=Two\nc=Three"
        // The bar is higher than what is in it, as on a phone, where it goes on below the clock.
        made.widget("toolbar", listOf(0, 0, 411, 110), "title" to "Controls", "back" to "Back").let { bar ->
            val row = made.nothing(listOf(148, 0, 251, 56), bar)
            made.widget("button", listOf(211, 8, 40, 40), "toolbar" to "", "icon" to "sf:magnifyingglass", "label" to "Find", parent = row)
        }
        made.widget("button", listOf(20, 70, 80, 40), "label" to "Save", "variant" to "primary")
        made.widget("button", listOf(110, 70, 90, 40), "label" to "Cancel")
        made.widget("button", listOf(210, 70, 80, 40), "label" to "Delete", "variant" to "danger")
        made.widget("button", listOf(300, 70, 80, 40), "label" to "Plain", "variant" to "plain")
        made.widget("button", listOf(20, 120, 80, 40), "label" to "Held", "pressed" to "")
        made.widget("button", listOf(110, 120, 90, 40), "label" to "Focus", "icon" to "sf:plus", focus = true)
        made.widget("button", listOf(210, 120, 80, 40), "label" to "Off", "disabled" to "")
        made.widget("button", listOf(300, 120, 40, 40), "icon" to "sf:plus", "aria-label" to "Add", "variant" to "bubble")
        made.widget("button", listOf(350, 120, 40, 40), "icon" to "sf:plus", "aria-label" to "Add", "variant" to "bubble", "tone" to "accent")
        made.widget("checkbox", listOf(20, 170, 160, 40), "label" to "Wrap lines", "checked" to "")
        made.widget("checkbox", listOf(200, 170, 160, 40), "label" to "Some", "mixed" to "")
        made.widget("switch", listOf(20, 215, 52, 32), "label" to "", "checked" to "")
        made.widget("switch", listOf(90, 215, 52, 32), "label" to "")
        made.widget("radio-group", listOf(200, 210, 160, 120), options, "value" to "b")
        // One of these needs more than a third of it.
        val kinds = "options" to "a=Shares and funds\nb=Currencies\nc=Crypto"
        made.widget("segmented", listOf(20, 340, 371, 40), kinds, "value" to "a")
        made.widget("tabs", listOf(20, 390, 371, 48), options, "value" to "b")
        made.widget("select", listOf(20, 450, 180, 40), options, "value" to "c")
        made.widget("stepper", listOf(220, 450, 128, 40), "value" to "3", "text" to "3 px")
        made.widget("slider", listOf(20, 500, 180, 72), "label" to "Size", "text" to "40%", "value" to "40", "max" to "100")
        made.widget("slider", listOf(210, 500, 180, 72), "label" to "Balance", "from" to "0", "value" to "-20", "min" to "-50", "max" to "50")
        made.widget("progress-bar", listOf(20, 580, 180, 40), "label" to "Copying", "detail" to "60%", "value" to "0.6")
        made.widget("progress-bar", listOf(210, 580, 180, 40), "label" to "Failed", "value" to "0.3", "state" to "error")
        made.widget("text-frame", listOf(20, 635, 180, 48))
        made.widget("text-frame", listOf(210, 635, 180, 48), "search" to "")
        for ((index, label) in listOf("Inbox", "Sent").withIndex()) {
            val item = made.widget(
                "source-item", listOf(20, 700 + 50 * index, 371, 48), "label" to label, "icon" to "sf:tray",
                "count" to "3", if (index == 0) "selected" to "" else "badge" to "2",
            )
            made.nothing(listOf(16, 12, 24, 24), item, mapOf("slot" to "start"))
            made.nothing(listOf(52, 4, 303, 40), item, mapOf("slot" to "label"))
        }
        made.widget("tab-bar", listOf(0, 827, 411, 64), options, "value" to "a", "icons" to "sf:tray\nsf:star\nsf:gearshape", "badges" to "\n4\n")
        return made.frame()
    }

    @Test
    fun controlsInTheLight() {
        show("controls", false, controls())
    }

    @Test
    @Config(qualifiers = "+night")
    fun controlsInTheDark() {
        show("controls-dark", true, controls(), """{"is_dark":true}""")
    }

    @Test
    fun smallThings() {
        val made = Made(411, 200)
        made.widget("spinner", listOf(20, 20, 180, 24), "label" to "Loading", "size" to "sm")
        made.widget("spinner", listOf(210, 20, 180, 24), "label" to "Waiting", "paused" to "")
        made.widget("hyperlink", listOf(20, 60, 180, 24), "label" to "Website", "url" to "https://example.org")
        made.widget("hyperlink", listOf(210, 60, 180, 24), "url" to "https://example.org", "visited" to "")
        made.widget("hyperlink", listOf(20, 90, 180, 24), "label" to "Checksum", "variant" to "term")
        made.widget("hyperlink", listOf(210, 90, 180, 24), "label" to "Off", "disabled" to "")
        made.widget("text-frame", listOf(20, 130, 180, 48), "invalid" to "")
        made.widget("text-frame", listOf(210, 130, 180, 48), "invalid" to "", "focused" to "")
        show("small", false, made.frame())
    }

    @Test
    fun saysHowMuchSpaceTheTitleNeeds() {
        show("bar", false, controls())
        val room = said.told.map { it.toString() }.last { "\"room\",\"node\":3," in it }
        assertTrue(room, JSONObject(room).getDouble("start") > 40 + 60)
    }

    @Test
    fun fromRightToLeft() {
        val made = Made(411, 891)
        val rtl = "rtl" to "true"
        made.widget("toolbar", listOf(0, 0, 411, 56), "title" to "Title", "back" to "Back", rtl).let { bar ->
            val row = made.nothing(listOf(12, 0, 251, 56), bar)
            made.widget("button", listOf(0, 8, 40, 40), "toolbar" to "", "icon" to "sf:magnifyingglass", "label" to "Find", rtl, parent = row)
        }
        made.widget("checkbox", listOf(200, 70, 191, 40), "label" to "Lines", rtl)
        val item = made.widget("source-item", listOf(20, 120, 371, 48), "label" to "Inbox", "icon" to "sf:tray", "selected" to "", rtl)
        made.nothing(listOf(331, 12, 24, 24), item, mapOf("slot" to "start"))
        made.nothing(listOf(16, 4, 303, 40), item, mapOf("slot" to "label"))
        made.widget(
            "tab-bar", listOf(0, 827, 411, 64), "options" to "a=One\nb=Two\nc=Three", "value" to "a",
            "icons" to "sf:tray\nsf:star\nsf:gearshape", rtl,
        )
        val picture = show("right-to-left", false, made.frame())
        // Whether something is drawn there
        fun isDrawn(from: Int, to: Int, y: Int) =
            (from until to).any { x -> (y - 10 until y + 10).any { Color.luminance(picture.at(x, it)) < 0.5f } }
        assertTrue("the button to go back is at the right", isDrawn(322, 360, 28))
        assertTrue("then the title", isDrawn(265, 318, 28))
        assertTrue("the box", isDrawn(370, 391, 90))
        assertTrue("the icon of the row", isDrawn(350, 376, 144))
    }
}
