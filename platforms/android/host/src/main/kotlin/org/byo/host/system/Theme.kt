package org.byo.host.system

import android.content.Context
import android.content.res.Configuration
import androidx.compose.material3.ColorScheme
import androidx.compose.material3.ExperimentalMaterial3ExpressiveApi
import androidx.compose.material3.LocalContentColor
import androidx.compose.material3.MaterialExpressiveTheme
import androidx.compose.material3.MotionScheme
import androidx.compose.material3.dynamicDarkColorScheme
import androidx.compose.material3.dynamicLightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.platform.LocalContext
import org.byo.host.engine.Input

/** The colors that Android has made of the wallpaper, or that people have chosen */
internal fun colors(context: Context, isDark: Boolean): ColorScheme =
    if (isDark) dynamicDarkColorScheme(context) else dynamicLightColorScheme(context)

@OptIn(ExperimentalMaterial3ExpressiveApi::class)
@Composable
internal fun HostTheme(isDark: Boolean, symbols: Symbols, content: @Composable () -> Unit) {
    val scheme = colors(LocalContext.current, isDark)
    MaterialExpressiveTheme(scheme, MotionScheme.expressive()) {
        CompositionLocalProvider(
            LocalSymbols provides symbols,
            LocalContentColor provides scheme.onSurface,
            content = content,
        )
    }
}

internal val Configuration.isDark
    get() = uiMode and Configuration.UI_MODE_NIGHT_MASK == Configuration.UI_MODE_NIGHT_YES

/** What people have chosen in the system. With our own look, only whether it is dark matters. */
internal fun surroundings(context: Context, isNative: Boolean, isShownDark: Boolean): Input {
    val system = context.resources.configuration
    if (!isNative) return Input.surroundings(system.isDark, null, emptyMap())
    val scheme = colors(context, isShownDark)
    return Input.surroundings(system.isDark, hex(scheme.primary), palette(scheme) + ("font-size" to "${FONT_SIZE * system.fontScale}"))
}

/** That of `look.toml`, before people have made it larger */
private const val FONT_SIZE = 14

private fun hex(color: Color) = "#%06x".format(color.toArgb() and 0xffffff)

/** `ink` on top of this, as Material shows that something is pressed or a pointer is on it */
private fun Color.below(ink: Color, how: Float) = Color(
    red + (ink.red - red) * how, green + (ink.green - green) * how, blue + (ink.blue - blue) * how,
)

/** By the names that our themes have for them, see look.toml */
private fun palette(scheme: ColorScheme): Map<String, String> = mapOf(
    "surface" to scheme.surface,
    "raised" to scheme.surfaceContainer,
    "field" to scheme.surface,
    "titlebar" to scheme.surface,
    "titlebar-inactive" to scheme.surface,
    "tooltip" to scheme.inverseSurface,
    "on-tooltip" to scheme.inverseOnSurface,
    "hover" to scheme.surfaceContainerHigh,
    "control" to scheme.surfaceContainerHighest,
    "control-hover" to scheme.surfaceContainerHighest.below(scheme.onSurface, 0.08f),
    "control-pressed" to scheme.surfaceContainerHighest.below(scheme.onSurface, 0.1f),
    "control-line" to scheme.outlineVariant,
    "line" to scheme.outlineVariant,
    "line-faint" to scheme.surface.below(scheme.outlineVariant, 0.5f),
    "line-strong" to scheme.outline,
    "fg" to scheme.onSurface,
    "fg-muted" to scheme.onSurfaceVariant,
    "fg-faint" to scheme.outline,
    "on-titlebar" to scheme.onSurface,
    "on-titlebar-inactive" to scheme.outline,
    "selected" to scheme.secondaryContainer,
    "selected-inactive" to scheme.surfaceContainerHighest,
    "highlight" to scheme.surfaceContainerHighest,
    "accent" to scheme.primary,
    "accent-hover" to scheme.primary.below(scheme.onPrimary, 0.08f),
    "accent-pressed" to scheme.primary.below(scheme.onPrimary, 0.1f),
    "on-accent" to scheme.onPrimary,
    "accent-light" to scheme.primaryContainer,
    "danger" to scheme.error,
    "danger-hover" to scheme.error.below(scheme.onError, 0.08f),
    "danger-pressed" to scheme.error.below(scheme.onError, 0.1f),
    "on-danger" to scheme.onError,
).mapValues { (_, color) -> hex(color) }
