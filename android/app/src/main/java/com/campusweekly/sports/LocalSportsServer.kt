package com.campusweekly.sports

import android.content.Context
import org.json.JSONObject
import java.io.BufferedInputStream
import java.io.ByteArrayOutputStream
import java.io.OutputStream
import java.net.InetAddress
import java.net.ServerSocket
import java.net.Socket
import java.util.concurrent.Executors
import java.util.concurrent.atomic.AtomicBoolean

class LocalSportsServer(
    private val context: Context,
    private val storage: SportsStorage,
    private val renderManagerProvider: () -> AndroidRenderManager,
    private val onOpenLastVideo: () -> Unit,
) {
    private val running = AtomicBoolean(false)
    private var serverSocket: ServerSocket? = null
    private val executor = Executors.newCachedThreadPool()
    private val assetCache = HashMap<String, ByteArray>()

    var port: Int = 0
        private set

    fun start(): Int {
        val ss = ServerSocket(0, 64, InetAddress.getByName("127.0.0.1"))
        serverSocket = ss
        port = ss.localPort
        running.set(true)
        executor.execute {
            while (running.get()) {
                try {
                    val client = ss.accept()
                    executor.execute { handleClient(client) }
                } catch (_: Throwable) {
                    if (!running.get()) break
                }
            }
        }
        return port
    }

    fun stop() {
        running.set(false)
        try { serverSocket?.close() } catch (_: Throwable) {}
        executor.shutdownNow()
    }

    private fun handleClient(socket: Socket) {
        socket.use { sock ->
            sock.soTimeout = 30_000
            val input = BufferedInputStream(sock.getInputStream())
            val out = sock.getOutputStream()

            val requestLine = readLine(input) ?: return
            val parts = requestLine.split(" ")
            if (parts.size < 2) return
            val method = parts[0].uppercase()
            val fullTarget = parts[1]
            val rawPath = fullTarget.substringBefore("?")
            val query = fullTarget.substringAfter("?", "")

            val headers = HashMap<String, String>()
            while (true) {
                val line = readLine(input) ?: break
                if (line.isEmpty()) break
                val colon = line.indexOf(':')
                if (colon > 0) headers[line.substring(0, colon).trim().lowercase()] = line.substring(colon + 1).trim()
            }
            val contentLen = headers["content-length"]?.toIntOrNull() ?: 0
            val bodyBytes = if (contentLen > 0) readExact(input, contentLen) else ByteArray(0)

            try {
                when {
                    method == "GET" && (rawPath == "/" || rawPath == "/index.html" || rawPath == "/stage") ->
                        serveIndex(out, isExport = "export=1" in query)
                    method == "GET" && rawPath == "/android-mobile.css" ->
                        serveAsset(out, "android-mobile.css", "text/css; charset=utf-8", false)
                    method == "GET" && rawPath == "/android-bridge.js" ->
                        serveAsset(out, "android-bridge.js", "application/javascript; charset=utf-8", false)
                    method == "GET" && (rawPath == "/favicon.png" || rawPath == "/favicon.ico") ->
                        serveAsset(out, "web/favicon.png", "image/png", true)
                    method == "GET" && rawPath.startsWith("/logos/") ->
                        serveCachedFile(out, "web/logos/" + rawPath.removePrefix("/logos/").substringAfterLast('/'))
                    method == "GET" && rawPath.startsWith("/fonts/") ->
                        serveCachedFile(out, "web/fonts/" + rawPath.removePrefix("/fonts/").substringAfterLast('/'))
                    method == "GET" && rawPath == "/api/data" -> {
                        val cached = storage.loadSportsData()
                        val settings = storage.loadSettings()
                        sendJson(out, JSONObject().apply {
                            put("ok", true)
                            put("has_data", cached != null)
                            put("data", cached ?: JSONObject.NULL)
                            put("settings", settings)
                        })
                    }
                    method == "GET" && rawPath == "/api/health" ->
                        sendJson(out, JSONObject().put("ok", true).put("version", "2.0.0-android"))
                    method == "GET" && rawPath == "/api/render/status" ->
                        sendJson(out, renderManagerProvider().getStatus().put("ok", true))
                    method == "POST" && (rawPath == "/api/heartbeat" || rawPath == "/api/bye") ->
                        sendJson(out, JSONObject().put("ok", true))
                    method == "POST" && rawPath == "/api/fetch" -> handleFetch(out, parseJson(bodyBytes))
                    method == "POST" && rawPath == "/api/settings" -> handleSettings(out, parseJson(bodyBytes))
                    method == "POST" && rawPath == "/api/render/start" -> handleRenderStart(out, parseJson(bodyBytes))
                    method == "POST" && rawPath == "/api/render/cancel" -> {
                        renderManagerProvider().cancel()
                        sendJson(out, JSONObject().put("ok", true))
                    }
                    method == "POST" && (rawPath == "/api/render/pick_folder" || rawPath == "/api/render/set_dir") ->
                        sendJson(out, renderManagerProvider().getStatus().put("ok", true).put("cancelled", true))
                    method == "POST" && rawPath == "/api/render/open_folder" -> {
                        onOpenLastVideo()
                        sendJson(out, JSONObject().put("ok", true))
                    }
                    else -> sendBytes(out, 404, "text/plain", "Not Found".toByteArray(), false)
                }
            } catch (e: Throwable) {
                sendJson(out, JSONObject().put("ok", false).put("message", e.message ?: e.javaClass.simpleName), 500)
            }
        }
    }

    private fun serveIndex(out: OutputStream, isExport: Boolean) {
        var html = context.assets.open("web/index.html").use { it.readBytes() }.toString(Charsets.UTF_8)
        if (!isExport) {
            html = html.replace(
                "</head>",
                """  <link rel="stylesheet" href="/android-mobile.css" />
</head>"""
            )
            html = html.replace(
                "</body>",
                """  <script src="/android-bridge.js"></script>
</body>"""
            )
        }
        sendBytes(out, 200, "text/html; charset=utf-8", html.toByteArray(Charsets.UTF_8), false)
    }

    private fun serveAsset(out: OutputStream, path: String, contentType: String, cache: Boolean) {
        val bytes = try {
            context.assets.open(path).use { it.readBytes() }
        } catch (_: Throwable) {
            sendBytes(out, 404, "text/plain", "Not Found".toByteArray(), false)
            return
        }
        sendBytes(out, 200, contentType, bytes, cache)
    }

    private fun serveCachedFile(out: OutputStream, assetPath: String) {
        if (".." in assetPath) {
            sendBytes(out, 400, "text/plain", "Bad Request".toByteArray(), false)
            return
        }
        val bytes = try {
            synchronized(assetCache) {
                assetCache.getOrPut(assetPath) {
                    context.assets.open(assetPath).use { it.readBytes() }
                }
            }
        } catch (_: Throwable) {
            sendBytes(out, 404, "text/plain", "Not Found".toByteArray(), false)
            return
        }
        val ctype = when {
            assetPath.endsWith(".woff2", true) -> "font/woff2"
            assetPath.endsWith(".woff", true) -> "font/woff"
            assetPath.endsWith(".otf", true) -> "font/otf"
            assetPath.endsWith(".ttf", true) -> "font/ttf"
            assetPath.endsWith(".png", true) -> "image/png"
            assetPath.endsWith(".webp", true) -> "image/webp"
            assetPath.endsWith(".jpg", true) || assetPath.endsWith(".jpeg", true) -> "image/jpeg"
            assetPath.endsWith(".svg", true) -> "image/svg+xml"
            else -> "application/octet-stream"
        }
        sendBytes(out, 200, ctype, bytes, true)
    }

    private fun handleFetch(out: OutputStream, body: JSONObject) {
        val days = body.optInt("days", 7).coerceIn(1, 14)
        val settings = storage.loadSettings()
        val proxyUrl = if (body.has("proxy_url")) body.optString("proxy_url").trim() else settings.optString("proxy_url").trim()
        val data = SportsFetcher.fetchAll(days, proxyUrl)
        storage.saveSportsData(data)
        sendJson(out, JSONObject().put("ok", true).put("data", data))
    }

    private fun isValidProxyUrl(raw: String): Boolean {
        if (raw.isEmpty()) return true
        val lower = raw.lowercase()
        val okScheme = lower.startsWith("http://") || lower.startsWith("https://") ||
            lower.startsWith("socks5://") || lower.startsWith("socks5h://") || lower.startsWith("socks://")
        if (!okScheme) return false
        return try {
            val uri = java.net.URI(raw)
            !uri.host.isNullOrBlank()
        } catch (_: Throwable) {
            false
        }
    }

    private fun handleSettings(out: OutputStream, body: JSONObject) {
        if (body.has("proxy_url")) {
            val rawProxy = body.optString("proxy_url").trim()
            if (!isValidProxyUrl(rawProxy)) {
                sendJson(out, JSONObject().put("ok", false).put("message", "代理地址格式无效，请使用 http:// 或 socks5:// 开头（例如 http://127.0.0.1:7890）"), 400)
                return
            }
        }
        val settings = storage.loadSettings()
        for (k in listOf("proxy_url", "program_title", "top_n", "auto_interval", "bg_mode", "export_dir", "auto_fetch_on_open")) {
            if (body.has(k)) settings.put(k, body.get(k))
        }
        storage.saveSettings(settings)
        sendJson(out, JSONObject().put("ok", true).put("settings", settings))
    }

    private fun handleRenderStart(out: OutputStream, body: JSONObject) {
        val idsArr = body.optJSONArray("slide_ids")
        val slideIds = mutableListOf<String>()
        if (idsArr != null) {
            for (i in 0 until idsArr.length()) slideIds.add(idsArr.optString(i))
        }
        val fps = body.optInt("fps", 30)
        val holdSec = body.optDouble("hold_sec", 8.0)
        val bgMode = body.optString("bg_mode", "broadcast")
        val includeOpening = body.optBoolean("include_opening_stinger", true)
        val res = renderManagerProvider().startExport(slideIds, fps, holdSec, bgMode, includeOpening)
        sendJson(out, res, if (res.optBoolean("ok")) 200 else 400)
    }

    private fun parseJson(bytes: ByteArray): JSONObject =
        if (bytes.isEmpty()) JSONObject() else JSONObject(bytes.toString(Charsets.UTF_8))

    private fun sendJson(out: OutputStream, obj: JSONObject, status: Int = 200) {
        sendBytes(out, status, "application/json; charset=utf-8", obj.toString().toByteArray(Charsets.UTF_8), false)
    }

    private fun sendBytes(out: OutputStream, status: Int, contentType: String, data: ByteArray, cache: Boolean) {
        val stText = when (status) {
            200 -> "OK"
            400 -> "Bad Request"
            404 -> "Not Found"
            else -> "Internal Server Error"
        }
        val cacheHdr = if (cache) "public, max-age=86400" else "no-store, no-cache, must-revalidate"
        val hdr = "HTTP/1.1 $status $stText\r\n" +
            "Content-Type: $contentType\r\n" +
            "Content-Length: ${data.size}\r\n" +
            "Cache-Control: $cacheHdr\r\n" +
            "Connection: close\r\n\r\n"
        out.write(hdr.toByteArray(Charsets.US_ASCII))
        out.write(data)
        out.flush()
    }

    private fun readLine(input: BufferedInputStream): String? {
        val baos = ByteArrayOutputStream()
        var prev = -1
        while (true) {
            val b = input.read()
            if (b == -1) return if (baos.size() == 0) null else baos.toString("UTF-8")
            if (b == '\n'.code) {
                val bytes = baos.toByteArray()
                val len = if (prev == '\r'.code && bytes.isNotEmpty()) bytes.size - 1 else bytes.size
                return String(bytes, 0, len, Charsets.UTF_8)
            }
            baos.write(b)
            prev = b
        }
    }

    private fun readExact(input: BufferedInputStream, len: Int): ByteArray {
        val buf = ByteArray(len)
        var off = 0
        while (off < len) {
            val n = input.read(buf, off, len - off)
            if (n <= 0) break
            off += n
        }
        return buf
    }
}
