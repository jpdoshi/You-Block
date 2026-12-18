package com.jpdoshi.youblock

import android.annotation.SuppressLint
import android.content.ActivityNotFoundException
import android.content.Context
import android.content.Intent
import android.graphics.Bitmap
import android.net.Uri
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.view.KeyEvent
import android.view.View
import android.view.ViewGroup
import android.view.inputmethod.EditorInfo
import android.view.inputmethod.InputMethodManager
import android.webkit.CookieManager
import android.webkit.PermissionRequest
import android.webkit.WebChromeClient
import android.webkit.WebResourceRequest
import android.webkit.WebResourceResponse
import android.webkit.WebSettings
import android.webkit.WebView
import android.webkit.WebViewClient
import android.widget.EditText
import android.widget.FrameLayout
import android.widget.ImageButton
import android.widget.LinearLayout
import android.widget.ProgressBar
import android.widget.TextView
import android.widget.Toast
import androidx.activity.OnBackPressedCallback
import androidx.activity.enableEdgeToEdge
import androidx.core.view.ViewCompat
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.WindowInsetsControllerCompat
import androidx.webkit.ScriptHandler
import androidx.webkit.ServiceWorkerClientCompat
import androidx.webkit.ServiceWorkerControllerCompat
import androidx.webkit.WebViewCompat
import androidx.webkit.WebViewFeature
import com.google.android.material.bottomsheet.BottomSheetBehavior
import com.google.android.material.bottomsheet.BottomSheetDialog
import com.google.android.material.button.MaterialButton
import com.google.android.material.materialswitch.MaterialSwitch
import org.json.JSONObject
import java.io.ByteArrayInputStream
import java.text.NumberFormat
import java.util.concurrent.Executors

class MainActivity : TauriActivity() {
    companion object {
        private const val HOME_URL = "https://m.youtube.com/"
    }

    private var uiInitialized = false
    private var youtubeWebView: WebView? = null
    private var docStartScriptHandler: ScriptHandler? = null
    private var fallbackPageScript: String = ""

    @Volatile
    private var currentPageUrl: String = HOME_URL
    private var lastVisitedRoute: String = ""

    private lateinit var mainContent: LinearLayout
    private lateinit var webviewContainer: FrameLayout
    private lateinit var fullscreenContainer: FrameLayout
    private lateinit var btnBack: ImageButton
    private lateinit var btnForward: ImageButton
    private lateinit var btnReload: ImageButton
    private lateinit var urlInput: EditText
    private lateinit var btnShield: LinearLayout
    private lateinit var blockedCount: TextView
    private lateinit var btnSettings: ImageButton
    private lateinit var pageProgress: ProgressBar

    private var customView: View? = null
    private var customViewCallback: WebChromeClient.CustomViewCallback? = null

    private val executor = Executors.newSingleThreadExecutor()
    private val syncHandler = Handler(Looper.getMainLooper())
    private val badgeRunnable = Runnable { updateBlockedBadge() }
    private val syncRunnable = object : Runnable {
        override fun run() {
            updateToolbarState()
            syncHandler.postDelayed(this, 500)
        }
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        enableEdgeToEdge()
        super.onCreate(savedInstanceState)

        onBackPressedDispatcher.addCallback(this, object : OnBackPressedCallback(true) {
            override fun handleOnBackPressed() {
                if (customView != null) {
                    exitFullscreen()
                    return
                }
                val yt = youtubeWebView
                if (yt != null && yt.canGoBack()) {
                    yt.goBack()
                    return
                }
                isEnabled = false
                onBackPressedDispatcher.onBackPressed()
                isEnabled = true
            }
        })
    }

    override fun setContentView(view: View?) {
        if (uiInitialized) {
            super.setContentView(view)
            return
        }
        uiInitialized = true

        val root = layoutInflater.inflate(R.layout.activity_main, null)
        super.setContentView(root)

        mainContent = root.findViewById(R.id.main_content)
        webviewContainer = root.findViewById(R.id.webview_container)
        fullscreenContainer = root.findViewById(R.id.fullscreen_container)
        btnBack = root.findViewById(R.id.btn_back)
        btnForward = root.findViewById(R.id.btn_forward)
        btnReload = root.findViewById(R.id.btn_reload)
        urlInput = root.findViewById(R.id.url_input)
        btnShield = root.findViewById(R.id.btn_shield)
        blockedCount = root.findViewById(R.id.blocked_count)
        btnSettings = root.findViewById(R.id.btn_settings)
        pageProgress = root.findViewById(R.id.page_progress)

        ViewCompat.setOnApplyWindowInsetsListener(mainContent) { v, windowInsets ->
            val insets = windowInsets.getInsets(
                WindowInsetsCompat.Type.systemBars() or
                    WindowInsetsCompat.Type.displayCutout() or
                    WindowInsetsCompat.Type.ime()
            )
            v.setPadding(insets.left, insets.top, insets.right, insets.bottom)
            windowInsets
        }

        // Keep Tauri's internal RustWebView attached (hidden) so WryActivity lifecycle calls succeed cleanly.
        if (view != null) {
            (view.parent as? ViewGroup)?.removeView(view)
            view.visibility = View.GONE
            webviewContainer.addView(view, FrameLayout.LayoutParams(0, 0))
        }

        setupYouTubeWebView()
        setupToolbarActions()
        syncHandler.post(syncRunnable)
    }

    @SuppressLint("SetJavaScriptEnabled", "RequiresFeature")
    private fun setupYouTubeWebView() {
        val webView = WebView(this)
        youtubeWebView = webView
        webviewContainer.addView(
            webView,
            FrameLayout.LayoutParams(
                FrameLayout.LayoutParams.MATCH_PARENT,
                FrameLayout.LayoutParams.MATCH_PARENT
            )
        )

        webView.settings.apply {
            javaScriptEnabled = true
            domStorageEnabled = true
            databaseEnabled = true
            mediaPlaybackRequiresUserGesture = false
            useWideViewPort = true
            loadWithOverviewMode = true
            builtInZoomControls = false
            displayZoomControls = false
            setSupportMultipleWindows(false)
            mixedContentMode = WebSettings.MIXED_CONTENT_COMPATIBILITY_MODE
        }

        CookieManager.getInstance().apply {
            setAcceptCookie(true)
            setAcceptThirdPartyCookies(webView, true)
        }

        if (WebViewFeature.isFeatureSupported(WebViewFeature.SERVICE_WORKER_BASIC_USAGE) &&
            WebViewFeature.isFeatureSupported(WebViewFeature.SERVICE_WORKER_SHOULD_INTERCEPT_REQUEST)
        ) {
            ServiceWorkerControllerCompat.getInstance().setServiceWorkerClient(
                object : ServiceWorkerClientCompat() {
                    override fun shouldInterceptRequest(request: WebResourceRequest): WebResourceResponse? {
                        return interceptRequest(request)
                    }
                }
            )
        }

        webView.webViewClient = YouTubeWebViewClient()
        webView.webChromeClient = YouTubeWebChromeClient()

        applyPageScript(YouBlockNative.getPageScript())
        webView.loadUrl(HOME_URL)
    }

    private fun setupToolbarActions() {
        btnBack.setOnClickListener {
            youtubeWebView?.let { if (it.canGoBack()) it.goBack() }
            updateToolbarState()
        }
        btnForward.setOnClickListener {
            youtubeWebView?.let { if (it.canGoForward()) it.goForward() }
            updateToolbarState()
        }
        btnReload.setOnClickListener {
            YouBlockNative.resetPageBlocked()
            youtubeWebView?.reload()
            updateBlockedBadge()
        }
        btnShield.setOnClickListener {
            val packed = YouBlockNative.getBlockedCounts()
            val page = (packed and 0xffffffffL).toInt()
            val total = (packed ushr 32).toInt()
            val fmt = NumberFormat.getIntegerInstance()
            Toast.makeText(
                this,
                "${fmt.format(page)} blocked on this page • ${fmt.format(total)} blocked this session",
                Toast.LENGTH_SHORT
            ).show()
        }
        btnSettings.setOnClickListener {
            showSettingsSheet()
        }

        urlInput.setOnEditorActionListener { _, actionId, event ->
            val submit = actionId == EditorInfo.IME_ACTION_GO ||
                actionId == EditorInfo.IME_ACTION_DONE ||
                actionId == EditorInfo.IME_ACTION_SEARCH ||
                (event?.keyCode == KeyEvent.KEYCODE_ENTER && event.action == KeyEvent.ACTION_DOWN)
            if (!submit) return@setOnEditorActionListener false

            val raw = urlInput.text?.toString()?.trim().orEmpty()
            if (raw.isNotEmpty()) {
                val resolved = YouBlockNative.resolveInput(raw)
                YouBlockNative.resetPageBlocked()
                youtubeWebView?.loadUrl(resolved)
                updateBlockedBadge()
            }
            urlInput.clearFocus()
            val imm = getSystemService(Context.INPUT_METHOD_SERVICE) as? InputMethodManager
            imm?.hideSoftInputFromWindow(urlInput.windowToken, 0)
            true
        }
    }

    @SuppressLint("RequiresFeature")
    private fun applyPageScript(script: String) {
        fallbackPageScript = script
        val webView = youtubeWebView ?: return
        if (WebViewFeature.isFeatureSupported(WebViewFeature.DOCUMENT_START_SCRIPT)) {
            docStartScriptHandler?.remove()
            docStartScriptHandler = if (script.isNotEmpty()) {
                WebViewCompat.addDocumentStartJavaScript(webView, script, setOf("*"))
            } else {
                null
            }
        }
    }

    private fun updateToolbarState() {
        val webView = youtubeWebView ?: return
        val canBack = webView.canGoBack()
        val canForward = webView.canGoForward()
        btnBack.isEnabled = canBack
        btnBack.alpha = if (canBack) 1.0f else 0.35f
        btnForward.isEnabled = canForward
        btnForward.alpha = if (canForward) 1.0f else 0.35f

        val activeUrl = webView.url
        if (!urlInput.hasFocus() && !activeUrl.isNullOrBlank() && urlInput.text?.toString() != activeUrl) {
            urlInput.setText(activeUrl)
        }
        updateBlockedBadge()
    }

    private fun updateBlockedBadge() {
        val packed = YouBlockNative.getBlockedCounts()
        val page = (packed and 0xffffffffL).toInt()
        blockedCount.text = NumberFormat.getIntegerInstance().format(page)
    }

    private fun showSettingsSheet() {
        val dialog = BottomSheetDialog(this)
        val view = layoutInflater.inflate(R.layout.sheet_settings, null)
        dialog.setContentView(view)

        dialog.behavior.apply {
            state = BottomSheetBehavior.STATE_EXPANDED
            skipCollapsed = true
        }

        val switchAdblock = view.findViewById<MaterialSwitch>(R.id.switch_adblock)
        val switchHideShorts = view.findViewById<MaterialSwitch>(R.id.switch_hide_shorts)
        val switchSponsorBlock = view.findViewById<MaterialSwitch>(R.id.switch_sponsorblock)
        val switchDeArrow = view.findViewById<MaterialSwitch>(R.id.switch_dearrow)
        val switchReturnDislike = view.findViewById<MaterialSwitch>(R.id.switch_return_dislike)
        val editCustomFilters = view.findViewById<EditText>(R.id.edit_custom_filters)
        val statusText = view.findViewById<TextView>(R.id.settings_status)
        val btnUpdateLists = view.findViewById<MaterialButton>(R.id.btn_update_lists)
        val btnSave = view.findViewById<MaterialButton>(R.id.btn_save_settings)

        try {
            val current = JSONObject(YouBlockNative.getSettingsJson())
            switchAdblock.isChecked = current.optBoolean("adblock", true)
            switchHideShorts.isChecked = current.optBoolean("hide_shorts", false)
            switchSponsorBlock.isChecked = current.optBoolean("sponsorblock", true)
            switchDeArrow.isChecked = current.optBoolean("dearrow", true)
            switchReturnDislike.isChecked = current.optBoolean("return_dislike", false)
            editCustomFilters.setText(current.optString("custom_filters", ""))
        } catch (_: Exception) {
        }

        fun submitSettings(refresh: Boolean) {
            btnSave.isEnabled = false
            btnUpdateLists.isEnabled = false
            if (refresh) {
                statusText.text = "Updating filter lists…"
                statusText.visibility = View.VISIBLE
            } else {
                statusText.visibility = View.GONE
            }

            val payload = JSONObject().apply {
                put("adblock", switchAdblock.isChecked)
                put("hide_shorts", switchHideShorts.isChecked)
                put("sponsorblock", switchSponsorBlock.isChecked)
                put("dearrow", switchDeArrow.isChecked)
                put("return_dislike", switchReturnDislike.isChecked)
                put("custom_filters", editCustomFilters.text?.toString().orEmpty())
            }.toString()

            executor.execute {
                val rawResponse = YouBlockNative.applySettingsJson(payload, refresh)
                runOnUiThread {
                    if (isFinishing || isDestroyed) return@runOnUiThread
                    btnSave.isEnabled = true
                    btnUpdateLists.isEnabled = true
                    statusText.visibility = View.GONE

                    try {
                        val res = JSONObject(rawResponse)
                        if (res.optBoolean("ok", false)) {
                            val script = res.optString("script", "")
                            applyPageScript(script)
                            YouBlockNative.resetPageBlocked()
                            youtubeWebView?.reload()
                            updateBlockedBadge()

                            val warnings = res.optJSONArray("warnings")
                            if (warnings != null) {
                                for (i in 0 until warnings.length()) {
                                    val msg = warnings.optString(i)
                                    if (msg.isNotEmpty()) {
                                        Toast.makeText(this, msg, Toast.LENGTH_LONG).show()
                                    }
                                }
                            }
                            Toast.makeText(
                                this,
                                if (refresh) "Filter lists updated. YouTube reloaded." else "Settings saved. YouTube reloaded.",
                                Toast.LENGTH_SHORT
                            ).show()
                            dialog.dismiss()
                        } else {
                            val err = res.optString("error", "Unknown error")
                            Toast.makeText(this, "Could not apply settings: $err", Toast.LENGTH_LONG).show()
                        }
                    } catch (e: Exception) {
                        Toast.makeText(this, "Could not apply settings: ${e.message}", Toast.LENGTH_LONG).show()
                    }
                }
            }
        }

        btnSave.setOnClickListener { submitSettings(false) }
        btnUpdateLists.setOnClickListener { submitSettings(true) }
        dialog.show()
    }

    private fun interceptRequest(request: WebResourceRequest): WebResourceResponse? {
        if (request.isForMainFrame) return null
        val url = request.url?.toString() ?: return null
        if (!url.startsWith("http://") && !url.startsWith("https://")) return null

        val source = request.requestHeaders?.get("Referer")?.takeIf { it.isNotBlank() } ?: currentPageUrl
        val kind = inferResourceKind(request, url)
        val method = (request.method ?: "GET").lowercase()

        if (YouBlockNative.shouldBlock(url, source, kind, method)) {
            syncHandler.removeCallbacks(badgeRunnable)
            syncHandler.postDelayed(badgeRunnable, 100)
            return WebResourceResponse(
                "text/plain",
                "utf-8",
                403,
                "Blocked",
                mapOf("Cache-Control" to "no-store"),
                ByteArrayInputStream(ByteArray(0))
            )
        }
        return null
    }

    private fun inferResourceKind(request: WebResourceRequest, url: String): String {
        val headers = request.requestHeaders
        val dest = headers?.entries
            ?.firstOrNull { it.key.equals("Sec-Fetch-Dest", ignoreCase = true) }
            ?.value
            ?.lowercase()
        when (dest) {
            "script" -> return "script"
            "style" -> return "stylesheet"
            "image" -> return "image"
            "font" -> return "font"
            "video", "audio" -> return "media"
            "iframe", "frame" -> return "sub_frame"
            "empty" -> return "xmlhttprequest"
        }

        val accept = headers?.entries
            ?.firstOrNull { it.key.equals("Accept", ignoreCase = true) }
            ?.value
            ?.lowercase()
            .orEmpty()
        if (accept.contains("text/css")) return "stylesheet"
        if (accept.contains("image/")) return "image"

        val path = url.substringBefore('?').lowercase()
        return when {
            path.endsWith(".js") || path.endsWith(".mjs") -> "script"
            path.endsWith(".css") -> "stylesheet"
            path.endsWith(".png") || path.endsWith(".jpg") || path.endsWith(".jpeg") ||
                path.endsWith(".webp") || path.endsWith(".gif") || path.endsWith(".svg") -> "image"
            path.endsWith(".woff2") || path.endsWith(".woff") || path.endsWith(".ttf") -> "font"
            path.contains("/youtubei/") || path.contains("/api/stats") || path.contains("/pagead/") ||
                path.contains("/ptracking") -> "xmlhttprequest"
            else -> "other"
        }
    }

    private fun isInAppHost(host: String?): Boolean {
        if (host.isNullOrBlank()) return false
        val h = host.lowercase()
        return h == "youtube.com" ||
            h.endsWith(".youtube.com") ||
            h == "youtu.be" ||
            h == "youtube-nocookie.com" ||
            h.endsWith(".youtube-nocookie.com") ||
            h == "accounts.google.com" ||
            h == "accounts.youtube.com" ||
            h == "myaccount.google.com" ||
            h == "gds.google.com" ||
            h == "consent.google.com"
    }

    private fun openExternalUri(uri: Uri) {
        try {
            startActivity(Intent(Intent.ACTION_VIEW, uri))
        } catch (_: ActivityNotFoundException) {
            Toast.makeText(this, "No app found to open link", Toast.LENGTH_SHORT).show()
        }
    }

    private fun enterFullscreen(view: View, callback: WebChromeClient.CustomViewCallback?) {
        if (customView != null) {
            callback?.onCustomViewHidden()
            return
        }
        customView = view
        customViewCallback = callback
        mainContent.visibility = View.GONE
        fullscreenContainer.removeAllViews()
        fullscreenContainer.addView(
            view,
            FrameLayout.LayoutParams(
                FrameLayout.LayoutParams.MATCH_PARENT,
                FrameLayout.LayoutParams.MATCH_PARENT
            )
        )
        fullscreenContainer.visibility = View.VISIBLE

        val controller = WindowCompat.getInsetsController(window, window.decorView)
        controller.systemBarsBehavior =
            WindowInsetsControllerCompat.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE
        controller.hide(WindowInsetsCompat.Type.systemBars())
    }

    private fun exitFullscreen() {
        val view = customView ?: return
        fullscreenContainer.removeView(view)
        fullscreenContainer.visibility = View.GONE
        mainContent.visibility = View.VISIBLE
        customView = null
        customViewCallback?.onCustomViewHidden()
        customViewCallback = null

        val controller = WindowCompat.getInsetsController(window, window.decorView)
        controller.show(WindowInsetsCompat.Type.systemBars())
    }

    private inner class YouTubeWebViewClient : WebViewClient() {
        override fun shouldInterceptRequest(
            view: WebView?,
            request: WebResourceRequest?
        ): WebResourceResponse? {
            return if (request != null) interceptRequest(request) else null
        }

        override fun shouldOverrideUrlLoading(
            view: WebView?,
            request: WebResourceRequest?
        ): Boolean {
            val uri = request?.url ?: return false
            val scheme = uri.scheme?.lowercase().orEmpty()

            if (scheme == "vnd.youtube" || scheme == "vnd.youtube.launch") {
                return true
            }

            if (scheme == "intent") {
                try {
                    val intent = Intent.parseUri(uri.toString(), Intent.URI_INTENT_SCHEME)
                    val fallback = intent.getStringExtra("browser_fallback_url")
                    if (!fallback.isNullOrBlank()) {
                        val fbUri = Uri.parse(fallback)
                        if (isInAppHost(fbUri.host)) {
                            view?.loadUrl(fallback)
                            return true
                        }
                        openExternalUri(fbUri)
                        return true
                    }
                    if (intent.`package` == "com.google.android.youtube") {
                        return true
                    }
                    if (intent.resolveActivity(packageManager) != null) {
                        startActivity(intent)
                    }
                } catch (_: Exception) {
                }
                return true
            }

            if (scheme == "http" || scheme == "https") {
                val host = uri.host?.lowercase()
                if (host == "youtu.be" || host == "www.youtu.be") {
                    view?.loadUrl(YouBlockNative.resolveInput(uri.toString()))
                    return true
                }
                if (isInAppHost(host)) {
                    currentPageUrl = uri.toString()
                    return false
                }
                openExternalUri(uri)
                return true
            }

            return true
        }

        override fun onPageStarted(view: WebView?, url: String?, favicon: Bitmap?) {
            super.onPageStarted(view, url, favicon)
            if (!url.isNullOrBlank()) {
                currentPageUrl = url
                val route = url.substringBefore('#')
                if (route != lastVisitedRoute) {
                    lastVisitedRoute = route
                    YouBlockNative.resetPageBlocked()
                }
            }
            if (!WebViewFeature.isFeatureSupported(WebViewFeature.DOCUMENT_START_SCRIPT) &&
                fallbackPageScript.isNotEmpty()
            ) {
                view?.evaluateJavascript(fallbackPageScript, null)
            }
            updateToolbarState()
        }

        override fun doUpdateVisitedHistory(view: WebView?, url: String?, isReload: Boolean) {
            super.doUpdateVisitedHistory(view, url, isReload)
            if (!url.isNullOrBlank()) {
                currentPageUrl = url
                val route = url.substringBefore('#')
                if (!isReload && route != lastVisitedRoute) {
                    lastVisitedRoute = route
                    YouBlockNative.resetPageBlocked()
                }
            }
            updateToolbarState()
        }

        override fun onPageFinished(view: WebView?, url: String?) {
            super.onPageFinished(view, url)
            if (!url.isNullOrBlank()) {
                currentPageUrl = url
            }
            updateToolbarState()
        }
    }

    private inner class YouTubeWebChromeClient : WebChromeClient() {
        override fun onProgressChanged(view: WebView?, newProgress: Int) {
            super.onProgressChanged(view, newProgress)
            if (newProgress in 1..99) {
                pageProgress.visibility = View.VISIBLE
                pageProgress.progress = newProgress
            } else {
                pageProgress.visibility = View.GONE
            }
        }

        override fun onShowCustomView(view: View?, callback: CustomViewCallback?) {
            if (view != null) {
                enterFullscreen(view, callback)
            } else {
                callback?.onCustomViewHidden()
            }
        }

        override fun onHideCustomView() {
            exitFullscreen()
        }

        override fun onPermissionRequest(request: PermissionRequest?) {
            request?.deny()
        }
    }

    override fun onPause() {
        syncHandler.removeCallbacks(syncRunnable)
        syncHandler.removeCallbacks(badgeRunnable)
        youtubeWebView?.onPause()
        super.onPause()
    }

    override fun onResume() {
        super.onResume()
        youtubeWebView?.onResume()
        if (uiInitialized) {
            syncHandler.post(syncRunnable)
        }
    }

    override fun onDestroy() {
        syncHandler.removeCallbacks(syncRunnable)
        syncHandler.removeCallbacks(badgeRunnable)
        executor.shutdownNow()
        youtubeWebView?.let { yt ->
            (yt.parent as? ViewGroup)?.removeView(yt)
            yt.destroy()
        }
        youtubeWebView = null
        super.onDestroy()
    }
}
