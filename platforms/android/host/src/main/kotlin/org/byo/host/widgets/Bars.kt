package org.byo.host.widgets

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.WindowInsetsSides
import androidx.compose.foundation.layout.absoluteOffset
import androidx.compose.foundation.layout.asPaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.foundation.layout.only
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.Badge
import androidx.compose.material3.BadgedBox
import androidx.compose.material3.ExperimentalMaterial3ExpressiveApi
import androidx.compose.material3.Icon
import androidx.compose.material3.LocalContentColor
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ShortNavigationBar
import androidx.compose.material3.ShortNavigationBarItem
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.AbsoluteAlignment
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.collapse
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.disabled
import androidx.compose.ui.semantics.expand
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.onClick
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import org.byo.host.engine.Four
import org.byo.host.engine.Input
import org.byo.host.engine.Item
import org.byo.host.engine.Look
import org.byo.host.engine.Widget
import org.byo.host.engine.click
import org.byo.host.system.LocalSymbols
import org.byo.host.system.symbol
import kotlin.math.max

private fun back(name: String, isRtl: Boolean) =
    Widget("button", mapOf("toolbar" to "", "icon" to if (isRtl) "sf:arrow.right" else "sf:arrow.left", "label" to name))

/** The button to go back and the title, at the start. What the app has in it begins after that. */
@Composable
internal fun ToolbarWidget(widget: Widget, item: Item) {
    val title = widget.text("title")
    val isBack = widget.has("back")
    if (!isBack && title.isEmpty()) return
    val density = LocalDensity.current.density
    var width by remember { mutableFloatStateOf(0f) }
    val row = item.children.firstOrNull() ?: return
    val (x, y, inside, height) = row.rect
    val room = if (width > 0f) width + GAP else 0f
    val isRtl = widget.has("rtl")
    // Our layout has left space before the row, so this also follows if something covers the top of the window.
    val left = if (isRtl) x + inside + GAP else x - room
    val isThere = if (isRtl) x + inside + room <= item.rect.c else left >= 0f
    LaunchedEffect(row, room) { item.session?.send(Input.room(row.id, room)) }
    SideEffect { item.ownButton = if (isBack) Four(if (isRtl) x + inside + room - BUTTON else left, y, BUTTON, height) else null }
    DisposableEffect(row) {
        onDispose {
            item.ownButton = null
            item.session?.send(Input.room(row.id, 0f))
        }
    }
    // The title takes what nothing else needs.
    val taken = row.children.filter { it.look != Look.Nothing || it.children.isNotEmpty() }
        .sumOf { it.rect.c.toDouble() }.toFloat()
    val most = room + inside - GAP - (if (isBack) BUTTON + GAP else 0f)
    // The bar is often higher than its row, as it also goes below that of the system.
    Box(Modifier.fillMaxSize(), AbsoluteAlignment.TopLeft) {
        Row(
            // It isn't there until the space for it is.
            Modifier.absoluteOffset(left.dp, y.dp).height(height.dp).alpha(if (isThere) 1f else 0f),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Row(
                Modifier.onSizeChanged { width = it.width / density },
                horizontalArrangement = Arrangement.spacedBy(GAP.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                if (isBack) Box(Modifier.size(BUTTON.dp)) { ButtonWidget(back(widget.text("back"), isRtl), Act(item, "back")) }
                if (title.isNotEmpty()) {
                    Text(
                        title,
                        Modifier.widthIn(max = max(most - taken, most / 3).coerceAtLeast(0f).dp).semantics { heading() },
                        maxLines = 1, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.titleLarge,
                    )
                }
            }
        }
    }
}

private const val GAP = 8f
private const val BUTTON = 40f

/** The tabs at the bottom, with what the system has there below them. Pages go on below it, as it is one of the things that cover them. */
@OptIn(ExperimentalMaterial3ExpressiveApi::class)
@Composable
internal fun TabBarWidget(widget: Widget, item: Item) {
    val insets = WindowInsets.navigationBars
    val height = BAR + insets.asPaddingValues().calculateBottomPadding().value
    val around = item.parent?.rect ?: Four.ZERO
    LaunchedEffect(around, height) {
        if (around.c <= 0) return@LaunchedEffect
        item.session?.send(Input.place(item.id, Four(0f, around.d - height, around.c, height)))
    }
    val value = item.chosen ?: widget.text("value")
    val badges = widget.text("badges").split('\n')
    val symbols = LocalSymbols.current
    ShortNavigationBar(windowInsets = insets.only(WindowInsetsSides.Horizontal + WindowInsetsSides.Bottom)) {
        widget.choices().forEachIndexed { index, choice ->
            val isChosen = choice.value == value
            val icon = symbols.find(choice.icon)
            val badge = badges.getOrElse(index) { "" }
            ShortNavigationBarItem(
                selected = isChosen,
                // Pressing the one that is chosen means something as well, such as going back to its first page.
                onClick = { Act(item).change("value", choice.value) },
                icon = {
                    BadgedBox({ if (badge.isNotEmpty()) Badge { Text(badge) } }) {
                        if (icon != null) Icon(icon, null)
                    }
                },
                label = { Text(choice.label, maxLines = 1, overflow = TextOverflow.Ellipsis) },
            )
        }
    }
}

/** As in Material, without what the system has below it */
private const val BAR = 64f

/** What a row in a sidebar looks like, as in a navigation drawer. Our layout says where its parts are. */
@Composable
internal fun SourceItemWidget(widget: Widget, item: Item) {
    val scheme = MaterialTheme.colorScheme
    val isHeading = widget.has("heading")
    val isSelected = widget.has("selected") && !widget.has("editing")
    val label = widget.text("label")
    val content = when {
        !widget.isEnabled -> scheme.onSurface.copy(alpha = 0.38f)
        isSelected -> scheme.onSecondaryContainer
        else -> scheme.onSurfaceVariant
    }
    val look = when {
        isSelected -> Modifier.background(scheme.secondaryContainer, CircleShape)
        widget.has("highlighted") -> Modifier.background(scheme.surfaceContainerHighest, CircleShape)
        else -> Modifier
    }
    val spoken = Modifier.semantics {
        val detail = widget.text("detail")
        contentDescription = listOf(label, detail, widget.text("badge"), widget.text("count"))
            .filter { it.isNotEmpty() }.joinToString(", ")
        if (isHeading) heading()
        if (!widget.isEnabled) disabled()
        if (!isHeading || widget.has("collapsible")) {
            role = Role.Button
            selected = isSelected
            val press = {
                item.click()
                true
            }
            onClick(action = press)
            // TalkBack says by itself what that means.
            if (widget.has("collapsible")) {
                if (widget.has("collapsed")) expand(action = press) else collapse(action = press)
            }
        }
    }
    CompositionLocalProvider(LocalContentColor provides content) {
        Box(Modifier.fillMaxSize().then(spoken).then(look)) {
            val start = item.children.firstOrNull { it.slot == "start" }
            if (start != null && start.children.isEmpty() && widget.text("icon").isNotEmpty()) {
                At(start) { IconOf(widget, ICON.dp) }
            }
            val field = item.children.firstOrNull { it.slot == "label" }
            if (field != null && field.children.isEmpty()) {
                At(field) { SourceLabel(widget, isHeading, isSelected) }
            }
        }
    }
}

/** Where our layout has a part of a row */
@Composable
private fun BoxScope.At(part: Item, content: @Composable BoxScope.() -> Unit) {
    val (x, y, width, height) = part.rect
    Box(
        Modifier.align(AbsoluteAlignment.TopLeft).absoluteOffset(x.dp, y.dp).size(width.dp, height.dp).clearAndSetSemantics {},
        Alignment.Center, content = content,
    )
}

@Composable
private fun SourceLabel(widget: Widget, isHeading: Boolean, isSelected: Boolean) {
    val type = MaterialTheme.typography
    Row(
        Modifier.fillMaxSize(),
        horizontalArrangement = Arrangement.spacedBy(8.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Column(Modifier.weight(1f)) {
            Text(
                widget.text("label"), maxLines = 1, overflow = TextOverflow.Ellipsis,
                style = if (isHeading) type.titleSmall else type.labelLarge,
            )
            val detail = widget.text("detail")
            if (detail.isNotEmpty()) {
                Text(detail, maxLines = 1, overflow = TextOverflow.Ellipsis, style = type.bodySmall)
            }
        }
        val badge = widget.text("badge")
        if (badge.isNotEmpty()) Badge { Text(badge) }
        val count = widget.text("count")
        if (count.isNotEmpty()) Text(count, maxLines = 1, style = type.labelLarge)
        if (isHeading && widget.has("collapsible") && !isSelected) {
            symbol(if (widget.has("collapsed")) forward() else "chevron.down")?.let {
                Icon(it, null, Modifier.size(20.dp))
            }
        }
    }
}
