package org.byo.host.engine

import android.content.Context
import java.nio.ByteBuffer

/** What `libbyo_app.so` has in it, as in platforms/android/src/bridge.rs. All of it belongs to the main thread, and texts are in UTF-8. */
internal object Native {
    /** From any thread: there is something to do. */
    @Volatile
    var onWake: () -> Unit = {}

    /** From any thread: all programs have ended, with this code. */
    @Volatile
    var onEnd: (Int) -> Unit = {}

    /** During an update: how large a widget wants to be */
    var onMeasure: (ByteArray) -> Measured = { Measured.NONE }

    /** `native` or `byo` */
    external fun look(): String

    /** Libraries that talk to the system by themselves, such as for sound, need this before [start]. */
    external fun attach(context: Context)

    /** `types` are those of platforms/WIDGETS.md, with spaces between them, and `arguments` have a zero between them. */
    external fun start(types: ByteArray, font: ByteArray, arguments: ByteArray): Boolean

    /** The next frame, or nothing if the engine is broken */
    external fun update(): ByteArray?

    external fun input(json: ByteArray): Boolean

    /** In how many milliseconds it needs an update by itself, or -1 */
    external fun next(): Long

    external fun isOver(): Boolean

    /** Writes the pixels of a new image into a direct buffer that is exactly as large, once. */
    external fun image(id: Long, to: ByteBuffer): Boolean

    /** The file of a font, which stays where it is */
    external fun font(id: Long): ByteBuffer?

    @JvmStatic
    private fun wake() = onWake()

    @JvmStatic
    private fun ended(code: Int) = onEnd(code)

    @JvmStatic
    private fun measure(asked: ByteArray): FloatArray = onMeasure(asked).numbers()
}

/** How large a widget wants to be, in units of the layout. If it can be less wide, `least` says how much. */
internal data class Measured(val width: Float, val height: Float, val least: Float? = null) {
    fun numbers() = floatArrayOf(width, height, least ?: -1f, 0f, 0f, 0f, 0f)

    companion object {
        val NONE = Measured(0f, 0f)
    }
}
