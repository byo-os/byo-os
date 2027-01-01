package org.byo.host.system

import androidx.compose.runtime.Composable
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.graphics.vector.PathParser
import androidx.compose.ui.unit.dp
import java.io.File
import java.io.IOException

/** Material Symbols for the icons of controls, by our names for them. Everything else that has icons gets pictures from the engine. */
internal class Symbols(private val folder: File?) {
    private val known = HashMap<String, ImageVector?>()

    /** The first that there is, of names such as `sf:xmark fd:window-close` */
    fun find(names: String): ImageVector? = names.split(' ').firstNotNullOfOrNull { name ->
        if (name.startsWith("sf:")) named(name.removePrefix("sf:")) else null
    }

    fun named(name: String): ImageVector? = known.getOrPut(name) { read(name) }

    private fun read(name: String): ImageVector? {
        if (folder == null || !isName.matches(name)) return null
        val svg = try {
            File(folder, "$name.svg").readText()
        } catch (_: IOException) {
            return null
        }
        val path = shape.find(svg)?.groupValues?.get(1) ?: return null
        // They go from -960 to 0.
        return ImageVector.Builder(name, 24.dp, 24.dp, SIZE, SIZE)
            .addGroup(translationY = SIZE)
            .addPath(PathParser().parsePathString(path).toNodes(), fill = SolidColor(Color.Black))
            .clearGroup()
            .build()
    }

    private companion object {
        const val SIZE = 960f
        val isName = Regex("[a-z0-9][a-z0-9._-]*")
        val shape = Regex("<path[^>]* d=\"([^\"]+)\"")
    }
}

internal val LocalSymbols = staticCompositionLocalOf { Symbols(null) }

/** One that a control has by itself */
@Composable
internal fun symbol(name: String): ImageVector? = LocalSymbols.current.named(name)
