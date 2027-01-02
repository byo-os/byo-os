package org.byo.host.widgets

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextFieldDefaults
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import org.byo.host.engine.Widget

/** What is around the text of a field. The text daemon draws all that is in it. */
@Composable
internal fun TextFrameWidget(widget: Widget) {
    val scheme = MaterialTheme.colorScheme
    val variant = widget.text("variant")
    val isSearch = widget.has("search") || variant == "bubble"
    when {
        variant == "inline" -> Box(Modifier.background(scheme.surfaceContainerHighest, MaterialTheme.shapes.extraSmall))
        // As a SearchBar
        isSearch -> Box(
            Modifier.alpha(if (widget.isEnabled) 1f else 0.38f).background(scheme.surfaceContainerHigh, CircleShape),
        )
        else -> OutlinedTextFieldDefaults.Container(
            enabled = widget.isEnabled,
            isError = widget.has("invalid"),
            interactionSource = states(widget),
            shape = MaterialTheme.shapes.small,
        )
    }
}
