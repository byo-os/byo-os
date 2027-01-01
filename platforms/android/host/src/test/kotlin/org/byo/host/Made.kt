package org.byo.host

import org.json.JSONArray
import org.json.JSONObject

/** Frames as the engine would make them */
internal class Made(private val width: Int, private val height: Int) {
    private val elements = ArrayList<JSONObject>()
    private val top = JSONArray()
    private var count = 1L

    private fun element(rect: List<Number>, look: Any, parent: JSONObject?, more: Map<String, Any>): JSONObject {
        count += 1
        val made = JSONObject(more + mapOf("id" to count, "rect" to JSONArray(rect), "look" to look, "children" to JSONArray()))
        (parent?.getJSONArray("children") ?: top).put(count)
        elements += made
        return made
    }

    fun box(rect: List<Number>, look: String, parent: JSONObject? = null, more: Map<String, Any> = emptyMap()) =
        element(rect, JSONObject().put("box", JSONObject(look)), parent, more)

    fun nothing(rect: List<Number>, parent: JSONObject? = null, more: Map<String, Any> = emptyMap()) =
        element(rect, "nothing", parent, more)

    fun text(rect: List<Number>, look: JSONObject, parent: JSONObject? = null) =
        element(rect, JSONObject().put("text", look), parent, emptyMap())

    fun widget(name: String, rect: List<Number>, vararg props: Pair<String, String>, parent: JSONObject? = null, slot: String? = null, focus: Boolean = false) =
        element(
            rect,
            JSONObject().put("widget", JSONObject().put("name", name).put("props", JSONObject(mapOf(*props))).put("has_focus", focus)),
            parent, if (slot == null) emptyMap() else mapOf("slot" to slot),
        )

    fun frame(more: Map<String, Any> = emptyMap()): String {
        val root = JSONObject(mapOf("id" to 1, "rect" to JSONArray(listOf(0, 0, width, height)), "children" to top, "look" to "nothing"))
        val window = mapOf("id" to 1, "title" to "Test", "size" to JSONArray(listOf(width, height)), "is_modal" to false)
        return JSONObject(
            mapOf("windows" to JSONArray(listOf(JSONObject(window))), "changed" to JSONArray(listOf(root) + elements)) + more,
        ).toString()
    }
}
