package com.campusweekly.sports

import android.annotation.SuppressLint
import android.content.ClipData
import android.content.ClipboardManager
import android.content.ContentValues
import android.content.Context
import android.content.Intent
import android.content.pm.ActivityInfo
import android.os.Build
import android.os.Bundle
import android.os.Environment
import android.provider.MediaStore
import android.view.ViewGroup
import android.view.WindowManager
import android.webkit.JavascriptInterface
import android.webkit.WebChromeClient
import android.webkit.WebResourceRequest
import android.webkit.WebView
import android.webkit.WebViewClient
import android.widget.FrameLayout
import androidx.activity.OnBackPressedCallback
import androidx.appcompat.app.AppCompatActivity
import androidx.core.view.ViewCompat
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.WindowInsetsControllerCompat
import java.io.File

class MainActivity : AppCompatActivity() {
    private lateinit var storage: SportsStorage
    private lateinit var server: LocalSportsServer
    private lateinit var renderManager: AndroidRenderManager
    private lateinit var root: FrameLayout
    private lateinit var webView: WebView
    private lateinit var offscreenHost: FrameLayout
    private var isBroadcastFullscreen = false

    @SuppressLint("SetJavaScriptEnabled")
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)

        WindowCompat.setDecorFitsSystemWindows(window, false)
        WindowCompat.getInsetsController(window, window.decorView).apply {
            isAppearanceLightStatusBars = true
            isAppearanceLightNavigationBars = true
        }

        storage = SportsStorage(this)

        root = FrameLayout(this).apply {
            setBackgroundColor(0xFFF3F5FA.toInt())
        }

        // Hidden 1920x1080 host attached to window (off-screen) so Chromium composites keyframe bitmaps cleanly
        offscreenHost = FrameLayout(this).apply {
            translationX = -10000f
            translationY = -10000f
            alpha = 0.01f
        }
        root.addView(offscreenHost, FrameLayout.LayoutParams(AndroidRenderManager.WIDTH, AndroidRenderManager.HEIGHT))

        server = LocalSportsServer(
            context = this,
            storage = storage,
            renderManagerProvider = { renderManager },
            onOpenLastVideo = { openOrShareLastVideo(share = false) },
        )
        val port = server.start()
        renderManager = AndroidRenderManager(
            this,
            { "http://127.0.0.1:$port" },
            offscreenHost,
            onBusyChanged = { busy ->
                runOnUiThread {
                    if (busy) window.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
                    else window.clearFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
                }
            },
        )

        webView = WebView(this).apply {
            settings.javaScriptEnabled = true
            settings.domStorageEnabled = true
            settings.allowFileAccess = false
            settings.builtInZoomControls = false
            settings.displayZoomControls = false
            settings.useWideViewPort = true
            settings.loadWithOverviewMode = true
            overScrollMode = WebView.OVER_SCROLL_NEVER
            setBackgroundColor(0xFFF3F5FA.toInt())
            webChromeClient = WebChromeClient()
            webViewClient = object : WebViewClient() {
                override fun shouldOverrideUrlLoading(view: WebView?, request: WebResourceRequest?): Boolean {
                    val uri = request?.url ?: return false
                    if (uri.host == "127.0.0.1" || uri.host == "localhost") return false
                    try { startActivity(Intent(Intent.ACTION_VIEW, uri)) } catch (_: Throwable) {}
                    return true
                }
            }
            addJavascriptInterface(AndroidBridge(), "AndroidBridge")
        }
        root.addView(webView, FrameLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT))
        setContentView(root)

        // Apply systemBars + displayCutout (punch-hole/notch) + IME insets to OUTER FrameLayout
        // so WebView physically begins strictly below the status bar and camera cutout!
        ViewCompat.setOnApplyWindowInsetsListener(root) { v, insets ->
            if (isBroadcastFullscreen) {
                v.setPadding(0, 0, 0, 0)
            } else {
                val safe = insets.getInsets(
                    WindowInsetsCompat.Type.systemBars() or
                        WindowInsetsCompat.Type.displayCutout() or
                        WindowInsetsCompat.Type.ime()
                )
                v.setPadding(safe.left, safe.top, safe.right, safe.bottom)
            }
            insets
        }
        ViewCompat.requestApplyInsets(root)

        onBackPressedDispatcher.addCallback(this, object : OnBackPressedCallback(true) {
            override fun handleOnBackPressed() {
                if (isBroadcastFullscreen) {
                    setBroadcastFullscreen(false)
                    return
                }
                webView.evaluateJavascript(
                    """(function(){
                        var eb = document.getElementById('exportBackdrop');
                        if (eb && eb.classList.contains('open')) { closeExportModal(); return 'closed'; }
                        var mb = document.getElementById('settingsBackdrop');
                        if (mb && mb.classList.contains('open')) { closeSettings(); return 'closed'; }
                        if (typeof previewSequenceRunning !== 'undefined' && previewSequenceRunning) {
                            document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape' }));
                            return 'closed';
                        }
                        return 'pass';
                    })()"""
                ) { res ->
                    if (res != "\"closed\"") {
                        isEnabled = false
                        onBackPressedDispatcher.onBackPressed()
                    }
                }
            }
        })

        webView.loadUrl("http://127.0.0.1:$port/")
    }

    private fun setBroadcastFullscreen(enable: Boolean) {
        runOnUiThread {
            isBroadcastFullscreen = enable
            val controller = WindowCompat.getInsetsController(window, window.decorView)
            if (enable) {
                requestedOrientation = ActivityInfo.SCREEN_ORIENTATION_SENSOR_LANDSCAPE
                controller.systemBarsBehavior = WindowInsetsControllerCompat.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE
                controller.hide(WindowInsetsCompat.Type.systemBars())
                root.setBackgroundColor(0xFF000000.toInt())
                root.setPadding(0, 0, 0, 0)
                webView.evaluateJavascript("document.body.classList.add('android-fs'); if (typeof syncCanvasScale === 'function') setTimeout(syncCanvasScale, 120);", null)
            } else {
                requestedOrientation = ActivityInfo.SCREEN_ORIENTATION_UNSPECIFIED
                controller.show(WindowInsetsCompat.Type.systemBars())
                controller.isAppearanceLightStatusBars = true
                root.setBackgroundColor(0xFFF3F5FA.toInt())
                webView.evaluateJavascript("document.body.classList.remove('android-fs'); if (typeof syncCanvasScale === 'function') setTimeout(syncCanvasScale, 120);", null)
                ViewCompat.requestApplyInsets(root)
            }
        }
    }

    private fun openOrShareLastVideo(share: Boolean) {
        val uri = renderManager.lastExportedUri
        runOnUiThread {
            try {
                if (uri == null) {
                    // Fallback: open system Videos / Gallery folder when user taps "打开" before exporting
                    val intent = Intent(Intent.ACTION_VIEW, MediaStore.Video.Media.EXTERNAL_CONTENT_URI)
                    startActivity(Intent.createChooser(intent, "打开手机视频相册"))
                    return@runOnUiThread
                }
                if (share) {
                    val intent = Intent(Intent.ACTION_SEND).apply {
                        type = "video/mp4"
                        putExtra(Intent.EXTRA_STREAM, uri)
                        addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
                    }
                    startActivity(Intent.createChooser(intent, "分享 1080p 体育播报视频"))
                } else {
                    val intent = Intent(Intent.ACTION_VIEW).apply {
                        setDataAndType(uri, "video/mp4")
                        addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
                    }
                    startActivity(Intent.createChooser(intent, "播放导出的 1080p 视频"))
                }
            } catch (_: Throwable) {}
        }
    }

    override fun onDestroy() {
        super.onDestroy()
        renderManager.cancel()
        webView.destroy()
        server.stop()
    }

    inner class AndroidBridge {
        @JavascriptInterface
        fun copyText(text: String): Boolean {
            return try {
                val cm = getSystemService(Context.CLIPBOARD_SERVICE) as ClipboardManager
                cm.setPrimaryClip(ClipData.newPlainText("campus_weekly_sports", text))
                true
            } catch (_: Throwable) {
                false
            }
        }

        @JavascriptInterface
        fun toggleBroadcastFullscreen() {
            setBroadcastFullscreen(!isBroadcastFullscreen)
        }

        @JavascriptInterface
        fun shareLastVideo() {
            openOrShareLastVideo(share = true)
        }

        @JavascriptInterface
        fun openLastVideo() {
            openOrShareLastVideo(share = false)
        }

        @JavascriptInterface
        fun saveJsonFile(filename: String, content: String): String {
            return try {
                val safeName = filename.replace(Regex("[\\\\/:*?\"<>|]"), "_")
                if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
                    val values = ContentValues().apply {
                        put(MediaStore.Downloads.DISPLAY_NAME, safeName)
                        put(MediaStore.Downloads.MIME_TYPE, "application/json")
                        put(MediaStore.Downloads.RELATIVE_PATH, Environment.DIRECTORY_DOWNLOADS + "/CampusWeeklySports")
                        put(MediaStore.Downloads.IS_PENDING, 1)
                    }
                    val uri = contentResolver.insert(MediaStore.Downloads.EXTERNAL_CONTENT_URI, values)
                        ?: return "ERROR:无法保存文件"
                    contentResolver.openOutputStream(uri)?.use { it.write(content.toByteArray(Charsets.UTF_8)) }
                    values.clear()
                    values.put(MediaStore.Downloads.IS_PENDING, 0)
                    contentResolver.update(uri, values, null, null)
                    "Download/CampusWeeklySports/$safeName"
                } else {
                    @Suppress("DEPRECATION")
                    val dir = File(Environment.getExternalStoragePublicDirectory(Environment.DIRECTORY_DOWNLOADS), "CampusWeeklySports")
                    dir.mkdirs()
                    val file = File(dir, safeName)
                    file.writeText(content, Charsets.UTF_8)
                    file.absolutePath
                }
            } catch (e: Throwable) {
                "ERROR:${e.message ?: "保存失败"}"
            }
        }
    }
}
