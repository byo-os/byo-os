package org.byo.host.engine

import android.graphics.Bitmap
import android.graphics.fonts.Font
import android.graphics.fonts.FontVariationAxis
import android.util.Log
import java.io.IOException
import java.nio.ByteBuffer

/** Pictures and fonts that the engine has given us */
internal class Assets {
    private val pictures = HashMap<Long, Bitmap>()
    private val fonts = HashMap<Long, Font>()

    fun picture(id: Long): Bitmap? = pictures[id]

    fun font(id: Long): Font? = fonts[id]

    fun take(new: NewImage) {
        if (new.width <= 0 || new.height <= 0) return
        val pixels = ByteBuffer.allocateDirect(new.width * new.height * 4)
        if (Native.image(new.id, pixels)) put(new.id, new.width, new.height, pixels)
    }

    /** `pixels` have red, green, blue and alpha, which is multiplied in. */
    fun put(id: Long, width: Int, height: Int, pixels: ByteBuffer) {
        val picture = Bitmap.createBitmap(width, height, Bitmap.Config.ARGB_8888)
        picture.copyPixelsFromBuffer(pixels)
        // Icons and photos are often drawn much smaller than they are.
        picture.setHasMipMap(true)
        pictures[id] = picture
    }

    fun drop(id: Long) {
        pictures.remove(id)
    }

    fun take(new: NewFont) {
        put(new, Native.font(new.id) ?: return)
    }

    fun put(new: NewFont, file: ByteBuffer) {
        val axes = new.axes.map { (tag, value) -> FontVariationAxis(tag, value) }
        try {
            val font = Font.Builder(file).setTtcIndex(new.index)
            if (axes.isNotEmpty()) font.setFontVariationSettings(axes.toTypedArray())
            fonts[new.id] = font.build()
        } catch (e: IOException) {
            Log.w(TAG, "the font “${new.family}” can't be read: $e")
        }
    }
}

/** What all of ours in the log has */
internal const val TAG = "byo"
