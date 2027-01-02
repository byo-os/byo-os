package org.byo.host

import org.byo.host.engine.Engine
import org.byo.host.engine.Four
import org.byo.host.engine.Frame
import org.byo.host.engine.Input
import org.byo.host.engine.Look
import org.byo.host.engine.Session
import org.byo.host.system.Symbols
import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertSame
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner

/** An engine that says what the test wants, and notes what it is told */
internal class Said(vararg frames: String) : Engine {
    val waiting = ArrayDeque(frames.toList())
    val told = ArrayList<Input>()

    override fun update() = waiting.removeFirstOrNull() ?: "{}"

    override fun send(input: Input) {
        told += input
    }

    override fun next() = -1L

    /** All since the last time, such as `press 61 checked=false` for a widget */
    fun words(): List<String> = told.map { input ->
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
    }.also { told.clear() }
}

internal fun sessionWith(engine: Engine, symbols: Symbols = Symbols(null)) =
    Session(engine, symbols).also { it.isReady = true }

@RunWith(RobolectricTestRunner::class)
class ValuesTest {
    private val first = """{"windows":[{"id":18446744073709551615,"title":"W","size":[300,200],"parent":null,"is_modal":false}],
        "changed":[{"id":18446744073709551615,"children":[2],"rect":[0,null,300,200],"opacity":1,"look":"nothing","new":[{}]},
        {"id":2,"slot":null,"children":[],"rect":[10,20,100,40],"parent":null,"opacity":1,"clips":[true,false],"radii":[1,2,3,4],
        "look":{"widget":{"name":"switch","props":{"label":"L"},"has_focus":false}}}]}"""

    @Test
    fun readsFrames() {
        val frame = Frame.read(first)
        assertEquals(-1L, frame.windows[0].id)
        assertEquals(Four(10f, 20f, 100f, 40f), frame.changed[1].rect)
        assertEquals("a number that is none", 0f, frame.changed[0].rect.b)
        assertEquals("switch", frame.changed[1].look.widget?.name)
        assertEquals(Look.Nothing, frame.changed[0].look)
        assertEquals("""{"type":"close","window":18446744073709551615}""", Input.close(-1).toString())
    }

    @Test
    fun keepsItemsAndAnswers() {
        val widget = { place: Int, props: String ->
            """{"changed":[{"id":2,"children":[],"rect":[$place,20,100,40],"opacity":1,
                "look":{"widget":{"name":"switch","props":{$props},"has_focus":false}}}]}"""
        }
        val session = sessionWith(Said(first, widget(11, "\"label\":\"L\""), widget(11, "\"label\":\"L\",\"checked\":\"\"")))
        session.update()
        val item = session.find(2)!!
        assertSame(item, session.find(-1)!!.front(20f, 30f))
        item.chosen = "true"
        session.update()
        assertEquals("it only moved", "true", item.chosen)
        session.update()
        assertNull("the daemon has answered", item.chosen)
        assertEquals(11f, item.place.a)
    }
}
