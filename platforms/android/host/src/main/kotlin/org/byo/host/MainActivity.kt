package org.byo.host

import android.content.Intent
import android.content.pm.ApplicationInfo
import android.content.res.Configuration
import android.os.Bundle
import android.view.KeyEvent
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.compose.runtime.SideEffect
import androidx.compose.ui.platform.LocalConfiguration
import androidx.core.view.WindowCompat
import androidx.lifecycle.Lifecycle
import org.byo.host.engine.Input
import org.byo.host.engine.Key
import org.byo.host.engine.Session
import org.byo.host.input.Keys
import org.byo.host.input.Typed
import org.byo.host.system.isDark

/** The only activity of an app. All of its windows are in this one. */
class MainActivity : ComponentActivity() {
    private val host get() = (application as HostApplication).host
    private val keys = Keys()

    override fun onCreate(savedInstanceState: Bundle?) {
        enableEdgeToEdge()
        super.onCreate(savedInstanceState)
        // The bar of the system with three buttons is as transparent as all others.
        window.isNavigationBarContrastEnforced = false
        host.connect(this)
        // Any other app can start this one, too, so only those that someone works on take arguments.
        val isForTests = applicationInfo.flags and ApplicationInfo.FLAG_DEBUGGABLE != 0
        host.start(if (isForTests) intent.getStringArrayExtra("args").orEmpty().toList() else emptyList())
        // Otherwise, it is only the same activity again.
        if (savedInstanceState == null) host.take(intent)
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        host.take(intent)
    }

    internal fun show(session: Session, screen: Screen) = setContent {
        val isSystemDark = LocalConfiguration.current.isDark
        ScreenView(screen, session, isSystemDark, typed)
        val isDark = screen.isDark ?: isSystemDark
        SideEffect {
            val bars = WindowCompat.getInsetsController(window, window.decorView)
            bars.isAppearanceLightStatusBars = !isDark
            bars.isAppearanceLightNavigationBars = !isDark
        }
    }

    internal val isInFront get() = lifecycle.currentState.isAtLeast(Lifecycle.State.RESUMED)

    /** Once what comes next is on the screen */
    internal fun onNextFrame(run: () -> Unit) {
        val view = window.decorView
        view.viewTreeObserver.registerFrameCommitCallback(run)
        view.invalidate()
    }

    override fun onResume() {
        super.onResume()
        host.screen?.isActive = true
    }

    override fun onPause() {
        host.screen?.isActive = false
        super.onPause()
    }

    override fun onStop() {
        // Not while the activity is only made again
        if (!isChangingConfigurations) host.session?.players?.hide()
        super.onStop()
    }

    override fun onDestroy() {
        host.disconnect(this)
        super.onDestroy()
    }

    override fun onConfigurationChanged(newConfig: Configuration) {
        super.onConfigurationChanged(newConfig)
        host.changeStyle()
    }

    // Input methods have seen these already.
    override fun dispatchKeyEvent(event: KeyEvent): Boolean = tell(event) || super.dispatchKeyEvent(event)

    private fun tell(event: KeyEvent): Boolean {
        val isDown = event.action == KeyEvent.ACTION_DOWN
        if (!isDown && event.action != KeyEvent.ACTION_UP) return false
        val window = host.screen?.front ?: return false
        val key = keys.named(event) ?: return false
        host.session?.send(Input.key(window.id, key, isDown, event.repeatCount > 0))
        return true
    }

    private val typed = object : Typed {
        override fun send(input: Input) {
            host.session?.send(input)
        }

        override fun press(key: Key) {
            val window = host.screen?.front ?: return
            send(Input.key(window.id, key, isDown = true))
            send(Input.key(window.id, key, isDown = false))
        }

        override fun key(event: KeyEvent) {
            tell(event)
        }
    }
}
