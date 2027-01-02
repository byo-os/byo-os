package org.byo.host.widgets

import android.annotation.SuppressLint
import android.content.Context
import android.graphics.Bitmap
import android.graphics.Color
import android.net.Uri
import android.os.Message
import android.webkit.CookieManager
import android.webkit.RenderProcessGoneDetail
import android.webkit.WebChromeClient
import android.webkit.WebResourceError
import android.webkit.WebResourceRequest
import android.webkit.WebResourceResponse
import android.webkit.WebSettings
import android.webkit.WebView
import android.webkit.WebViewClient
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.viewinterop.AndroidView
import org.byo.host.engine.Input
import org.byo.host.engine.Item
import org.byo.host.engine.Widget

/** Websites and documents, with the WebView of the system. See “Websites” in platforms/WIDGETS.md. */
@Composable
internal fun WebWidget(widget: Widget, item: Item?) {
    if (item == null) return
    AndroidView({ WebPage(it, widget) }, Modifier.fillMaxSize(), onRelease = WebPage::close) {
        it.tell = { event, props -> item.session?.send(Input.widget(item.id, event, props)) }
        it.take(widget)
    }
}

/** Whether a page belongs to those that are opened here. What is in a page itself, such as `data:`, always does. */
internal fun isInScope(url: String, scope: String): Boolean {
    val name = url.substringBefore(':', "").lowercase()
    if (name !in setOf("http", "https", "about", "data", "blob")) return false
    if (scope.isEmpty() || !name.startsWith("http")) return true
    return url == scope || url.startsWith(if (scope.endsWith('/')) scope else "$scope/")
}

/** Shows one page after the other, as the props say */
@SuppressLint("SetJavaScriptEnabled", "ViewConstructor")
internal class WebPage(context: Context, private var widget: Widget) : WebView(context) {
    var tell: (String, List<Pair<String, String>>) -> Unit = { _, _ -> }
    private var opened = ""
    private var done = ""
    private var error = ""
    private var isBusy = false

    /** Its process has ended, so it can’t show anything any more. */
    private var isGone = false
    private var said: List<Pair<String, String>> = emptyList()
    private val isPrivate = widget.has("private")
    private val hasNetwork = widget.has("network")

    init {
        // What is below it can be seen until there is a page.
        setBackgroundColor(Color.TRANSPARENT)
        settings.apply {
            javaScriptEnabled = widget.has("scripts")
            domStorageEnabled = javaScriptEnabled && !isPrivate
            blockNetworkLoads = !hasNetwork
            allowFileAccess = false
            allowContentAccess = false
            // Pages that are wider than the screen are shown as a whole, and can be made larger.
            useWideViewPort = true
            loadWithOverviewMode = true
            builtInZoomControls = true
            displayZoomControls = false
            setSupportMultipleWindows(true)
            if (isPrivate) cacheMode = WebSettings.LOAD_NO_CACHE
        }
        CookieManager.getInstance().setAcceptThirdPartyCookies(this, false)
        webViewClient = Pages()
        webChromeClient = Windows()
    }

    fun take(new: Widget) {
        if (isGone) return
        widget = new
        if (new.text("opened") != opened) {
            opened = new.text("opened")
            // What it had to do was about the page before.
            done = new.text("do")
            open()
            return
        }
        val wish = new.text("do")
        if (wish == done) return
        done = wish
        when (wish.substringAfter(' ')) {
            "reload" -> reload()
            "stop" -> stopLoading()
            "back" -> goBack()
            "forward" -> goForward()
        }
    }

    private fun open() {
        error = ""
        said = emptyList()
        isBusy = true
        val html = widget.props["html"]
        if (html == null) loadUrl(widget.text("url")) else loadDataWithBaseURL(null, html, "text/html", "utf-8", null)
    }

    private fun report() {
        val props = buildList {
            add("opened" to opened)
            add("url" to url.orEmpty())
            add("title" to title.orEmpty())
            if (error.isNotEmpty()) add("error" to error)
            if (isBusy) add("loading" to "true")
            if (canGoBack()) add("back" to "true")
            if (canGoForward()) add("forward" to "true")
        }
        if (props == said) return
        said = props
        tell("page", props)
    }

    private fun tellLink(url: Uri, reason: String) =
        tell("link", listOf("opened" to opened, "url" to url.toString(), "reason" to reason))

    fun close() {
        tell = { _, _ -> }
        stopLoading()
        destroy()
    }

    private inner class Pages : WebViewClient() {
        /** Only what someone has chosen in the page, and not what we open ourselves */
        override fun shouldOverrideUrlLoading(view: WebView, request: WebResourceRequest): Boolean {
            if (widget.props["html"] != null) {
                if (request.hasGesture()) tellLink(request.url, "document")
                return true
            }
            if (!request.isForMainFrame || isInScope(request.url.toString(), widget.text("scope"))) return false
            tellLink(request.url, "scope")
            return true
        }

        /** Nothing comes from the network, whatever a document says. */
        override fun shouldInterceptRequest(view: WebView, request: WebResourceRequest): WebResourceResponse? {
            val isInside = request.url.scheme in setOf("data", "about", "blob")
            return if (hasNetwork || isInside) null else WebResourceResponse("text/plain", "utf-8", null)
        }

        override fun onPageStarted(view: WebView, url: String?, icon: Bitmap?) {
            error = ""
            isBusy = true
            report()
        }

        override fun onPageFinished(view: WebView, url: String?) {
            isBusy = false
            report()
        }

        override fun onReceivedError(view: WebView, request: WebResourceRequest, problem: WebResourceError) {
            if (!request.isForMainFrame) return
            error = "failed"
            isBusy = false
            report()
        }

        override fun doUpdateVisitedHistory(view: WebView, url: String?, isReload: Boolean) = report()

        /** Without this, the app would end, too. */
        override fun onRenderProcessGone(view: WebView, detail: RenderProcessGoneDetail): Boolean {
            isGone = true
            isBusy = false
            // It can’t be asked for anything either.
            tell("page", listOf("opened" to opened, "error" to "failed"))
            return true
        }
    }

    private inner class Windows : WebChromeClient() {
        override fun onReceivedTitle(view: WebView, title: String?) = report()

        /** A link that wants a window of its own. Its address is only known to a view that would show it. */
        override fun onCreateWindow(view: WebView, isDialog: Boolean, hasGesture: Boolean, result: Message): Boolean {
            if (!hasGesture) return false
            val other = WebView(context)
            other.webViewClient = object : WebViewClient() {
                override fun shouldOverrideUrlLoading(view: WebView, request: WebResourceRequest): Boolean {
                    tellLink(request.url, "window")
                    other.post(other::destroy)
                    return true
                }
            }
            (result.obj as WebViewTransport).webView = other
            result.sendToTarget()
            return true
        }
    }
}
