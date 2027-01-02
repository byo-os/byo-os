package org.byo.host.system

import android.content.Context
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.speech.tts.TextToSpeech
import android.speech.tts.UtteranceProgressListener
import android.speech.tts.Voice
import java.io.File
import java.util.Locale
import org.byo.host.engine.Input
import org.byo.host.engine.NodeID
import org.byo.host.engine.PlayerState
import org.byo.host.engine.Session

/** What the system does for a service, such as making speech. See “Tasks” in platforms/WIDGETS.md. */
internal class Tasks(private val session: Session, private val context: Context) {
    private val handler = Handler(Looper.getMainLooper())

    /** What waits for it. Its answers come on threads of its own. */
    private val waiting = LinkedHashMap<NodeID, PlayerState>()
    private val started = HashSet<NodeID>()
    private var speech: TextToSpeech? = null
    private var isReady = false

    fun take(new: List<PlayerState>, gone: List<NodeID>) {
        val hadBegun = gone.any(started::contains)
        for (id in gone) {
            waiting.remove(id)
            started.remove(id)
        }
        // What nobody needs any more only takes time from what comes next.
        if (hadBegun && started.isEmpty()) speech?.stop()
        for (task in new) {
            if (task.id in waiting) continue
            if (task.text("task") !in KNOWN) {
                tell(task.id, listOf("error" to "unknown"))
                continue
            }
            waiting[task.id] = task
        }
        if (waiting.isEmpty()) return
        // It takes a moment to start, so nobody should wait for it who doesn't need it.
        if (speech == null) speech = TextToSpeech(context) { status -> handler.post { begin(status) } }
        if (isReady) work()
    }

    private fun begin(status: Int) {
        if (status != TextToSpeech.SUCCESS) {
            for (id in waiting.keys.toList()) end(id, listOf("error" to "no speech"))
            speech?.shutdown()
            speech = null
            return
        }
        isReady = true
        speech?.setOnUtteranceProgressListener(Listener())
        work()
    }

    private fun work() {
        val speech = speech ?: return
        for ((id, task) in waiting.entries.map { it.key to it.value }) {
            if (!started.add(id)) continue
            if (task.text("task") == "voices") {
                end(id, listOf("voices" to lines(speech.voices.orEmpty())))
                continue
            }
            val voice = speech.voices.orEmpty().find { it.name == task.text("voice") }
            if (voice != null) speech.voice = voice else speech.language = Locale.forLanguageTag(task.text("language"))
            val result = speech.synthesizeToFile(task.text("text"), Bundle(), File(task.text("path")), id.toString())
            if (result != TextToSpeech.SUCCESS) end(id, listOf("error" to "can’t begin"))
        }
    }

    private fun end(id: NodeID, props: List<Pair<String, String>>) {
        started.remove(id)
        if (waiting.remove(id) != null) tell(id, props)
    }

    private fun tell(id: NodeID, props: List<Pair<String, String>>) = session.send(Input.widget(id, "done", props))

    private inner class Listener : UtteranceProgressListener() {
        private fun end(name: String?, vararg props: Pair<String, String>) {
            val id = name?.toLongOrNull() ?: return
            handler.post { this@Tasks.end(id, props.toList()) }
        }

        override fun onStart(name: String?) {}
        override fun onDone(name: String?) = end(name)

        @Deprecated("Newer versions call the other one", ReplaceWith("onError(name, 0)"))
        override fun onError(name: String?) = end(name, "error" to "failed")
        override fun onError(name: String?, code: Int) = end(name, "error" to "failed: $code")
    }

    companion object {
        private val KNOWN = setOf("voices", "speech")

        /** A line for each, the best ones first. Only voices on the phone itself get the text. Their names are not for people. */
        fun lines(voices: Collection<Voice>): String {
            val own = voices.filter { !it.isNetworkConnectionRequired && TextToSpeech.Engine.KEY_FEATURE_NOT_INSTALLED !in it.features }
            val sorted = own.sortedWith(compareByDescending(Voice::getQuality).thenBy(Voice::getName))
            return sorted.joinToString("\n") { "${it.name}\t\t${it.locale.toLanguageTag()}" }
        }
    }
}
