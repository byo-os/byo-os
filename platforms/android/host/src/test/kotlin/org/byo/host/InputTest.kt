package org.byo.host

import android.graphics.Bitmap
import android.graphics.Canvas
import android.os.SystemClock
import android.view.MotionEvent
import android.view.View
import android.view.inspector.WindowInspector
import androidx.activity.compose.setContent
import org.byo.host.engine.Input
import org.byo.host.engine.Key
import org.byo.host.input.Connection
import org.byo.host.input.Typed
import org.json.JSONArray
import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner

@RunWith(RobolectricTestRunner::class)
class InputTest {
    @get:Rule
    internal val onScreen = OnScreen()
    private val said = Said()
    private val session = sessionWith(said, materialSymbols)
    private val screen = Screen(session).also { screen -> session.onFrame = screen::take }

    private fun show(vararg frames: String) {
        onScreen.activity.setContent { ScreenView(screen, session, false, Nobody) }
        frames.forEach(::next)
        screen.isActive = true
        said.told.clear()
    }

    private fun next(frame: String) {
        said.waiting += frame
        session.update()
        onScreen.settle()
    }

    private val windows: List<View> get() = WindowInspector.getGlobalWindowViews()

    private fun touch(action: Int, x: Int, y: Int, view: View = onScreen.activity.window.decorView) {
        val scale = view.resources.displayMetrics.density
        val now = SystemClock.uptimeMillis()
        val event = MotionEvent.obtain(now, now, action, x * scale, y * scale, 0)
        event.source = android.view.InputDevice.SOURCE_TOUCHSCREEN
        view.dispatchTouchEvent(event)
        event.recycle()
        onScreen.settle()
    }

    private fun tap(x: Int, y: Int, view: View = onScreen.activity.window.decorView) {
        touch(MotionEvent.ACTION_DOWN, x, y, view)
        touch(MotionEvent.ACTION_UP, x, y, view)
    }

    private fun View.keep(name: String) {
        val picture = Bitmap.createBitmap(width, height, Bitmap.Config.ARGB_8888)
        draw(Canvas(picture))
        picture.keep(name)
    }

    /** What was said about something since the last time, without where it is */
    private fun told(): List<String> = said.told.map { input ->
        val all = JSONObject(input.toString())
        when (val type = all.getString("type")) {
            "touch" -> "${all.getString("phase")} ${all.getInt("x")} ${all.getInt("y")}"
            "widget" -> {
                val props = all.getJSONArray("props")
                val words = (0..<props.length()).map(props::getJSONArray).filter { it.getString(0) != "from" }
                (listOf(all.getString("event"), all.getString("node")) + words.map { "${it[0]}=${it[1]}" }).joinToString(" ")
            }
            else -> type
        }
    }.also { said.told.clear() }

    private fun content(): Made {
        val made = Made(411, 891)
        made.box(listOf(0, 0, 411, 300), """{"background":[1,1,1,1]}""")
        made.widget("button", listOf(20, 320, 80, 40), "label" to "OK")
        made.widget("switch", listOf(20, 400, 52, 32), "label" to "")
        made.widget("slider", listOf(20, 500, 200, 44), "value" to "0", "max" to "100", "label" to "")
        made.widget("select", listOf(20, 600, 200, 40), "options" to "a=One\n-\nb=Two", "value" to "a")
        return made
    }

    @Test
    fun fingers() {
        show(content().frame())
        tap(50, 50)
        assertEquals(listOf("start 50 50", "end 50 50"), told())
        tap(50, 340)
        assertEquals(listOf("press 3"), told())
        tap(40, 415)
        assertEquals(listOf("change 4 checked=true"), told())
        // What a button is in scrolls, and the button isn't pressed.
        touch(MotionEvent.ACTION_DOWN, 50, 340)
        touch(MotionEvent.ACTION_MOVE, 50, 300)
        touch(MotionEvent.ACTION_UP, 50, 300)
        assertEquals(listOf("start 50 340", "move 50 300", "end 50 300"), told())
        // The slider is dragged itself.
        touch(MotionEvent.ACTION_DOWN, 30, 522)
        touch(MotionEvent.ACTION_MOVE, 120, 522)
        touch(MotionEvent.ACTION_UP, 120, 522)
        val all = told()
        assertTrue("$all", all.size > 1 && all.dropLast(1).all { it.startsWith("input 5 value=") })
        assertTrue("$all", all.last().startsWith("change 5 value="))
        // The system has taken it.
        touch(MotionEvent.ACTION_DOWN, 50, 50)
        touch(MotionEvent.ACTION_CANCEL, 50, 50)
        assertEquals(listOf("start 50 50", "cancel 50 50"), told())
    }

    @Test
    fun selects() {
        show(content().frame())
        tap(50, 620)
        assertEquals(2, windows.size)
        val menu = windows.last()
        menu.keep("select")
        tap(60, 78, menu)
        assertEquals(listOf("change 6 value=b"), told())
        onScreen.settle()
        assertEquals(1, windows.size)
    }

    private fun entry(id: Int, vararg props: Pair<String, String>, items: List<JSONObject> = emptyList()) =
        JSONObject(mapOf("id" to id, "props" to JSONObject(mapOf(*props)), "items" to JSONArray(items)))

    @Test
    fun menus() {
        val items = JSONArray(
            listOf(
                entry(51, "label" to "New Note", "icon" to "sf:plus"), entry(52, "label" to "Pinned", "checked" to "", "type" to "checkbox"),
                entry(53, "type" to "separator"), entry(54, "label" to "Sort By", "submenu" to ""),
                entry(55, "label" to "Delete", "danger" to ""),
            ),
        )
        val menu = JSONObject(mapOf("id" to 50, "window" to 1, "is_bar" to false, "at" to JSONArray("[100,100,80,40]"), "props" to JSONObject(), "items" to items))
        show(content().frame(), """{"menus":[$menu]}""")
        assertEquals(2, windows.size)
        windows.last().keep("menu")
        tap(60, 128, windows.last())
        assertEquals(listOf("open-menu 54"), told())
        menu.put("items", JSONArray(listOf(entry(54, "label" to "Sort By", "submenu" to "", items = listOf(entry(56, "label" to "Name"))))))
        next("""{"menus":[$menu]}""")
        windows.last().keep("submenu")
        tap(60, 78, windows.last())
        assertEquals(listOf("press 56", "close 50"), told())
        next("""{"menus_gone":[50]}""")
        assertEquals(1, windows.size)
    }

    @Test
    fun questions() {
        val dialog = JSONObject(
            mapOf(
                "id" to 60, "window" to 1, "kind" to "alert",
                "props" to JSONObject(mapOf("title" to "Delete “Plan”?", "text" to "You can’t undo this action.", "check" to "Don’t ask again")),
                "items" to JSONArray(listOf(entry(61, "label" to "Delete", "danger" to ""), entry(62, "label" to "Cancel", "cancel" to "", "default" to ""))),
            ),
        )
        show(content().frame(), """{"dialogs":[$dialog]}""")
        assertEquals(2, windows.size)
        val question = windows.last()
        question.keep("question")
        // Delete is at the end, with Cancel before it.
        val scale = question.resources.displayMetrics.density
        tap((question.width / scale).toInt() - 60, (question.height / scale).toInt() - 48, question)
        assertEquals(listOf("press 61 checked=false", "focus"), told())
        assertEquals(1, windows.size)
    }

    @Test
    fun sheets() {
        val sheet = """{"windows":[{"id":70,"title":"New Folder","size":[400,300],"parent":1,"is_modal":true}],"changed":[
            {"id":70,"children":[71],"rect":[0,0,411,300],"look":"nothing"},
            {"id":71,"children":[],"rect":[20,20,371,60],"look":{"box":{"background":[0,0.5,1,1]}}}]}"""
        show(content().frame(), sheet)
        onScreen.activity.window.decorView.keep("sheet")
        tap(50, 891 - 300 + 40)
        assertEquals(listOf("start 50 40", "end 50 40"), told().filter { ' ' in it })
        tap(50, 50)
        assertEquals(listOf("close"), told())
        assertTrue(screen.canGoBack)
        next("""{"closed":[70]}""")
        assertEquals(1, screen.panes.size)
    }

    @Test
    fun typing() {
        val all = ArrayList<String>()
        val typed = object : Typed {
            override fun send(input: Input) {
                val json = JSONObject(input.toString())
                all += "${json.getString("type")} ${json.getString("text")} ${json.opt("caret")}"
            }

            override fun press(key: Key) {
                all += key.key
            }

            override fun key(event: android.view.KeyEvent) {}
        }
        val connection = Connection(View(onScreen.activity), typed)
        connection.setComposingText("か😀", 1)
        connection.commitText("蚊", 1)
        connection.commitText("\n", 1)
        connection.deleteSurroundingText(2, 0)
        connection.setComposingText("a", 1)
        connection.finishComposingText()
        assertEquals(listOf("compose か😀 2", "text 蚊 null", "Enter", "Backspace", "Backspace", "compose a 1", "text a null"), all)
    }
}
