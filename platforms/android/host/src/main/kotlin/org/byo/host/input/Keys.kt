package org.byo.host.input

import android.view.KeyCharacterMap
import android.view.KeyEvent
import org.byo.host.engine.Key

/** Names of the W3C for the keys of a real keyboard. What isn't here is for the system, such as the volume. */
internal class Keys {
    /** An accent that waits for the letter below it */
    private var accent = 0

    fun named(event: KeyEvent): Key? {
        special[event.keyCode]?.let { return it }
        val code = code(event.keyCode) ?: return null
        if (event.keyCode in KeyEvent.KEYCODE_F1..KeyEvent.KEYCODE_F12) return Key(code, code)
        if (event.isCtrlPressed || event.isMetaPressed) {
            val others = KeyEvent.META_CTRL_MASK or KeyEvent.META_META_MASK
            return Key(letter(event.getUnicodeChar(event.metaState and others.inv())), code)
        }
        val char = event.unicodeChar
        if (char and KeyCharacterMap.COMBINING_ACCENT != 0) {
            if (event.action == KeyEvent.ACTION_DOWN) accent = char and KeyCharacterMap.COMBINING_ACCENT_MASK
            return Key("Dead", code)
        }
        if (char == 0) return Key("Unidentified", code)
        var text = letter(char)
        if (accent != 0 && event.action == KeyEvent.ACTION_DOWN) {
            val both = KeyCharacterMap.getDeadChar(accent, char)
            text = if (both != 0) letter(both) else letter(accent) + text
            accent = 0
        }
        return Key(text, code, text)
    }

    private fun letter(char: Int) = if (char == 0) "Unidentified" else String(Character.toChars(char))

    companion object {
        val enter = Key("Enter", "Enter", "\r")
        val backspace = Key("Backspace", "Backspace", "\b")
        val delete = Key("Delete", "Delete")

        private fun plain(name: String) = Key(name, name)

        private val special = mapOf(
            KeyEvent.KEYCODE_ENTER to enter,
            KeyEvent.KEYCODE_NUMPAD_ENTER to Key("Enter", "NumpadEnter", "\r"),
            KeyEvent.KEYCODE_DPAD_CENTER to enter,
            KeyEvent.KEYCODE_ESCAPE to Key("Escape", "Escape", "\u001b"),
            KeyEvent.KEYCODE_DEL to backspace,
            KeyEvent.KEYCODE_TAB to Key("Tab", "Tab", "\t"),
            KeyEvent.KEYCODE_SPACE to Key(" ", "Space", " "),
            KeyEvent.KEYCODE_FORWARD_DEL to delete,
            KeyEvent.KEYCODE_INSERT to plain("Insert"),
            KeyEvent.KEYCODE_MOVE_HOME to plain("Home"),
            KeyEvent.KEYCODE_MOVE_END to plain("End"),
            KeyEvent.KEYCODE_PAGE_UP to plain("PageUp"),
            KeyEvent.KEYCODE_PAGE_DOWN to plain("PageDown"),
            KeyEvent.KEYCODE_DPAD_LEFT to plain("ArrowLeft"),
            KeyEvent.KEYCODE_DPAD_RIGHT to plain("ArrowRight"),
            KeyEvent.KEYCODE_DPAD_UP to plain("ArrowUp"),
            KeyEvent.KEYCODE_DPAD_DOWN to plain("ArrowDown"),
            KeyEvent.KEYCODE_CAPS_LOCK to plain("CapsLock"),
            KeyEvent.KEYCODE_SHIFT_LEFT to Key("Shift", "ShiftLeft"),
            KeyEvent.KEYCODE_SHIFT_RIGHT to Key("Shift", "ShiftRight"),
            KeyEvent.KEYCODE_CTRL_LEFT to Key("Control", "ControlLeft"),
            KeyEvent.KEYCODE_CTRL_RIGHT to Key("Control", "ControlRight"),
            KeyEvent.KEYCODE_ALT_LEFT to Key("Alt", "AltLeft"),
            KeyEvent.KEYCODE_ALT_RIGHT to Key("Alt", "AltRight"),
            KeyEvent.KEYCODE_META_LEFT to Key("Meta", "MetaLeft"),
            KeyEvent.KEYCODE_META_RIGHT to Key("Meta", "MetaRight"),
        )

        private val codes = mapOf(
            KeyEvent.KEYCODE_MINUS to "Minus",
            KeyEvent.KEYCODE_EQUALS to "Equal",
            KeyEvent.KEYCODE_LEFT_BRACKET to "BracketLeft",
            KeyEvent.KEYCODE_RIGHT_BRACKET to "BracketRight",
            KeyEvent.KEYCODE_BACKSLASH to "Backslash",
            KeyEvent.KEYCODE_SEMICOLON to "Semicolon",
            KeyEvent.KEYCODE_APOSTROPHE to "Quote",
            KeyEvent.KEYCODE_GRAVE to "Backquote",
            KeyEvent.KEYCODE_COMMA to "Comma",
            KeyEvent.KEYCODE_PERIOD to "Period",
            KeyEvent.KEYCODE_SLASH to "Slash",
            KeyEvent.KEYCODE_NUMPAD_DIVIDE to "NumpadDivide",
            KeyEvent.KEYCODE_NUMPAD_MULTIPLY to "NumpadMultiply",
            KeyEvent.KEYCODE_NUMPAD_SUBTRACT to "NumpadSubtract",
            KeyEvent.KEYCODE_NUMPAD_ADD to "NumpadAdd",
            KeyEvent.KEYCODE_NUMPAD_DOT to "NumpadDecimal",
        )

        private fun code(key: Int): String? = when (key) {
            in KeyEvent.KEYCODE_A..KeyEvent.KEYCODE_Z -> "Key${'A' + (key - KeyEvent.KEYCODE_A)}"
            in KeyEvent.KEYCODE_0..KeyEvent.KEYCODE_9 -> "Digit${key - KeyEvent.KEYCODE_0}"
            in KeyEvent.KEYCODE_F1..KeyEvent.KEYCODE_F12 -> "F${key - KeyEvent.KEYCODE_F1 + 1}"
            in KeyEvent.KEYCODE_NUMPAD_0..KeyEvent.KEYCODE_NUMPAD_9 -> "Numpad${key - KeyEvent.KEYCODE_NUMPAD_0}"
            else -> codes[key]
        }
    }
}
