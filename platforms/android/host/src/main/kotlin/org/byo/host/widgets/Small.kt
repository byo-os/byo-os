package org.byo.host.widgets

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.size
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.LocalContentColor
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.ripple
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import org.byo.host.engine.Widget

/** Something goes on, and may have a label next to it. */
@Composable
internal fun SpinnerWidget(widget: Widget) {
    val (size, line) = when (widget.text("size")) {
        "sm" -> 16.dp to 2.dp
        "lg" -> 36.dp to 4.dp
        "xl" -> 48.dp to 4.dp
        else -> 20.dp to 2.5.dp
    }
    Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
        val modifier = Modifier.size(size).semantics { contentDescription = widget.spoken }
        if (widget.has("paused")) {
            // A part of the circle that stands still
            CircularProgressIndicator({ 0.25f }, modifier, MaterialTheme.colorScheme.outline, line)
        } else {
            CircularProgressIndicator(modifier, strokeWidth = line)
        }
        val label = widget.text("label")
        if (label.isNotEmpty()) {
            Text(
                label, Modifier.clearAndSetSemantics {}, maxLines = 1, overflow = TextOverflow.Ellipsis,
                style = MaterialTheme.typography.bodyLarge,
            )
        }
    }
}

/** Words that lead somewhere, which only the app opens, or that are explained */
@Composable
internal fun LinkWidget(widget: Widget, act: Act) {
    val scheme = MaterialTheme.colorScheme
    val label = widget.props["label"] ?: widget.text("url")
    val color = when {
        !widget.isEnabled -> scheme.onSurface.copy(alpha = 0.38f)
        widget.text("variant") == "term" -> LocalContentColor.current
        widget.has("visited") -> scheme.tertiary
        else -> scheme.primary
    }
    Text(
        label,
        Modifier
            .clickable(states(widget), ripple(), widget.isEnabled) { act.press() }
            .semantics { widget.props["aria-label"]?.let { contentDescription = it } },
        color, maxLines = 1, overflow = TextOverflow.Ellipsis, textDecoration = TextDecoration.Underline,
        style = MaterialTheme.typography.bodyLarge,
    )
}
