package org.byo.host.widgets

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.absoluteOffset
import androidx.compose.foundation.layout.size
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.DropdownMenuPopup
import androidx.compose.material3.ExperimentalMaterial3ExpressiveApi
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.MenuDefaults
import androidx.compose.material3.SelectableDropdownMenuItem
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.AbsoluteAlignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalLayoutDirection
import androidx.compose.ui.unit.LayoutDirection
import androidx.compose.ui.unit.dp
import org.byo.host.engine.Four
import org.byo.host.engine.Input
import org.byo.host.engine.MenuEntry
import org.byo.host.engine.MenuState
import org.byo.host.engine.NodeID
import org.byo.host.engine.Session
import org.byo.host.system.LocalSymbols
import org.byo.host.system.symbol

/** Menus that open next to something, or where a finger is. Only one can be open. */
internal class Menus(private val session: Session) {
    var shown by mutableStateOf<MenuState?>(null)
        private set

    /** Those that we have said are closed. The engine can still have them for a while. */
    private val closed = HashSet<NodeID>()

    fun take(all: List<MenuState>, gone: List<NodeID>) {
        for (id in gone) {
            closed -= id
            if (shown?.id == id) shown = null
        }
        for (state in all) {
            if (state.isBar || state.id in closed) continue
            if (shown?.id != state.id) close()
            shown = state
        }
    }

    fun tell(id: NodeID, event: String) = session.send(Input.widget(id, event))

    fun close() {
        val old = shown ?: return
        shown = null
        closed += old.id
        tell(old.id, "close")
    }

    /** It comes before the menu closes. */
    fun press(entry: MenuEntry) {
        tell(entry.id, "press")
        close()
    }
}

/** The menu that is open in a window, if there is one. `pointer` is where a finger was last. */
@Composable
internal fun BoxScope.MenuView(menus: Menus, window: NodeID, pointer: () -> Pair<Float, Float>) {
    val menu = menus.shown?.takeIf { it.window == window } ?: return
    key(menu.id) {
        val at = remember {
            if (!menu.has("at-pointer")) return@remember menu.at
            val (x, y) = pointer()
            Four(x, y, 0f, 0f)
        }
        Box(Modifier.align(AbsoluteAlignment.TopLeft).absoluteOffset(at.a.dp, at.b.dp).size(at.c.dp, at.d.dp)) {
            OpenMenu(menus, menu)
        }
    }
}

@OptIn(ExperimentalMaterial3ExpressiveApi::class)
@Composable
private fun OpenMenu(menus: Menus, menu: MenuState) {
    // Submenus that are open. They take the place of the menu, as there is no space next to it on a phone.
    var path by remember { mutableStateOf(emptyList<NodeID>()) }
    var items = menu.items
    var around: MenuEntry? = null
    for (id in path) {
        around = items.firstOrNull { it.id == id } ?: break
        items = around.items
    }
    DropdownMenuPopup(true, { menus.close() }) {
        around?.let { entry ->
            Groups(listOf(entry), { false }) { _, _, _ ->
                DropdownMenuItem(
                    onClick = { path = path.dropLast(1) },
                    text = { Text(entry.text("label"), style = MaterialTheme.typography.titleSmall) },
                    shape = MenuDefaults.itemShape(0, 1).shape,
                    leadingIcon = { Sign(symbol(if (isRtl()) "arrow.right" else "arrow.left")) },
                )
            }
        }
        Groups(items, { it.isSeparator }) { entry, index, count ->
            Entry(entry, index, count) {
                if (entry.has("submenu")) {
                    path = path + entry.id
                    // Apps may only fill it then.
                    menus.tell(entry.id, "open-menu")
                } else {
                    menus.press(entry)
                }
            }
        }
    }
}

@Composable
internal fun isRtl() = LocalLayoutDirection.current == LayoutDirection.Rtl

/** The symbol for more of something, in the direction that one reads */
@Composable
internal fun forward() = if (isRtl()) "chevron.left" else "chevron.right"

@Composable
private fun Sign(icon: ImageVector?) {
    if (icon != null) Icon(icon, null)
}

@OptIn(ExperimentalMaterial3ExpressiveApi::class)
@Composable
private fun Entry(entry: MenuEntry, index: Int, count: Int, press: () -> Unit) {
    val icon = LocalSymbols.current.find(entry.text("icon"))
    val scheme = MaterialTheme.colorScheme
    val isEnabled = !entry.has("disabled")
    val color = when {
        entry.has("danger") && isEnabled -> scheme.error
        entry.has("accent") && isEnabled -> scheme.primary
        else -> Color.Unspecified
    }
    SelectableDropdownMenuItem(
        selected = entry.has("checked"),
        onClick = press,
        text = { Text(entry.text("label"), color = color) },
        shapes = MenuDefaults.itemShape(index, count),
        leadingIcon = icon?.let { { Icon(it, null, tint = if (color == Color.Unspecified) scheme.onSurfaceVariant else color) } },
        selectedLeadingIcon = { Sign(symbol("checkmark")) },
        trailingContent = if (entry.has("submenu")) ({ Sign(symbol(forward())) }) else null,
        enabled = isEnabled,
    )
}
