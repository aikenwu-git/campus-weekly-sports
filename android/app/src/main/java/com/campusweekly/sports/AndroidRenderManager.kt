package com.campusweekly.sports

import android.annotation.SuppressLint
import android.content.ContentValues
import android.content.Context
import android.graphics.Bitmap
import android.graphics.Canvas
import android.net.Uri
import android.os.Build
import android.os.Environment
import android.os.Handler
import android.os.Looper
import android.provider.MediaStore
import android.view.View
import android.view.ViewGroup
import android.webkit.JavascriptInterface
import android.webkit.WebView
import android.webkit.WebViewClient
import org.json.JSONArray
import org.json.JSONObject
import java.io.File
import java.io.FileInputStream
import java.security.SecureRandom
import java.time.LocalDateTime
import java.time.format.DateTimeFormatter
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.CountDownLatch
import java.util.concurrent.Executors
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicInteger
import java.util.concurrent.atomic.AtomicReference
import kotlin.math.max
import kotlin.math.min
import kotlin.math.round

class AndroidRenderManager(
    private val context: Context,
    private val serverUrlProvider: () -> String,
    private val offscreenHost: ViewGroup,
    private val onBusyChanged: (Boolean) -> Unit = {},
) {
    companion object {
        const val WIDTH = 1920
        const val HEIGHT = 1080
        val SUPPORTED_FPS = setOf(25, 30, 50, 60)
    }

    private val mainHandler = Handler(Looper.getMainLooper())
    private val workerExecutor = Executors.newSingleThreadExecutor()
    private val cancelFlag = AtomicBoolean(false)
    private val stateLock = Any()
    private val callSeq = AtomicInteger(1)
    private val pendingCalls = ConcurrentHashMap<Int, Pair<CountDownLatch, AtomicReference<Pair<Boolean, String>>>>()

    @Volatile
    var lastExportedUri: Uri? = null
        private set

    @Volatile
    var lastExportedFile: File? = null
        private set

    private var state: JSONObject = JSONObject().apply {
        put("status", "idle")
        put("job_id", "")
        put("percent", 0)
        put("label", "")
        put("fps", 60)
        put("width", WIDTH)
        put("height", HEIGHT)
        put("rendered_frames", 0)
        put("total_frames", 0)
        put("elapsed_sec", 0.0)
        put("result", JSONObject.NULL)
        put("error", "")
        put("exports_dir", "相册 / Movies/CampusWeeklySports")
        put("default_exports_dir", "相册 / Movies/CampusWeeklySports")
        put("has_ffmpeg", true)
        put("encoder_engine", "极速 GPU 渲染引擎 (OpenGL 合成 + MediaCodec 硬件加速)")
    }

    fun getStatus(): JSONObject = synchronized(stateLock) { JSONObject(state.toString()) }

    fun cancel() {
        cancelFlag.set(true)
    }

    private fun updateState(block: JSONObject.() -> Unit) {
        synchronized(stateLock) {
            state.block()
        }
    }

    fun startExport(
        slideIds: List<String>,
        fps: Int,
        holdSec: Double,
        bgMode: String,
        includeOpening: Boolean,
    ): JSONObject {
        val effFps = if (fps in SUPPORTED_FPS) fps else 60
        val effHold = holdSec.coerceIn(2.0, 20.0)
        synchronized(stateLock) {
            val st = state.optString("status")
            if (st == "running" || st == "muxing") {
                return JSONObject().put("ok", false).put("message", "当前已有渲染任务正在进行中")
            }
            val bytes = ByteArray(6)
            SecureRandom().nextBytes(bytes)
            val jobId = bytes.joinToString("") { "%02x".format(it) }
            cancelFlag.set(false)
            state.put("status", "running")
            state.put("job_id", jobId)
            state.put("percent", 1)
            state.put("label", "正在启动极速关键帧采集与 GPU 渲染管线…")
            state.put("fps", effFps)
            state.put("rendered_frames", 0)
            state.put("total_frames", 0)
            state.put("elapsed_sec", 0.0)
            state.put("result", JSONObject.NULL)
            state.put("error", "")

            workerExecutor.execute {
                runJob(slideIds, effFps, effHold, bgMode, includeOpening)
            }
            return JSONObject().put("ok", true).put("job_id", jobId)
        }
    }

    private inner class ExportJsBridge {
        @JavascriptInterface
        fun resolve(callId: Int, jsonResult: String) {
            pendingCalls.remove(callId)?.let { (latch, ref) ->
                ref.set(true to jsonResult)
                latch.countDown()
            }
        }

        @JavascriptInterface
        fun reject(callId: Int, errorMsg: String) {
            pendingCalls.remove(callId)?.let { (latch, ref) ->
                ref.set(false to errorMsg)
                latch.countDown()
            }
        }
    }

    private fun evalAsyncJs(wv: WebView, expr: String, timeoutSec: Long = 30L): String {
        val id = callSeq.getAndIncrement()
        val latch = CountDownLatch(1)
        val ref = AtomicReference<Pair<Boolean, String>>(false to "JS call timeout")
        pendingCalls[id] = latch to ref

        val wrapped = """
            (function(){
                Promise.resolve().then(function(){ return ($expr); }).then(
                    function(val){ window.__AndroidExportBridge.resolve($id, JSON.stringify(val === undefined ? null : val)); },
                    function(err){ window.__AndroidExportBridge.reject($id, String(err && err.message ? err.message : err)); }
                );
            })();
        """.trimIndent()

        mainHandler.post { wv.evaluateJavascript(wrapped, null) }
        if (!latch.await(timeoutSec, TimeUnit.SECONDS)) {
            pendingCalls.remove(id)
            throw RuntimeException("离屏舞台渲染响应超时")
        }
        val (ok, payload) = ref.get()
        if (!ok) throw RuntimeException("舞台渲染脚本异常: $payload")
        return payload
    }

    private fun captureNewBitmap(wv: WebView, transparentBg: Boolean = false): Bitmap {
        val bmp = Bitmap.createBitmap(WIDTH, HEIGHT, Bitmap.Config.ARGB_8888)
        val latch = CountDownLatch(1)
        val err = AtomicReference<Throwable?>(null)
        mainHandler.post {
            try {
                if (transparentBg) {
                    wv.setLayerType(View.LAYER_TYPE_SOFTWARE, null)
                    wv.setBackgroundColor(0x00000000)
                } else {
                    wv.setLayerType(View.LAYER_TYPE_NONE, null)
                    wv.setBackgroundColor(0xFF000000.toInt())
                }
                wv.invalidate()
                wv.postVisualStateCallback(System.nanoTime(), object : WebView.VisualStateCallback() {
                    override fun onComplete(requestId: Long) {
                        try {
                            val canvas = Canvas(bmp)
                            if (transparentBg) {
                                canvas.drawColor(0x00000000, android.graphics.PorterDuff.Mode.CLEAR)
                            } else {
                                canvas.drawColor(0xFF000000.toInt())
                            }
                            wv.draw(canvas)
                        } catch (t: Throwable) {
                            err.set(t)
                        } finally {
                            latch.countDown()
                        }
                    }
                })
            } catch (t: Throwable) {
                err.set(t)
                latch.countDown()
            }
        }
        if (!latch.await(15, TimeUnit.SECONDS)) {
            bmp.recycle()
            throw RuntimeException("帧画面采集超时")
        }
        err.get()?.let {
            bmp.recycle()
            throw it
        }
        return bmp
    }

    @SuppressLint("SetJavaScriptEnabled")
    private fun createOffscreenWebView(url: String): WebView {
        val ref = AtomicReference<WebView>()
        val pageLoaded = CountDownLatch(1)
        mainHandler.post {
            val wv = WebView(context).apply {
                settings.javaScriptEnabled = true
                settings.domStorageEnabled = true
                settings.useWideViewPort = false
                settings.loadWithOverviewMode = false
                isVerticalScrollBarEnabled = false
                isHorizontalScrollBarEnabled = false
                setBackgroundColor(0xFF000000.toInt())
                addJavascriptInterface(ExportJsBridge(), "__AndroidExportBridge")
                webViewClient = object : WebViewClient() {
                    override fun onPageFinished(view: WebView?, loadedUrl: String?) {
                        pageLoaded.countDown()
                    }
                }
            }
            val lp = ViewGroup.LayoutParams(WIDTH, HEIGHT)
            offscreenHost.removeAllViews()
            offscreenHost.addView(wv, lp)
            wv.measure(
                View.MeasureSpec.makeMeasureSpec(WIDTH, View.MeasureSpec.EXACTLY),
                View.MeasureSpec.makeMeasureSpec(HEIGHT, View.MeasureSpec.EXACTLY),
            )
            wv.layout(0, 0, WIDTH, HEIGHT)
            ref.set(wv)
            wv.loadUrl(url)
        }
        if (!pageLoaded.await(25, TimeUnit.SECONDS)) {
            throw RuntimeException("离屏舞台加载超时")
        }
        return ref.get()
    }

    private fun destroyOffscreenWebView(wv: WebView?) {
        if (wv == null) return
        val latch = CountDownLatch(1)
        mainHandler.post {
            try {
                offscreenHost.removeView(wv)
                wv.stopLoading()
                wv.destroy()
            } catch (_: Throwable) {}
            latch.countDown()
        }
        latch.await(5, TimeUnit.SECONDS)
    }

    private fun publishToGallery(tmpMp4: File, fileName: String): Pair<Uri?, String> {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
            val values = ContentValues().apply {
                put(MediaStore.Video.Media.DISPLAY_NAME, fileName)
                put(MediaStore.Video.Media.MIME_TYPE, "video/mp4")
                put(MediaStore.Video.Media.RELATIVE_PATH, Environment.DIRECTORY_MOVIES + "/CampusWeeklySports")
                put(MediaStore.Video.Media.IS_PENDING, 1)
            }
            val resolver = context.contentResolver
            val uri = resolver.insert(MediaStore.Video.Media.EXTERNAL_CONTENT_URI, values)
                ?: throw RuntimeException("无法写入手机相册 Movies 目录")
            resolver.openOutputStream(uri)?.use { out ->
                FileInputStream(tmpMp4).use { inp -> inp.copyTo(out, 256 * 1024) }
            }
            values.clear()
            values.put(MediaStore.Video.Media.IS_PENDING, 0)
            resolver.update(uri, values, null, null)
            return uri to "相册 / Movies/CampusWeeklySports/$fileName"
        } else {
            @Suppress("DEPRECATION")
            val dir = File(Environment.getExternalStoragePublicDirectory(Environment.DIRECTORY_MOVIES), "CampusWeeklySports")
            dir.mkdirs()
            val dst = File(dir, fileName)
            tmpMp4.copyTo(dst, overwrite = true)
            return Uri.fromFile(dst) to dst.absolutePath
        }
    }

    private fun runJob(
        slideIds: List<String>,
        fps: Int,
        holdSec: Double,
        bgMode: String,
        includeOpening: Boolean,
    ) {
        val tStart = System.nanoTime()
        var wv: WebView? = null
        var encoder: HardwareMp4Encoder? = null
        val tmpMp4 = File(context.cacheDir, "export_tmp_${System.currentTimeMillis()}.mp4")
        val capturedBitmaps = HashMap<String, Bitmap>()
        val sportColors = HashMap<String, String>()
        onBusyChanged(true)

        try {
            val targetUrl = "${serverUrlProvider().trimEnd('/')}/?stage=1&export=1&bg=$bgMode"
            wv = createOffscreenWebView(targetUrl)

            var ready = false
            for (i in 0 until 200) {
                if (cancelFlag.get()) throw InterruptedException("已取消渲染")
                if (evalAsyncJs(wv, "Boolean(window.__exportApi && window.__exportApi.isReady())") == "true") {
                    ready = true
                    break
                }
                Thread.sleep(100)
            }
            if (!ready) throw RuntimeException("舞台数据加载超时，请先抓取赛事数据后再导出")

            val planOpts = JSONObject().apply {
                put("slideIds", JSONArray(slideIds))
                put("fps", fps)
                put("holdSec", holdSec)
                put("includeOpeningStinger", includeOpening)
                put("useBrowserEncoder", false)
            }
            val planJson = JSONObject(evalAsyncJs(wv, "window.__exportApi.prepare($planOpts)"))
            val segments = planJson.optJSONArray("segments") ?: JSONArray()
            val totalFrames = planJson.optInt("totalFrames", 0)
            if (segments.length() == 0 || totalFrames <= 0) {
                throw RuntimeException("没有可渲染的模板画面，请至少勾选 1 个有数据的模板")
            }

            // Query sport accent colors from page's SLIDES/SPORT_LOGOS table
            val colorMapJson = JSONObject(
                evalAsyncJs(
                    wv,
                    "(function(){var m={};SLIDES.forEach(function(s,i){var lg=SPORT_LOGOS[s.sportKey]||SPORT_LOGOS.f1;m[String(i)]={key:s.sportKey,color:lg.color||'#E10600'};});return m;})()"
                )
            )

            // PHASE 1: Capture ONLY unique keyframes (~12-18 total!) + transparent 3D emblem badges!
            val keyTasks = mutableListOf<Triple<String, Int, Double>>() // (cacheKey, segIdx, seekMs)
            val badgeTasks = mutableListOf<Pair<String, Int>>() // (cacheKey, toSlideIdx)
            val plannedKeys = HashSet<String>()

            for (sIdx in 0 until segments.length()) {
                val seg = segments.getJSONObject(sIdx)
                val type = seg.optString("type")
                when (type) {
                    "intro_hold" -> {
                        if (plannedKeys.add("intro")) keyTasks.add(Triple("intro", sIdx, 3000.0))
                    }
                    "hold" -> {
                        val k = "slide_${seg.optInt("toSlide")}_${seg.optInt("toPage")}"
                        if (plannedKeys.add(k)) keyTasks.add(Triple(k, sIdx, seg.optDouble("durationMs", 8000.0)))
                    }
                    "stinger" -> {
                        val toS = seg.optInt("toSlide")
                        val info = colorMapJson.optJSONObject(toS.toString())
                        val sportKey = info?.optString("key") ?: "s_$toS"
                        sportColors[sportKey] = info?.optString("color") ?: "#E10600"
                        val k = "stinger_$sportKey"
                        if (plannedKeys.add(k)) badgeTasks.add(k to toS)
                    }
                }
            }

            val totalKeyCount = keyTasks.size + badgeTasks.size
            updateState {
                put("total_frames", totalFrames)
                put("percent", 4)
                put("label", "极速采集 $totalKeyCount 张关键画板与 3D 徽章…")
            }

            var doneKeyCount = 0
            for ((cacheKey, segIdx, seekMs) in keyTasks) {
                if (cancelFlag.get()) throw InterruptedException("已取消渲染")
                evalAsyncJs(wv, "window.__exportApi.seekSegment($segIdx, $seekMs)")
                capturedBitmaps[cacheKey] = captureNewBitmap(wv, transparentBg = false)
                doneKeyCount++
                val pct = 4 + (doneKeyCount * 26) / max(1, totalKeyCount)
                val elapsed = round((System.nanoTime() - tStart) / 1e8) / 10.0
                updateState {
                    put("percent", pct)
                    put("elapsed_sec", elapsed)
                    put("label", "极速采集关键画板 $doneKeyCount/$totalKeyCount…")
                }
            }

            // Capture transparent 3D monolith + kinetic title badge per sport (for GPU 3D perspective stinger!)
            for ((cacheKey, toSlideIdx) in badgeTasks) {
                if (cancelFlag.get()) throw InterruptedException("已取消渲染")
                evalAsyncJs(wv, "window.__exportApi.showStingerBadgeOnly($toSlideIdx)")
                capturedBitmaps[cacheKey] = captureNewBitmap(wv, transparentBg = true)
                doneKeyCount++
                val pct = 4 + (doneKeyCount * 26) / max(1, totalKeyCount)
                val elapsed = round((System.nanoTime() - tStart) / 1e8) / 10.0
                updateState {
                    put("percent", pct)
                    put("elapsed_sec", elapsed)
                    put("label", "采集 3D 金属徽章 $doneKeyCount/$totalKeyCount…")
                }
            }
            if (badgeTasks.isNotEmpty()) {
                evalAsyncJs(wv, "window.__exportApi.restoreFromBadgeOnly()")
            }

            // Release offscreen WebView immediately to free 100% RAM/GPU for hardware encoding!
            destroyOffscreenWebView(wv)
            wv = null

            // PHASE 2: Pure GPU OpenGL ES 2.0 + Hardware MediaCodec encoding of ALL frames at 60fps!
            encoder = HardwareMp4Encoder(tmpMp4, WIDTH, HEIGHT, fps, bitrate = 12_000_000)
            encoder.start()

            var renderedFrames = 0
            val fallbackBlack = Bitmap.createBitmap(WIDTH, HEIGHT, Bitmap.Config.ARGB_8888).apply { eraseColor(0xFF000000.toInt()) }
            capturedBitmaps["__black__"] = fallbackBlack

            fun getSlideBmp(slideIdx: Int, page: Int): Bitmap =
                if (slideIdx == -2) capturedBitmaps["intro"] ?: fallbackBlack
                else capturedBitmaps["slide_${slideIdx}_$page"] ?: fallbackBlack

            for (sIdx in 0 until segments.length()) {
                if (cancelFlag.get()) throw InterruptedException("已取消渲染")
                val seg = segments.getJSONObject(sIdx)
                val type = seg.optString("type")
                val segFrames = seg.optInt("frames", 0)
                val segLabel = seg.optString("label").ifBlank { "片段 ${sIdx + 1}/${segments.length()}" }

                when (type) {
                    "intro_hold" -> {
                        encoder.encodeStaticRepeat(capturedBitmaps["intro"] ?: fallbackBlack, segFrames)
                    }
                    "hold" -> {
                        val bmp = getSlideBmp(seg.optInt("toSlide"), seg.optInt("toPage"))
                        encoder.encodeStaticRepeat(bmp, segFrames)
                    }
                    "outro_fade" -> {
                        val bmp = getSlideBmp(seg.optInt("fromSlide"), seg.optInt("fromPage"))
                        encoder.encodeFadeToBlack(bmp, segFrames)
                    }
                    "outro_black" -> {
                        encoder.encodePureBlack(segFrames)
                    }
                    "intro_exit" -> {
                        val fromBmp = capturedBitmaps["intro"] ?: fallbackBlack
                        val toBmp = getSlideBmp(seg.optInt("toSlide"), seg.optInt("toPage"))
                        encoder.encodeTransition(HardwareMp4Encoder.MODE_INTRO_EXIT, fromBmp, toBmp, null, segFrames)
                    }
                    "entrance" -> {
                        val toBmp = getSlideBmp(seg.optInt("toSlide"), seg.optInt("toPage"))
                        encoder.encodeTransition(HardwareMp4Encoder.MODE_INTRO_EXIT, fallbackBlack, toBmp, null, segFrames)
                    }
                    "same_slide" -> {
                        val fromBmp = getSlideBmp(seg.optInt("fromSlide"), seg.optInt("fromPage"))
                        val toBmp = getSlideBmp(seg.optInt("toSlide"), seg.optInt("toPage"))
                        encoder.encodeTransition(HardwareMp4Encoder.MODE_SAME_SLIDE, fromBmp, toBmp, null, segFrames)
                    }
                    "same_sport" -> {
                        val fromBmp = getSlideBmp(seg.optInt("fromSlide"), seg.optInt("fromPage"))
                        val toBmp = getSlideBmp(seg.optInt("toSlide"), seg.optInt("toPage"))
                        encoder.encodeTransition(HardwareMp4Encoder.MODE_SAME_SPORT, fromBmp, toBmp, null, segFrames)
                    }
                    "stinger" -> {
                        val fromBmp = getSlideBmp(seg.optInt("fromSlide", -2), seg.optInt("fromPage", 0))
                        val toS = seg.optInt("toSlide")
                        val toBmp = getSlideBmp(toS, seg.optInt("toPage"))
                        val info = colorMapJson.optJSONObject(toS.toString())
                        val sportKey = info?.optString("key") ?: "s_$toS"
                        val accent = sportColors[sportKey] ?: "#E10600"
                        val stingerBmp = capturedBitmaps["stinger_$sportKey"] ?: toBmp
                        encoder.encodeTransition(HardwareMp4Encoder.MODE_STINGER, fromBmp, toBmp, stingerBmp, segFrames, accent)
                    }
                    else -> {
                        val bmp = getSlideBmp(seg.optInt("toSlide"), seg.optInt("toPage"))
                        encoder.encodeStaticRepeat(bmp, segFrames)
                    }
                }

                renderedFrames += segFrames
                val pct = 30 + min(65, (renderedFrames * 65) / max(1, totalFrames))
                val elapsed = round((System.nanoTime() - tStart) / 1e8) / 10.0
                updateState {
                    put("rendered_frames", renderedFrames)
                    put("percent", pct)
                    put("elapsed_sec", elapsed)
                    put("label", "GPU 极速硬件合成：$segLabel")
                }
            }

            updateState {
                put("status", "muxing")
                put("percent", 97)
                put("label", "正在封装 MP4 并保存至手机相册…")
            }

            encoder.finish()
            encoder = null

            val tsStr = LocalDateTime.now().format(DateTimeFormatter.ofPattern("yyyyMMdd_HHmmss"))
            val outName = "sports_broadcast_${tsStr}_1080p_${fps}fps.mp4"
            val (savedUri, displayPath) = publishToGallery(tmpMp4, outName)
            lastExportedUri = savedUri
            lastExportedFile = tmpMp4

            val renderSec = round((System.nanoTime() - tStart) / 1e8) / 10.0
            val durationSec = round((totalFrames.toDouble() / fps.toDouble()) * 10.0) / 10.0
            val sizeMb = round((tmpMp4.length().toDouble() / (1024.0 * 1024.0)) * 100.0) / 100.0

            val resultObj = JSONObject().apply {
                put("filename", outName)
                put("path", displayPath)
                put("width", WIDTH)
                put("height", HEIGHT)
                put("fps", fps)
                put("duration_sec", durationSec)
                put("size_mb", sizeMb)
                put("render_sec", renderSec)
            }
            updateState {
                put("status", "done")
                put("percent", 100)
                put("rendered_frames", totalFrames)
                put("elapsed_sec", renderSec)
                put("label", "已保存至 $displayPath")
                put("result", resultObj)
            }
        } catch (e: InterruptedException) {
            updateState {
                put("status", "cancelled")
                put("label", "已取消导出")
                put("error", "用户已手动取消渲染")
            }
        } catch (e: Throwable) {
            updateState {
                put("status", "error")
                put("label", "导出失败")
                put("error", e.message ?: e.javaClass.simpleName)
            }
        } finally {
            onBusyChanged(false)
            try { encoder?.release() } catch (_: Throwable) {}
            destroyOffscreenWebView(wv)
            for (b in capturedBitmaps.values) {
                if (!b.isRecycled) b.recycle()
            }
            capturedBitmaps.clear()
            if (lastExportedFile != tmpMp4) tmpMp4.delete()
        }
    }
}
