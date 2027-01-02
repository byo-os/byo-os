package org.byo.host

import android.content.Intent
import android.net.Uri
import org.byo.host.engine.DialogState
import org.byo.host.system.Folders
import org.byo.host.system.Picked
import org.byo.host.widgets.fileIntent
import org.byo.host.widgets.photoIntent
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import java.io.ByteArrayOutputStream

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [36])
class PickedTest {
    private val context = RuntimeEnvironment.getApplication()
    private val folders = Folders(context)
    private val picked = Picked(context, folders)
    private val address = Uri.parse("content://files/7")
    private val resolver = shadowOf(context.contentResolver)

    @Test
    fun whatIsWrittenGoesBack() {
        resolver.registerInputStream(address, "# Plan".byteInputStream())
        val file = picked.take(address, isNew = false)!!
        assertEquals("# Plan", file.readText())
        val written = ByteArrayOutputStream()
        resolver.registerOutputStream(address, written)
        picked.changed(address, file)
        assertEquals("nothing is different", "", written.toString())
        file.writeText("# Plans")
        file.setLastModified(file.lastModified() + 5000)
        picked.changed(address, file)
        assertEquals("# Plans", written.toString())
    }

    @Test
    fun whatIsNewIsWrittenByTheProgram() {
        val file = picked.take(address, isNew = true)!!
        assertFalse(file.exists())
        assertTrue(file.parentFile!!.isDirectory)
    }

    @Test
    fun photosAreOnlyCopied() {
        resolver.registerInputStream(address, "pixels".byteInputStream())
        val file = picked.photo(address)!!
        assertEquals("pixels", file.readText())
        assertTrue(file.startsWith(folders.given))
        val state = DialogState(1L, null, "files", mapOf("photos" to "", "filters" to "Pictures:*.png"), emptyList())
        val type = photoIntent(context, state).type
        assertTrue("$type", type == "image/*")
    }

    @Test
    fun whatIsAskedFor() {
        fun intent(vararg props: Pair<String, String>) =
            fileIntent(DialogState(1L, null, "files", mapOf(*props), emptyList()))
        val open = intent("mode" to "open", "filters" to "Pictures:*.png *.jpg;All files:*")
        assertEquals(Intent.ACTION_OPEN_DOCUMENT, open.action)
        assertEquals(listOf("image/png", "image/jpeg"), open.getStringArrayExtra(Intent.EXTRA_MIME_TYPES)!!.toList())
        assertEquals("*/*", intent("mode" to "open", "filters" to "All files:*").type)
        val save = intent("mode" to "save", "name" to "Plan.png")
        assertEquals(Intent.ACTION_CREATE_DOCUMENT, save.action)
        assertEquals("image/png", save.type)
        assertEquals("Plan.png", save.getStringExtra(Intent.EXTRA_TITLE))
    }
}
