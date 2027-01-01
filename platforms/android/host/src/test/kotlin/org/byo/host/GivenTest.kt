package org.byo.host

import android.content.Intent
import android.net.Uri
import org.byo.host.system.Folders
import org.byo.host.system.Given
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import java.io.File

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [36])
class GivenTest {
    private val context = RuntimeEnvironment.getApplication()
    private val folders = Folders(context)
    private val given = Given(context, folders)

    private fun offer(address: String) = Uri.parse(address).also {
        shadowOf(context.contentResolver).registerInputStream(it, "# Plan".byteInputStream())
    }

    @Test
    fun filesOfOthersAreCopied() {
        val (first, second) = List(2) {
            given.read(Intent(Intent.ACTION_VIEW, offer("content://files/1"))).toString()
        }
        assertEquals("# Plan", File(folders.home, "Document").readText())
        assertTrue(first, first.contains("Document\""))
        assertTrue(second, second.contains("Document 2\""))
    }

    @Test
    fun pathsAreNotForOthers() {
        assertNull(given.read(Intent(Intent.ACTION_VIEW, Uri.parse("file:///data/data/x/secret"))))
        assertNull(given.read(Intent(Intent.ACTION_MAIN)))
    }

    @Test
    fun linksAreNoText() {
        val intent = Intent(Intent.ACTION_SEND).putExtra(Intent.EXTRA_TEXT, "https://example.org/a")
        val link = given.read(intent).toString()
        assertTrue(link, link.contains("\"url\""))
        assertFalse(link, link.contains("\"text\""))
        val text = given.read(intent.putExtra(Intent.EXTRA_TEXT, "See https://example.org/a")).toString()
        assertTrue(text, text.contains("\"text\""))
    }

    @Test
    fun namesStayInTheirFolder() {
        assertEquals("etcpasswd", Given.safeName("../../etc/passwd"))
        assertEquals("a b.md", Given.safeName("a\n b.md\u0000"))
        assertEquals("Document", Given.safeName("..."))
        assertEquals(100 + 3, Given.safeName("x".repeat(300) + ".md").length)
    }
}
