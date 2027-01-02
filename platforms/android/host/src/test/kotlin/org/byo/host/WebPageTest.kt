package org.byo.host

import org.byo.host.widgets.isInScope
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class WebPageTest {
    @Test
    fun onlyPagesOfTheScopeAreOpenedHere() {
        assertTrue(isInScope("https://a.org/x", ""))
        assertTrue(isInScope("https://a.org/x", "https://a.org"))
        assertFalse(isInScope("https://a.org.evil.com/", "https://a.org"))
        assertFalse(isInScope("intent://x", ""))
        assertFalse(isInScope("file:///etc/passwd", ""))
    }
}
