package com.campusweekly.sports

import android.graphics.Bitmap
import android.graphics.Color
import android.media.MediaCodec
import android.media.MediaCodecInfo
import android.media.MediaFormat
import android.media.MediaMuxer
import android.opengl.EGL14
import android.opengl.EGLConfig
import android.opengl.EGLContext
import android.opengl.EGLDisplay
import android.opengl.EGLExt
import android.opengl.EGLSurface
import android.opengl.GLES20
import android.opengl.GLUtils
import android.view.Surface
import java.io.File
import java.nio.ByteBuffer
import java.nio.ByteOrder
import java.nio.FloatBuffer

/**
 * Broadcast-grade Android Hardware GPU Encoder (MediaCodec H.264 + OpenGL ES 2.0).
 *
 * Recreates ALL 5 layers of the original broadcast animation at pure GPU speed (100-400 fps):
 *  - Twin interlocking beveled carbon-steel 3D doors with brushed micro-grain & glowing sport trim
 *  - 3D perspective studio floor grid + volumetric radial spotlight + horizontal laser flare beam
 *  - Pseudo-3D perspective-rotating glass-metal emblem monolith (rotateY + Z-zoom + diagonal glass sheen)
 *  - 10-row staggered cubic-bezier wave entrance on leaderboard & score slides (header locked on same-slide)
 *  - Smooth outro fade-to-black & zero-flash handoff into static holds
 */
class HardwareMp4Encoder(
    private val outputFile: File,
    private val width: Int = 1920,
    private val height: Int = 1080,
    private val fps: Int = 60,
    private val bitrate: Int = 12_000_000,
) {
    companion object {
        const val MODE_STATIC = 0
        const val MODE_SAME_SLIDE = 1
        const val MODE_SAME_SPORT = 2
        const val MODE_STINGER = 3
        const val MODE_INTRO_EXIT = 4
    }

    private lateinit var codec: MediaCodec
    private lateinit var muxer: MediaMuxer
    private lateinit var inputSurface: Surface
    private var trackIndex = -1
    private var muxerStarted = false
    private val bufferInfo = MediaCodec.BufferInfo()
    private var frameIndex = 0L

    private var eglDisplay: EGLDisplay = EGL14.EGL_NO_DISPLAY
    private var eglContext: EGLContext = EGL14.EGL_NO_CONTEXT
    private var eglSurface: EGLSurface = EGL14.EGL_NO_SURFACE
    private var program = 0
    private val texIds = IntArray(3)

    private var aPosLoc = 0
    private var aTexLoc = 0
    private var uTexALoc = 0
    private var uTexBLoc = 0
    private var uTexCLoc = 0
    private var uModeLoc = 0
    private var uProgLoc = 0
    private var uFadeLoc = 0
    private var uAccentLoc = 0

    private lateinit var vertexBuf: FloatBuffer
    private lateinit var texBuf: FloatBuffer

    fun start() {
        val format = MediaFormat.createVideoFormat(MediaFormat.MIMETYPE_VIDEO_AVC, width, height).apply {
            setInteger(MediaFormat.KEY_COLOR_FORMAT, MediaCodecInfo.CodecCapabilities.COLOR_FormatSurface)
            setInteger(MediaFormat.KEY_BIT_RATE, bitrate)
            setInteger(MediaFormat.KEY_FRAME_RATE, fps)
            setInteger(MediaFormat.KEY_I_FRAME_INTERVAL, 1)
        }
        codec = MediaCodec.createEncoderByType(MediaFormat.MIMETYPE_VIDEO_AVC)
        codec.configure(format, null, null, MediaCodec.CONFIGURE_FLAG_ENCODE)
        inputSurface = codec.createInputSurface()
        codec.start()

        outputFile.parentFile?.mkdirs()
        muxer = MediaMuxer(outputFile.absolutePath, MediaMuxer.OutputFormat.MUXER_OUTPUT_MPEG_4)

        initEgl()
        initGlProgram()
    }

    fun uploadTexture(slot: Int, bitmap: Bitmap) {
        GLES20.glActiveTexture(GLES20.GL_TEXTURE0 + slot)
        GLES20.glBindTexture(GLES20.GL_TEXTURE_2D, texIds[slot])
        GLUtils.texImage2D(GLES20.GL_TEXTURE_2D, 0, bitmap, 0)
    }

    fun submitGpuFrame(
        mode: Int,
        progress: Float,
        fade: Float = 1f,
        accentHex: String = "#E10600",
    ) {
        drainEncoder(false)
        val c = try { Color.parseColor(accentHex) } catch (_: Throwable) { 0xFFE10600.toInt() }
        val r = Color.red(c) / 255f
        val g = Color.green(c) / 255f
        val b = Color.blue(c) / 255f

        GLES20.glViewport(0, 0, width, height)
        GLES20.glUseProgram(program)

        for (s in 0..2) {
            GLES20.glActiveTexture(GLES20.GL_TEXTURE0 + s)
            GLES20.glBindTexture(GLES20.GL_TEXTURE_2D, texIds[s])
        }
        GLES20.glUniform1i(uTexALoc, 0)
        GLES20.glUniform1i(uTexBLoc, 1)
        GLES20.glUniform1i(uTexCLoc, 2)
        GLES20.glUniform1i(uModeLoc, mode)
        GLES20.glUniform1f(uProgLoc, progress.coerceIn(0f, 1f))
        GLES20.glUniform1f(uFadeLoc, fade.coerceIn(0f, 1f))
        GLES20.glUniform3f(uAccentLoc, r, g, b)

        GLES20.glEnableVertexAttribArray(aPosLoc)
        GLES20.glVertexAttribPointer(aPosLoc, 2, GLES20.GL_FLOAT, false, 0, vertexBuf)
        GLES20.glEnableVertexAttribArray(aTexLoc)
        GLES20.glVertexAttribPointer(aTexLoc, 2, GLES20.GL_FLOAT, false, 0, texBuf)
        GLES20.glDrawArrays(GLES20.GL_TRIANGLE_STRIP, 0, 4)

        val ptsNs = frameIndex * 1_000_000_000L / fps
        EGLExt.eglPresentationTimeANDROID(eglDisplay, eglSurface, ptsNs)
        EGL14.eglSwapBuffers(eglDisplay, eglSurface)
        frameIndex++
    }

    fun encodeStaticRepeat(bitmap: Bitmap, repeatCount: Int, fade: Float = 1f) {
        if (repeatCount <= 0) return
        uploadTexture(0, bitmap)
        for (i in 0 until repeatCount) {
            submitGpuFrame(MODE_STATIC, 0f, fade)
        }
    }

    fun encodeFadeToBlack(bitmap: Bitmap, frameCount: Int) {
        if (frameCount <= 0) return
        uploadTexture(0, bitmap)
        for (i in 0 until frameCount) {
            val k = i.toFloat() / (frameCount - 1).coerceAtLeast(1).toFloat()
            val ease = if (k < 0.5f) 2f * k * k else 1f - (-2f * k + 2f) * (-2f * k + 2f) / 2f
            submitGpuFrame(MODE_STATIC, 0f, 1f - ease)
        }
    }

    fun encodePureBlack(frameCount: Int) {
        for (i in 0 until frameCount) {
            submitGpuFrame(MODE_STATIC, 0f, 0f)
        }
    }

    fun encodeTransition(
        mode: Int,
        fromBmp: Bitmap,
        toBmp: Bitmap,
        badgeBmp: Bitmap?,
        frameCount: Int,
        accentHex: String = "#E10600",
    ) {
        if (frameCount <= 0) return
        uploadTexture(0, fromBmp)
        uploadTexture(1, toBmp)
        if (badgeBmp != null) uploadTexture(2, badgeBmp)
        for (i in 0 until frameCount) {
            val p = i.toFloat() / (frameCount - 1).coerceAtLeast(1).toFloat()
            submitGpuFrame(mode, p, 1f, accentHex)
        }
    }

    fun finish() {
        try {
            drainEncoder(true)
        } finally {
            release()
        }
    }

    fun release() {
        try {
            GLES20.glDeleteTextures(3, texIds, 0)
            if (program != 0) {
                GLES20.glDeleteProgram(program)
                program = 0
            }
        } catch (_: Throwable) {}
        try {
            if (eglDisplay != EGL14.EGL_NO_DISPLAY) {
                EGL14.eglMakeCurrent(eglDisplay, EGL14.EGL_NO_SURFACE, EGL14.EGL_NO_SURFACE, EGL14.EGL_NO_CONTEXT)
                if (eglSurface != EGL14.EGL_NO_SURFACE) EGL14.eglDestroySurface(eglDisplay, eglSurface)
                if (eglContext != EGL14.EGL_NO_CONTEXT) EGL14.eglDestroyContext(eglDisplay, eglContext)
                EGL14.eglTerminate(eglDisplay)
            }
        } catch (_: Throwable) {}
        eglDisplay = EGL14.EGL_NO_DISPLAY
        eglSurface = EGL14.EGL_NO_SURFACE
        eglContext = EGL14.EGL_NO_CONTEXT

        try { codec.stop() } catch (_: Throwable) {}
        try { codec.release() } catch (_: Throwable) {}
        try { inputSurface.release() } catch (_: Throwable) {}
        try {
            if (muxerStarted) muxer.stop()
            muxer.release()
        } catch (_: Throwable) {}
    }

    private fun drainEncoder(endOfStream: Boolean) {
        if (endOfStream) codec.signalEndOfInputStream()
        while (true) {
            val outIdx = codec.dequeueOutputBuffer(bufferInfo, if (endOfStream) 10_000L else 0L)
            when {
                outIdx == MediaCodec.INFO_TRY_AGAIN_LATER -> {
                    if (!endOfStream) return
                }
                outIdx == MediaCodec.INFO_OUTPUT_FORMAT_CHANGED -> {
                    if (muxerStarted) throw RuntimeException("Format changed twice")
                    trackIndex = muxer.addTrack(codec.outputFormat)
                    muxer.start()
                    muxerStarted = true
                }
                outIdx >= 0 -> {
                    val encodedData = codec.getOutputBuffer(outIdx) ?: throw RuntimeException("Null encoder buffer")
                    if ((bufferInfo.flags and MediaCodec.BUFFER_FLAG_CODEC_CONFIG) != 0) {
                        bufferInfo.size = 0
                    }
                    if (bufferInfo.size != 0 && muxerStarted) {
                        encodedData.position(bufferInfo.offset)
                        encodedData.limit(bufferInfo.offset + bufferInfo.size)
                        muxer.writeSampleData(trackIndex, encodedData, bufferInfo)
                    }
                    codec.releaseOutputBuffer(outIdx, false)
                    if ((bufferInfo.flags and MediaCodec.BUFFER_FLAG_END_OF_STREAM) != 0) return
                }
            }
        }
    }

    private fun initEgl() {
        eglDisplay = EGL14.eglGetDisplay(EGL14.EGL_DEFAULT_DISPLAY)
        val version = IntArray(2)
        if (!EGL14.eglInitialize(eglDisplay, version, 0, version, 1)) throw RuntimeException("EGL init failed")
        val attribList = intArrayOf(
            EGL14.EGL_RED_SIZE, 8,
            EGL14.EGL_GREEN_SIZE, 8,
            EGL14.EGL_BLUE_SIZE, 8,
            EGL14.EGL_ALPHA_SIZE, 8,
            EGL14.EGL_RENDERABLE_TYPE, EGL14.EGL_OPENGL_ES2_BIT,
            0x3142, 1,
            EGL14.EGL_NONE
        )
        val configs = arrayOfNulls<EGLConfig>(1)
        val numConfigs = IntArray(1)
        if (!EGL14.eglChooseConfig(eglDisplay, attribList, 0, configs, 0, 1, numConfigs, 0) || numConfigs[0] <= 0) {
            throw RuntimeException("Unable to find RGB8888 recordable EGL config")
        }
        val ctxAttribs = intArrayOf(EGL14.EGL_CONTEXT_CLIENT_VERSION, 2, EGL14.EGL_NONE)
        eglContext = EGL14.eglCreateContext(eglDisplay, configs[0], EGL14.EGL_NO_CONTEXT, ctxAttribs, 0)
        eglSurface = EGL14.eglCreateWindowSurface(eglDisplay, configs[0], inputSurface, intArrayOf(EGL14.EGL_NONE), 0)
        if (!EGL14.eglMakeCurrent(eglDisplay, eglSurface, eglSurface, eglContext)) throw RuntimeException("eglMakeCurrent failed")
    }

    private fun initGlProgram() {
        val vs = """
            attribute vec2 aPos;
            attribute vec2 aTex;
            varying vec2 vTex;
            void main() {
                gl_Position = vec4(aPos, 0.0, 1.0);
                vTex = aTex;
            }
        """.trimIndent()

        // Authentic 5-layer Broadcast GPU Shader:
        //  0: static / outro fade-to-black
        //  1: same_slide (header locked + 10-row staggered cubic-bezier cascade!)
        //  2: same_sport (header subtle glide + 10-row staggered cubic-bezier cascade!)
        //  3: stinger (Twin beveled carbon-steel 3D doors + 3D perspective studio floor grid
        //              + volumetric spotlight + laser flare beam + pseudo-3D rotating emblem monolith
        //              with glass sheen + staggered row entrance as doors burst open!)
        //  4: intro_exit (zoom crossfade + staggered row cascade)
        val fs = """
            precision highp float;
            varying vec2 vTex;
            uniform sampler2D uTexA;
            uniform sampler2D uTexB;
            uniform sampler2D uTexC;
            uniform int uMode;
            uniform float uProg;
            uniform float uFade;
            uniform vec3 uAccent;

            float easeOutQuart(float t) {
                float u = 1.0 - clamp(t, 0.0, 1.0);
                return 1.0 - u * u * u * u;
            }
            float easeInOutQuart(float t) {
                float x = clamp(t, 0.0, 1.0);
                return x < 0.5 ? 8.0 * x * x * x * x : 1.0 - pow(-2.0 * x + 2.0, 4.0) / 2.0;
            }
            float easeOutCubic(float t) {
                float u = 1.0 - clamp(t, 0.0, 1.0);
                return 1.0 - u * u * u;
            }

            // Staggered 10-row wave entrance matching original broadcast CSS feel!
            vec3 sampleStaggeredBoard(vec2 uv, float p, bool lockHeader, bool blendFromA) {
                if (p >= 0.995) {
                    return texture2D(uTexB, uv).rgb;
                }
                // Top header bar (0.0 .. 0.155)
                if (uv.y < 0.155) {
                    if (lockHeader) return texture2D(uTexB, uv).rgb;
                    if (p < 0.22) {
                        float k = clamp(p / 0.22, 0.0, 1.0);
                        vec2 ua = vec2(uv.x, uv.y - 0.008 * k);
                        return mix(texture2D(uTexA, clamp(ua, 0.0, 1.0)).rgb, vec3(0.03, 0.04, 0.07), k * 0.85);
                    } else {
                        float e = easeOutCubic((p - 0.22) / 0.45);
                        vec2 ub = vec2(uv.x, uv.y + 0.008 * (1.0 - e));
                        return mix(vec3(0.03, 0.04, 0.07), texture2D(uTexB, clamp(ub, 0.0, 1.0)).rgb, e);
                    }
                }
                // Footer bar (0.945 .. 1.0)
                if (uv.y > 0.945) {
                    float e = easeOutCubic(clamp((p - 0.18) / 0.45, 0.0, 1.0));
                    return blendFromA ? mix(texture2D(uTexA, uv).rgb, texture2D(uTexB, uv).rgb, e) : texture2D(uTexB, uv).rgb;
                }

                // Body: 10 horizontal broadcast rows cascading top-to-bottom!
                float rowIdx = floor(clamp((uv.y - 0.155) / 0.079, 0.0, 9.0));
                if (blendFromA && p < 0.20) {
                    // Quick smooth exit of outgoing board
                    float k = clamp(p / 0.20, 0.0, 1.0);
                    float eOut = k * k;
                    vec2 ua = vec2(uv.x + 0.022 * eOut, uv.y);
                    vec3 cA = texture2D(uTexA, clamp(ua, 0.0, 1.0)).rgb;
                    return mix(cA, vec3(0.03, 0.04, 0.07), eOut * 0.92);
                }

                float bodyP = blendFromA ? clamp((p - 0.18) / 0.82, 0.0, 1.0) : p;
                float delay = rowIdx * 0.042;
                float localT = clamp((bodyP - delay) / 0.56, 0.0, 1.0);
                float e = easeOutQuart(localT);
                float xShift = (1.0 - e) * 0.046;
                float yShift = (1.0 - e) * 0.008;
                vec2 ub = vec2(uv.x - xShift, uv.y - yShift);
                vec3 bgDark = vec3(0.028, 0.038, 0.068);
                if (ub.x < 0.0 || ub.x > 1.0) return bgDark;
                vec3 cB = texture2D(uTexB, clamp(ub, 0.0, 1.0)).rgb;
                return mix(bgDark, cB, e);
            }

            // Brushed carbon-steel door surface
            vec3 carbonSteel(vec2 uv, float shiftX, bool isRight) {
                vec2 p = vec2(uv.x - shiftX, uv.y);
                float brush = sin((p.x * 180.0 - p.y * 140.0) * 3.14159) * 0.5 + 0.5;
                float grain = smoothstep(0.75, 0.95, brush) * 0.022;
                vec3 base = isRight
                    ? mix(vec3(0.055, 0.082, 0.149), vec3(0.020, 0.031, 0.059), p.y)
                    : mix(vec3(0.051, 0.075, 0.133), vec3(0.024, 0.035, 0.067), p.y);
                float glowDist = length((p - vec2(isRight ? 0.55 : 0.45, 0.5)) * vec2(1.4, 1.1));
                float radGlow = exp(-glowDist * glowDist * 3.2) * (isRight ? 0.14 : 0.05);
                return base + vec3(grain) + (isRight ? uAccent * radGlow : vec3(radGlow));
            }

            void main() {
                vec2 uv = vTex;
                if (uMode == 0) {
                    gl_FragColor = vec4(texture2D(uTexA, uv).rgb * uFade, 1.0);
                    return;
                }
                if (uMode == 1) {
                    gl_FragColor = vec4(sampleStaggeredBoard(uv, uProg, true, true), 1.0);
                    return;
                }
                if (uMode == 2) {
                    gl_FragColor = vec4(sampleStaggeredBoard(uv, uProg, false, true), 1.0);
                    return;
                }
                if (uMode == 4) {
                    if (uProg < 0.30) {
                        float k = easeInOutQuart(uProg / 0.30);
                        vec2 ua = (uv - 0.5) / (1.0 + 0.045 * k) + 0.5;
                        vec3 cA = texture2D(uTexA, clamp(ua, 0.0, 1.0)).rgb;
                        gl_FragColor = vec4(mix(cA, vec3(0.028, 0.038, 0.068), k), 1.0);
                    } else {
                        float k = (uProg - 0.30) / 0.70;
                        gl_FragColor = vec4(sampleStaggeredBoard(uv, k, false, false), 1.0);
                    }
                    return;
                }

                // =====================================================================
                // MODE 3: AUTHENTIC 5-LAYER 3D METALLIC STINGER (0.0 -> 1.0 over 2.5s)
                // =====================================================================
                float p = uProg;

                // 1. Background stage with depth push (scale 1.0 -> 0.955 -> 1.0)
                float stageScale = 1.0;
                if (p < 0.30) stageScale = mix(1.0, 0.955, easeInOutQuart(p / 0.30));
                else if (p < 0.68) stageScale = 0.955;
                else if (p < 0.94) stageScale = mix(0.955, 1.0, easeInOutQuart((p - 0.68) / 0.26));

                vec2 sUv = (uv - 0.5) / stageScale + 0.5;
                vec3 stageCol;
                if (p < 0.58) {
                    stageCol = texture2D(uTexA, clamp(sUv, 0.0, 1.0)).rgb;
                } else {
                    // Incoming board cascades its rows smoothly as the 3D doors burst open!
                    float revP = clamp((p - 0.64) / 0.34, 0.0, 1.0);
                    stageCol = sampleStaggeredBoard(clamp(sUv, 0.0, 1.0), revP, false, false);
                }

                // 2. Twin Interlocking Beveled Carbon-Steel 3D Doors
                // Door shift: 0->0.30 closes (-1.10->0), 0.30->0.68 locked (0), 0.68->0.94 opens (0->-1.14)
                float doorOpen = 0.0;
                if (p < 0.30) doorOpen = 1.0 - easeInOutQuart(p / 0.30);
                else if (p < 0.68) doorOpen = 0.0;
                else if (p < 0.94) doorOpen = easeInOutQuart((p - 0.68) / 0.26);
                else doorOpen = 1.0;

                float leftShift = -doorOpen * 0.72;
                float rightShift = doorOpen * 0.72;
                // Angled interlocking seam: top ~0.58, bottom ~0.44
                float leftSeam = mix(0.575, 0.445, uv.y) + leftShift;
                float rightSeam = mix(0.555, 0.425, uv.y) + rightShift;

                float inLeft = 1.0 - smoothstep(leftSeam - 0.004, leftSeam + 0.004, uv.x);
                float inRight = smoothstep(rightSeam - 0.004, rightSeam + 0.004, uv.x);

                vec3 col = stageCol;
                if (inLeft > 0.001) {
                    vec3 dL = carbonSteel(uv, leftShift, false);
                    float edgeDist = abs(uv.x - leftSeam);
                    float neon = exp(-pow(edgeDist / 0.011, 2.0));
                    float core = exp(-pow(edgeDist / 0.0032, 2.0));
                    dL += uAccent * neon * 0.95 + vec3(1.0) * core * 0.85;
                    col = mix(col, dL, inLeft);
                }
                if (inRight > 0.001) {
                    vec3 dR = carbonSteel(uv, rightShift, true);
                    float edgeDist = abs(uv.x - rightSeam);
                    float neon = exp(-pow(edgeDist / 0.010, 2.0));
                    float core = exp(-pow(edgeDist / 0.003, 2.0));
                    dR += uAccent * neon * 0.85 + vec3(1.0) * core * 0.75;
                    col = mix(col, dR, inRight);
                }

                // 3. Studio Chamber Volumetric Spotlight + 3D Perspective Floor Grid + Laser Flare Beam
                float chamberAlpha = 0.0;
                if (p > 0.16 && p < 0.88) {
                    if (p < 0.34) chamberAlpha = easeOutCubic((p - 0.16) / 0.18);
                    else if (p < 0.68) chamberAlpha = 1.0;
                    else chamberAlpha = 1.0 - easeOutCubic((p - 0.68) / 0.20);
                }

                if (chamberAlpha > 0.001) {
                    // Volumetric spotlight behind emblem + floor rim glow
                    float sp1 = exp(-dot((uv - vec2(0.5, 0.44)) * vec2(2.2, 1.8), (uv - vec2(0.5, 0.44)) * vec2(2.2, 1.8)));
                    float sp2 = exp(-dot((uv - vec2(0.5, 0.96)) * vec2(1.4, 2.6), (uv - vec2(0.5, 0.96)) * vec2(1.4, 2.6)));
                    col += uAccent * (sp1 * 0.30 + sp2 * 0.24) * chamberAlpha;

                    // Real procedural 3D perspective studio floor grid (below horizon y=0.62)
                    if (uv.y > 0.62) {
                        float fy = (uv.y - 0.60);
                        float zDepth = 0.28 / max(fy, 0.015);
                        float gx = (uv.x - 0.5) * zDepth * 3.8;
                        float gz = zDepth * 2.2 - p * 1.4;
                        float lx = abs(fract(gx) - 0.5);
                        float lz = abs(fract(gz) - 0.5);
                        float gridLine = max(1.0 - smoothstep(0.0, 0.032, lx), 1.0 - smoothstep(0.0, 0.032, lz));
                        float floorFade = smoothstep(0.62, 0.78, uv.y) * exp(-pow((uv.x - 0.5) * 2.2, 2.0));
                        col += mix(vec3(0.75, 0.85, 1.0), uAccent, 0.35) * gridLine * floorFade * 0.26 * chamberAlpha;
                    }
                }

                // Horizontal laser flare beam strike (y=0.453)
                if (p > 0.20 && p < 0.86) {
                    float flareScale = 0.0;
                    float flareAlpha = 0.0;
                    if (p < 0.35) {
                        float k = easeOutQuart((p - 0.20) / 0.15);
                        flareScale = k;
                        flareAlpha = 0.92 * k;
                    } else if (p < 0.68) {
                        float k = (p - 0.35) / 0.33;
                        flareScale = mix(1.0, 0.68, k);
                        flareAlpha = mix(0.92, 0.32, k);
                    } else {
                        float k = (p - 0.68) / 0.18;
                        flareScale = mix(0.68, 1.12, k);
                        flareAlpha = 0.32 * (1.0 - k);
                    }
                    float dx = abs(uv.x - 0.5) / max(0.001, flareScale * 0.52);
                    if (dx < 1.0) {
                        float dy = abs(uv.y - 0.453);
                        float horiz = 1.0 - smoothstep(0.0, 1.0, dx);
                        float coreLine = exp(-pow(dy / 0.0022, 2.0));
                        float haloLine = exp(-pow(dy / 0.018, 2.0));
                        col += (vec3(1.0) * coreLine + uAccent * haloLine * 0.9) * horiz * flareAlpha;
                    }
                }

                // 4. Pseudo-3D Perspective Glass-Metal Emblem Monolith + Kinetic Title (uTexC transparent badge)
                if (p > 0.15 && p < 0.90) {
                    float mAlpha = 0.0;
                    float mScale = 1.0;
                    float rotY = 0.0;
                    float yOff = 0.0;

                    if (p < 0.40) {
                        float k = easeOutQuart((p - 0.15) / 0.25);
                        mAlpha = k;
                        mScale = mix(0.76, 1.0, k);
                        rotY = mix(-0.78, -0.16, k);
                        yOff = mix(0.022, 0.0, k);
                    } else if (p < 0.66) {
                        float k = (p - 0.40) / 0.26;
                        mAlpha = 1.0;
                        mScale = mix(1.0, 1.025, k);
                        rotY = mix(-0.16, 0.16, k);
                        yOff = 0.0;
                    } else {
                        float k = easeInOutQuart((p - 0.66) / 0.24);
                        mAlpha = 1.0 - k;
                        mScale = mix(1.025, 1.15, k);
                        rotY = mix(0.16, 0.72, k);
                        yOff = mix(0.0, -0.018, k);
                    }

                    // Pseudo-3D perspective foreshortening simulating CSS rotateY + perspective(1250px)
                    vec2 rel = uv - vec2(0.5, 0.5 + yOff);
                    float cosY = max(0.32, cos(rotY));
                    float sinY = sin(rotY);
                    float persp = 1.0 + rel.x * sinY * 0.48;
                    vec2 bUv = vec2(rel.x / (cosY * mScale) * persp, rel.y / mScale * persp) + 0.5;

                    if (bUv.x >= 0.15 && bUv.x <= 0.85 && bUv.y >= 0.10 && bUv.y <= 0.90) {
                        vec4 badge = texture2D(uTexC, bUv);
                        float a = badge.a * mAlpha;
                        if (a > 0.005) {
                            // Android ARGB_8888 Bitmap is premultiplied alpha -> proper SRC_OVER blending!
                            vec3 bRgb = badge.rgb * mAlpha;
                            // Diagonal glass metallic sheen sweeping across monolith (0.28 -> 0.66)
                            if (p > 0.28 && p < 0.66) {
                                float sk = (p - 0.28) / 0.38;
                                float diag = (bUv.x - 0.5) * 0.85 + (bUv.y - 0.5) * 0.45;
                                float sheenPos = mix(-0.28, 0.28, sk);
                                float sheen = exp(-pow((diag - sheenPos) / 0.045, 2.0)) * 0.42 * a;
                                bRgb = clamp(bRgb + vec3(sheen), 0.0, 1.0);
                            }
                            col = col * (1.0 - a) + bRgb;
                        }
                    }
                }

                gl_FragColor = vec4(clamp(col, 0.0, 1.0), 1.0);
            }
        """.trimIndent()

        val vShader = compileShader(GLES20.GL_VERTEX_SHADER, vs)
        val fShader = compileShader(GLES20.GL_FRAGMENT_SHADER, fs)
        program = GLES20.glCreateProgram()
        GLES20.glAttachShader(program, vShader)
        GLES20.glAttachShader(program, fShader)
        GLES20.glLinkProgram(program)

        aPosLoc = GLES20.glGetAttribLocation(program, "aPos")
        aTexLoc = GLES20.glGetAttribLocation(program, "aTex")
        uTexALoc = GLES20.glGetUniformLocation(program, "uTexA")
        uTexBLoc = GLES20.glGetUniformLocation(program, "uTexB")
        uTexCLoc = GLES20.glGetUniformLocation(program, "uTexC")
        uModeLoc = GLES20.glGetUniformLocation(program, "uMode")
        uProgLoc = GLES20.glGetUniformLocation(program, "uProg")
        uFadeLoc = GLES20.glGetUniformLocation(program, "uFade")
        uAccentLoc = GLES20.glGetUniformLocation(program, "uAccent")

        val verts = floatArrayOf(-1f, -1f, 1f, -1f, -1f, 1f, 1f, 1f)
        val texs = floatArrayOf(0f, 1f, 1f, 1f, 0f, 0f, 1f, 0f)
        vertexBuf = ByteBuffer.allocateDirect(verts.size * 4).order(ByteOrder.nativeOrder()).asFloatBuffer().put(verts).apply { position(0) }
        texBuf = ByteBuffer.allocateDirect(texs.size * 4).order(ByteOrder.nativeOrder()).asFloatBuffer().put(texs).apply { position(0) }

        GLES20.glGenTextures(3, texIds, 0)
        for (id in texIds) {
            GLES20.glBindTexture(GLES20.GL_TEXTURE_2D, id)
            GLES20.glTexParameteri(GLES20.GL_TEXTURE_2D, GLES20.GL_TEXTURE_MIN_FILTER, GLES20.GL_LINEAR)
            GLES20.glTexParameteri(GLES20.GL_TEXTURE_2D, GLES20.GL_TEXTURE_MAG_FILTER, GLES20.GL_LINEAR)
            GLES20.glTexParameteri(GLES20.GL_TEXTURE_2D, GLES20.GL_TEXTURE_WRAP_S, GLES20.GL_CLAMP_TO_EDGE)
            GLES20.glTexParameteri(GLES20.GL_TEXTURE_2D, GLES20.GL_TEXTURE_WRAP_T, GLES20.GL_CLAMP_TO_EDGE)
        }
    }

    private fun compileShader(type: Int, src: String): Int {
        val shader = GLES20.glCreateShader(type)
        GLES20.glShaderSource(shader, src)
        GLES20.glCompileShader(shader)
        return shader
    }
}
