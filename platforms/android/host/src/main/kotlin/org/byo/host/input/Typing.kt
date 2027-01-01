package org.byo.host.input

import android.text.InputType
import android.view.KeyEvent
import android.view.View
import android.view.inputmethod.BaseInputConnection
import android.view.inputmethod.EditorInfo
import android.view.inputmethod.InputConnection
import android.view.inputmethod.InputMethodManager
import androidx.compose.ui.Modifier
import androidx.compose.ui.node.ModifierNodeElement
import androidx.compose.ui.platform.InspectorInfo
import androidx.compose.ui.platform.PlatformTextInputMethodRequest
import androidx.compose.ui.platform.PlatformTextInputModifierNode
import androidx.compose.ui.platform.establishTextInputSession
import kotlinx.coroutines.Job
import kotlinx.coroutines.launch
import org.byo.host.engine.Input
import org.byo.host.engine.Key
import org.byo.host.engine.Typing

/** Where what is typed goes */
internal interface Typed {
    fun send(input: Input)

    fun press(key: Key)

    /** One of a keyboard that sends keys */
    fun key(event: KeyEvent)
}

/** Has the keyboard on the screen while `field` takes text. */
internal fun Modifier.typing(field: Typing?, typed: Typed) = this then TypingElement(field?.takeIf { it.isOn }, typed)

private data class TypingElement(val field: Typing?, val typed: Typed) : ModifierNodeElement<TypingNode>() {
    override fun create() = TypingNode(field, typed)

    override fun update(node: TypingNode) = node.change(field, typed)

    override fun InspectorInfo.inspectableProperties() {
        name = "typing"
    }
}

private class TypingNode(private var field: Typing?, private var typed: Typed) :
    Modifier.Node(), PlatformTextInputModifierNode {
    private var job: Job? = null

    override fun onAttach() = start()

    override fun onDetach() {
        job = null
    }

    fun change(new: Typing?, typed: Typed) {
        val old = field
        field = new
        this.typed = typed
        // If only the caret has moved, the keyboard stays as it is, also if someone has put it away.
        if (if (new == null) old != null else !new.isSameField(old)) start()
    }

    private fun start() {
        job?.cancel()
        val field = field ?: return
        job = coroutineScope.launch {
            establishTextInputSession { startInputMethod(Request(view, field.purpose.orEmpty(), typed)) }
        }
    }
}

private class Request(private val view: View, private val purpose: String, private val typed: Typed) :
    PlatformTextInputMethodRequest {
    override fun createInputConnection(outAttributes: EditorInfo): InputConnection {
        outAttributes.inputType = inputType(purpose)
        // With little space, it would cover everything with a field of its own.
        outAttributes.imeOptions = EditorInfo.IME_FLAG_NO_FULLSCREEN or EditorInfo.IME_FLAG_NO_EXTRACT_UI or
            if (purpose == "search") EditorInfo.IME_ACTION_SEARCH else EditorInfo.IME_ACTION_NONE
        outAttributes.initialSelStart = 0
        outAttributes.initialSelEnd = 0
        return Connection(view, typed)
    }
}

private fun inputType(purpose: String): Int {
    // It would correct a text that it doesn't know.
    val text = InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS
    val number = InputType.TYPE_CLASS_NUMBER
    return when (purpose) {
        "password" -> text or InputType.TYPE_TEXT_VARIATION_PASSWORD
        "email" -> text or InputType.TYPE_TEXT_VARIATION_EMAIL_ADDRESS
        "url", "uri" -> text or InputType.TYPE_TEXT_VARIATION_URI
        "digits", "numeric", "pin" -> number
        "number", "decimal" -> number or InputType.TYPE_NUMBER_FLAG_DECIMAL or InputType.TYPE_NUMBER_FLAG_SIGNED
        "tel", "phone" -> InputType.TYPE_CLASS_PHONE
        "terminal" -> text or InputType.TYPE_TEXT_VARIATION_VISIBLE_PASSWORD
        else -> text or InputType.TYPE_TEXT_FLAG_MULTI_LINE
    }
}

/**
 * Gives what an input method writes to the engine. Its text is only what isn't finished yet, as all else is in the text daemon.
 */
internal class Connection(view: View, private val typed: Typed) : BaseInputConnection(view, false) {
    private var unfinished = ""

    /** Before this many UTF-16 units of it */
    private var caret = 0

    override fun commitText(text: CharSequence, newCursorPosition: Int): Boolean {
        val hadMore = unfinished.isNotEmpty()
        unfinished = ""
        when (val all = text.toString()) {
            "" -> if (hadMore) typed.send(Input.compose("", 0))
            "\n" -> {
                if (hadMore) typed.send(Input.compose("", 0))
                typed.press(Keys.enter)
            }
            // This also takes away what wasn't finished.
            else -> typed.send(Input.text(all))
        }
        return true
    }

    override fun setComposingText(text: CharSequence, newCursorPosition: Int): Boolean {
        if (text.isEmpty() && unfinished.isEmpty()) return true
        unfinished = text.toString()
        val at = if (newCursorPosition > 0) unfinished.length + newCursorPosition - 1 else newCursorPosition
        caret = at.coerceIn(0, unfinished.length)
        typed.send(Input.compose(unfinished, unfinished.codePointCount(0, caret)))
        return true
    }

    /** It stays as it is. */
    override fun finishComposingText(): Boolean {
        val text = unfinished
        unfinished = ""
        if (text.isNotEmpty()) typed.send(Input.text(text))
        return true
    }

    /** Only the text daemon could say which text is meant. */
    override fun setComposingRegion(start: Int, end: Int) = false

    override fun setSelection(start: Int, end: Int) = false

    override fun deleteSurroundingText(beforeLength: Int, afterLength: Int): Boolean {
        repeat(beforeLength.coerceIn(0, MOST)) { typed.press(Keys.backspace) }
        repeat(afterLength.coerceIn(0, MOST)) { typed.press(Keys.delete) }
        return true
    }

    override fun deleteSurroundingTextInCodePoints(beforeLength: Int, afterLength: Int) =
        deleteSurroundingText(beforeLength, afterLength)

    override fun getTextBeforeCursor(length: Int, flags: Int) = unfinished.take(caret).takeLast(length)

    override fun getTextAfterCursor(length: Int, flags: Int) = unfinished.drop(caret).take(length)

    override fun getSelectedText(flags: Int): CharSequence? = null

    override fun performEditorAction(actionCode: Int): Boolean {
        finishComposingText()
        typed.press(Keys.enter)
        return true
    }

    override fun sendKeyEvent(event: KeyEvent): Boolean {
        finishComposingText()
        typed.key(event)
        return true
    }

    private companion object {
        /** Nobody deletes more at once with a keyboard. */
        const val MOST = 1000
    }
}

/** Someone has put the keyboard away, and touches the field again, which has the focus already. */
internal fun showKeyboard(view: View) {
    view.context.getSystemService(InputMethodManager::class.java)?.showSoftInput(view, 0)
}
