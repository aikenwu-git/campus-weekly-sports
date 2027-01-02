"""High-speed multi-worker deterministic 1920x1080 H.264 MP4 renderer.

Uses parallel headless Edge (--disable-gpu for 18x faster screenshot readback)
streaming high-quality frames concurrently into portable FFmpeg libx264
(BT.709, yuv420p TV range, faststart) at exact 25 / 30 / 50 / 60 fps CFR,
with automatic WebCodecs fallback if FFmpeg is absent.
"""

from __future__ import annotations

import base64
import concurrent.futures
import hashlib
import json
import os
import secrets
import shutil
import socket
import struct
import subprocess
import sys
import tempfile
import threading
import time
import urllib.request
from datetime import datetime
from pathlib import Path
from typing import Any, Callable, Dict, List, Optional, Tuple

from mp4_muxer import mux_h264_mp4

WIDTH = 1920
HEIGHT = 1080
SUPPORTED_FPS = (25, 30, 50, 60)


def find_browser_exe() -> Optional[str]:
    """Locate Edge, Chrome, or Chromium across Windows, macOS, and Linux."""
    if os.name == "nt":
        candidates = [
            r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe",
            r"C:\Program Files\Microsoft\Edge\Application\msedge.exe",
            r"C:\Program Files\Google\Chrome\Application\chrome.exe",
            r"C:\Program Files (x86)\Google\Chrome\Application\chrome.exe",
            shutil.which("msedge") or "",
            shutil.which("chrome") or "",
        ]
    elif sys.platform == "darwin":
        candidates = [
            "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
            "/Applications/Microsoft Edge.app/Contents/MacOS/Microsoft Edge",
            "/Applications/Chromium.app/Contents/MacOS/Chromium",
            "/Applications/Brave Browser.app/Contents/MacOS/Brave Browser",
            shutil.which("google-chrome") or "",
            shutil.which("chromium") or "",
        ]
    else:
        candidates = [
            shutil.which("google-chrome") or "",
            shutil.which("google-chrome-stable") or "",
            shutil.which("chromium") or "",
            shutil.which("chromium-browser") or "",
            shutil.which("microsoft-edge") or "",
            shutil.which("microsoft-edge-stable") or "",
            "/usr/bin/google-chrome",
            "/usr/bin/chromium",
            "/usr/bin/chromium-browser",
        ]
    for path in candidates:
        if path and os.path.isfile(path):
            return path
    return None


_ENCODER_CACHE: Dict[str, Tuple[str, List[str], str]] = {}
_ENCODER_CACHE_LOCK = threading.Lock()


def probe_best_h264_encoder(ffmpeg_exe: str) -> Tuple[str, List[str], str]:
    """Use NVIDIA NVENC if present (fast + clean); otherwise multi-core libx264 superfast + GOP-repeat."""
    with _ENCODER_CACHE_LOCK:
        cached = _ENCODER_CACHE.get(ffmpeg_exe)
        if cached is not None:
            return cached

    creationflags = getattr(subprocess, "CREATE_NO_WINDOW", 0)
    # Note: NVIDIA NVENC beats CPU libx264; integrated AMD AMF is slower than 16-thread libx264 + GOP-repeat.
    candidates: List[Tuple[str, List[str], str]] = [
        (
            "h264_nvenc",
            ["-c:v", "h264_nvenc", "-preset", "p4", "-rc", "vbr", "-cq", "18", "-b:v", "0", "-bf", "0", "-pix_fmt", "yuv420p"],
            "FFmpeg NVENC GPU 极速合成",
        ),
        (
            "h264_qsv",
            ["-c:v", "h264_qsv", "-preset", "faster", "-global_quality", "18", "-bf", "0", "-pix_fmt", "yuv420p"],
            "FFmpeg Intel QSV 硬件加速",
        ),
    ]
    fallback: Tuple[str, List[str], str] = (
        "libx264",
        ["-c:v", "libx264", "-preset", "ultrafast", "-crf", "15", "-x264-params", "qpmin=10:ipratio=1.05", "-profile:v", "high", "-level", "4.2", "-bf", "0", "-pix_fmt", "yuv420p"],
        "FFmpeg 关键帧原生转场引擎 (x264 极速并发)",
    )

    chosen = fallback
    for codec_name, codec_args, label in candidates:
        test_cmd = [
            ffmpeg_exe,
            "-y",
            "-hide_banner",
            "-loglevel",
            "error",
            "-f",
            "lavfi",
            "-i",
            "color=c=black:s=1920x1080:r=60:d=0.05",
            *codec_args,
            "-f",
            "null",
            "-",
        ]
        try:
            r = subprocess.run(
                test_cmd,
                stdout=subprocess.DEVNULL,
                stderr=subprocess.DEVNULL,
                timeout=4.0,
                creationflags=creationflags,
            )
            if r.returncode == 0:
                chosen = (codec_name, codec_args, label)
                break
        except Exception:
            continue

    with _ENCODER_CACHE_LOCK:
        _ENCODER_CACHE[ffmpeg_exe] = chosen
    return chosen


def find_ffmpeg_exe(base_dir: Path) -> Optional[str]:
    """Locate portable FFmpeg inside PyInstaller MEIPASS bundle, app tools/, Documents tools/, or PATH."""
    ff_name = "ffmpeg.exe" if os.name == "nt" else "ffmpeg"
    candidates: List[str] = []
    meipass = getattr(sys, "_MEIPASS", None)
    if meipass:
        mp = Path(meipass)
        candidates.append(str(mp / "tools" / ff_name))
        candidates.append(str(mp / ff_name))
    docs = Path.home() / "Documents"
    candidates.extend(
        [
            str(base_dir / "tools" / ff_name),
            str(base_dir / ff_name),
            str(docs / "CampusWeeklySports" / "tools" / ff_name),
            shutil.which("ffmpeg") or "",
        ]
    )
    for path in candidates:
        if path and os.path.isfile(path):
            if os.name != "nt" and not os.access(path, os.X_OK):
                try:
                    os.chmod(path, 0o755)
                except Exception:
                    pass
            return path
    return None


def resolve_default_exports_dir(base_dir: Path) -> Path:
    """Use Windows Downloads folder by default; fall back to Documents/CampusWeeklySports/exports."""
    downloads = Path.home() / "Downloads"
    if downloads.exists() and downloads.is_dir():
        return downloads
    docs = Path.home() / "Documents"
    fallback = (docs / "CampusWeeklySports" / "exports") if docs.exists() else (Path.home() / ".CampusWeeklySports" / "exports")
    fallback.mkdir(parents=True, exist_ok=True)
    return fallback


def _pick_free_port() -> int:
    with socket.socket(socket.AF_INET, socket.SOCK_STREAM) as s:
        s.bind(("127.0.0.1", 0))
        return int(s.getsockname()[1])


class _SimpleWS:
    """Minimal stdlib RFC 6455 WebSocket client for localhost Chrome DevTools Protocol."""

    def __init__(self, ws_url: str, timeout: float = 30.0) -> None:
        if not ws_url.startswith("ws://"):
            raise ValueError(f"Unsupported WS URL: {ws_url}")
        rest = ws_url[5:]
        host_port, _, path = rest.partition("/")
        path = "/" + path
        host, _, port_s = host_port.partition(":")
        port = int(port_s or "80")

        self.sock = socket.create_connection((host, port), timeout=timeout)
        self.sock.settimeout(timeout)

        key = base64.b64encode(secrets.token_bytes(16)).decode("ascii")
        req = (
            f"GET {path} HTTP/1.1\r\n"
            f"Host: {host}:{port}\r\n"
            f"Upgrade: websocket\r\n"
            f"Connection: Upgrade\r\n"
            f"Sec-WebSocket-Key: {key}\r\n"
            f"Sec-WebSocket-Version: 13\r\n\r\n"
        ).encode("ascii")
        self.sock.sendall(req)

        buf = b""
        while b"\r\n\r\n" not in buf:
            chunk = self.sock.recv(4096)
            if not chunk:
                raise ConnectionError("WebSocket handshake closed unexpectedly")
            buf += chunk
        header_part, self._extra = buf.split(b"\r\n\r\n", 1)
        if b"101 " not in header_part.split(b"\r\n", 1)[0]:
            raise ConnectionError(f"WebSocket handshake failed: {header_part[:120]!r}")
        expected_accept = base64.b64encode(
            hashlib.sha1((key + "258EAFA5-E914-47DA-95CA-C5AB0DC85B11").encode("ascii")).digest()
        ).decode("ascii")
        if expected_accept.encode("ascii") not in header_part:
            raise ConnectionError("Invalid Sec-WebSocket-Accept")

    def _recv_exact(self, n: int) -> bytes:
        chunks = []
        if self._extra:
            take = self._extra[:n]
            self._extra = self._extra[n:]
            chunks.append(take)
            n -= len(take)
        while n > 0:
            data = self.sock.recv(min(n, 262144))
            if not data:
                raise ConnectionError("WebSocket connection closed while reading")
            chunks.append(data)
            n -= len(data)
        return b"".join(chunks)

    def send_text(self, text: str) -> None:
        payload = text.encode("utf-8")
        mask = secrets.token_bytes(4)
        length = len(payload)
        header = bytearray([0x81])
        if length < 126:
            header.append(0x80 | length)
        elif length <= 0xFFFF:
            header.append(0x80 | 126)
            header.extend(struct.pack(">H", length))
        else:
            header.append(0x80 | 127)
            header.extend(struct.pack(">Q", length))
        header.extend(mask)
        masked = bytes(b ^ mask[i & 3] for i, b in enumerate(payload))
        self.sock.sendall(bytes(header) + masked)

    def _send_pong(self, payload: bytes) -> None:
        mask = secrets.token_bytes(4)
        length = len(payload)
        header = bytearray([0x8A, 0x80 | length])
        header.extend(mask)
        masked = bytes(b ^ mask[i & 3] for i, b in enumerate(payload))
        self.sock.sendall(bytes(header) + masked)

    def recv_text(self) -> str:
        msg_chunks: List[bytes] = []
        while True:
            b1, b2 = self._recv_exact(2)
            fin = (b1 & 0x80) != 0
            opcode = b1 & 0x0F
            masked = (b2 & 0x80) != 0
            length = b2 & 0x7F
            if length == 126:
                length = struct.unpack(">H", self._recv_exact(2))[0]
            elif length == 127:
                length = struct.unpack(">Q", self._recv_exact(8))[0]
            mask_key = self._recv_exact(4) if masked else None
            payload = self._recv_exact(length)
            if mask_key:
                payload = bytes(b ^ mask_key[i & 3] for i, b in enumerate(payload))

            if opcode == 0x9:  # ping
                self._send_pong(payload)
                continue
            if opcode == 0x8:  # close
                raise ConnectionError("WebSocket closed by remote")
            if opcode in (0x1, 0x2, 0x0):
                msg_chunks.append(payload)
                if fin:
                    return b"".join(msg_chunks).decode("utf-8", errors="replace")

    def close(self) -> None:
        try:
            self.sock.close()
        except Exception:
            pass


class _CDPClient:
    """Minimal synchronous Chrome DevTools Protocol client over _SimpleWS."""

    def __init__(self, ws_url: str, timeout: float = 45.0) -> None:
        self.ws = _SimpleWS(ws_url, timeout=timeout)
        self._id = 0

    def call(self, method: str, params: Optional[Dict[str, Any]] = None) -> Dict[str, Any]:
        self._id += 1
        req_id = self._id
        self.ws.send_text(json.dumps({"id": req_id, "method": method, "params": params or {}}))
        while True:
            raw = self.ws.recv_text()
            msg = json.loads(raw)
            if msg.get("id") == req_id:
                if "error" in msg:
                    raise RuntimeError(f"CDP {method} failed: {msg['error']}")
                return msg.get("result") or {}

    def eval_js(self, expr: str, await_promise: bool = True) -> Any:
        res = self.call(
            "Runtime.evaluate",
            {
                "expression": expr,
                "awaitPromise": await_promise,
                "returnByValue": True,
            },
        )
        if "exceptionDetails" in res:
            desc = (
                res["exceptionDetails"].get("exception", {}).get("description")
                or res["exceptionDetails"].get("text")
                or str(res["exceptionDetails"])
            )
            raise RuntimeError(f"JS exception during render: {desc}")
        return (res.get("result") or {}).get("value")

    def close(self) -> None:
        self.ws.close()


class _HeadlessWorker:
    """Manages one isolated headless Edge CDP instance."""

    def __init__(self, browser_exe: str, target_url: str, disable_gpu: bool = True) -> None:
        self.tmp_profile = tempfile.mkdtemp(prefix="sports_render_w_")
        self.cdp_port = _pick_free_port()
        self.proc: Optional[subprocess.Popen] = None
        self.cdp: Optional[_CDPClient] = None
        self._browser_exe = browser_exe
        self._target_url = target_url
        self._disable_gpu = disable_gpu

    def start(self, cancel_event: threading.Event) -> None:
        creationflags = getattr(subprocess, "CREATE_NO_WINDOW", 0)
        cmd = [
            self._browser_exe,
            "--headless=new",
            f"--remote-debugging-port={self.cdp_port}",
            f"--user-data-dir={self.tmp_profile}",
            "--window-size=1280,720",
            "--force-device-scale-factor=1.5",
            "--hide-scrollbars",
            "--disable-background-timer-throttling",
            "--disable-renderer-backgrounding",
            "--disable-backgrounding-occluded-windows",
            "--no-first-run",
            "--no-default-browser-check",
        ]
        if self._disable_gpu:
            cmd.append("--disable-gpu")
        cmd.append(self._target_url)

        self.proc = subprocess.Popen(
            cmd,
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
            creationflags=creationflags,
        )

        ws_url = ""
        for _ in range(80):
            if cancel_event.is_set():
                raise InterruptedError("已取消渲染")
            try:
                with urllib.request.urlopen(f"http://127.0.0.1:{self.cdp_port}/json", timeout=1.5) as r:
                    targets = json.loads(r.read().decode("utf-8"))
                for tg in targets:
                    if tg.get("type") == "page" and tg.get("webSocketDebuggerUrl"):
                        ws_url = tg["webSocketDebuggerUrl"]
                        break
                if ws_url:
                    break
            except Exception:
                time.sleep(0.1)
        if not ws_url:
            raise RuntimeError("离屏浏览器启动超时，未能建立渲染通道")

        self.cdp = _CDPClient(ws_url, timeout=60.0)
        self.cdp.call("Page.enable")
        self.cdp.call("Runtime.enable")
        self.cdp.call(
            "Emulation.setDeviceMetricsOverride",
            {
                "width": 1280,
                "height": 720,
                "deviceScaleFactor": 1.5,
                "mobile": False,
            },
        )
        for _ in range(250):
            if cancel_event.is_set():
                raise InterruptedError("已取消渲染")
            if self.cdp.eval_js("Boolean(window.__exportApi && window.__exportApi.isReady())"):
                return
            time.sleep(0.1)
        raise RuntimeError("舞台数据加载超时，请先抓取赛事数据后再导出")

    def close(self) -> None:
        if self.cdp is not None:
            self.cdp.close()
            self.cdp = None
        if self.proc is not None:
            try:
                self.proc.terminate()
                self.proc.wait(timeout=3)
            except Exception:
                try:
                    self.proc.kill()
                except Exception:
                    pass
            self.proc = None
        shutil.rmtree(self.tmp_profile, ignore_errors=True)


def parse_h264_upload_blob(blob: bytes) -> Tuple[bytes, List[Tuple[bool, bytes]]]:
    """Parse binary H.264 stream uploaded by WebCodecs VideoEncoder."""
    if len(blob) < 12 or blob[:4] != b"H264":
        raise ValueError("Invalid H.264 upload payload header")
    off = 4
    (avcc_len,) = struct.unpack_from(">I", blob, off)
    off += 4
    avcc = blob[off : off + avcc_len]
    off += avcc_len
    (count,) = struct.unpack_from(">I", blob, off)
    off += 4
    meta: List[Tuple[bool, int]] = []
    for _ in range(count):
        is_key = blob[off] != 0
        (sz,) = struct.unpack_from(">I", blob, off + 1)
        off += 5
        meta.append((is_key, sz))
    samples: List[Tuple[bool, bytes]] = []
    for is_key, sz in meta:
        samples.append((is_key, blob[off : off + sz]))
        off += sz
    return avcc, samples


class RenderManager:
    """Manages one active 1920x1080 MP4 background render job and export directory."""

    def __init__(self, base_dir: Path, server_url_fn: Callable[[], str], initial_export_dir: str = "") -> None:
        self.base_dir = base_dir
        self.default_exports_dir = resolve_default_exports_dir(base_dir)
        self.exports_dir = self.default_exports_dir
        if initial_export_dir:
            try:
                p = Path(initial_export_dir).expanduser()
                p.mkdir(parents=True, exist_ok=True)
                if p.is_dir():
                    self.exports_dir = p
            except Exception:
                pass
        self._server_url_fn = server_url_fn

        self._lock = threading.Lock()
        self._cancel_event = threading.Event()
        self._upload_event = threading.Event()
        self._uploaded_blob: Optional[bytes] = None
        self._active_job_id: Optional[str] = None
        self._state: Dict[str, Any] = {
            "status": "idle",
            "job_id": "",
            "percent": 0,
            "label": "",
            "fps": 50,
            "width": WIDTH,
            "height": HEIGHT,
            "rendered_frames": 0,
            "total_frames": 0,
            "elapsed_sec": 0.0,
            "result": None,
            "error": "",
            "exports_dir": str(self.exports_dir),
            "encoder_engine": "",
        }

    def set_exports_dir(self, path_str: str) -> Path:
        raw = (path_str or "").strip()
        target = self.default_exports_dir if not raw else Path(raw).expanduser()
        target.mkdir(parents=True, exist_ok=True)
        if not target.is_dir():
            raise ValueError("所选路径不是有效文件夹")
        with self._lock:
            self.exports_dir = target
            self._state["exports_dir"] = str(target)
        return target

    def is_busy(self) -> bool:
        with self._lock:
            return self._state.get("status") in ("running", "muxing")

    def get_status(self) -> Dict[str, Any]:
        ffmpeg_exe = find_ffmpeg_exe(self.base_dir)
        enc_label = "浏览器内置 H.264 编码器"
        if ffmpeg_exe:
            _, _, enc_name = probe_best_h264_encoder(ffmpeg_exe)
            enc_label = f"{enc_name} · 智能去重"
        with self._lock:
            snap = dict(self._state)
            snap["exports_dir"] = str(self.exports_dir)
            snap["default_exports_dir"] = str(self.default_exports_dir)
            snap["has_ffmpeg"] = bool(ffmpeg_exe)
            snap["encoder_engine"] = enc_label
            return snap

    def receive_upload(self, job_id: str, blob: bytes) -> bool:
        with self._lock:
            if job_id != self._active_job_id:
                return False
            self._uploaded_blob = blob
        self._upload_event.set()
        return True

    def cancel(self) -> None:
        self._cancel_event.set()

    def start_export(
        self,
        slide_ids: List[str],
        fps: int = 50,
        hold_sec: float = 8.0,
        bg_mode: str = "broadcast",
        include_opening_stinger: bool = True,
    ) -> Dict[str, Any]:
        fps_i = int(fps or 50)
        fps_val = fps_i if fps_i in SUPPORTED_FPS else 50
        hold_sec = max(2.0, min(20.0, float(hold_sec or 8.0)))
        browser_exe = find_browser_exe()
        if not browser_exe:
            return {"ok": False, "message": "未找到 Microsoft Edge 或 Chrome 浏览器，无法进行 1080p 渲染"}

        ffmpeg_exe = find_ffmpeg_exe(self.base_dir)

        with self._lock:
            if self._state.get("status") in ("running", "muxing"):
                return {"ok": False, "message": "当前已有渲染任务正在进行中"}
            job_id = secrets.token_hex(6)
            self._active_job_id = job_id
            self._uploaded_blob = None
            self._cancel_event.clear()
            self._upload_event.clear()
            self._state = {
                "status": "running",
                "job_id": job_id,
                "percent": 1,
                "label": "正在启动多路并发 1080p 离屏渲染引擎…",
                "fps": fps_val,
                "width": WIDTH,
                "height": HEIGHT,
                "rendered_frames": 0,
                "total_frames": 0,
                "elapsed_sec": 0.0,
                "result": None,
                "error": "",
                "exports_dir": str(self.exports_dir),
                "encoder_engine": "便携版 FFmpeg (多核并发 · libx264)" if ffmpeg_exe else "浏览器内置 H.264 编码器",
            }

        t = threading.Thread(
            target=self._run_job,
            args=(job_id, browser_exe, ffmpeg_exe, slide_ids, fps_val, hold_sec, bg_mode, include_opening_stinger),
            daemon=True,
        )
        t.start()
        return {"ok": True, "job_id": job_id}

    def _update(self, **kwargs: Any) -> None:
        with self._lock:
            self._state.update(kwargs)

    def _run_job(
        self,
        job_id: str,
        browser_exe: str,
        ffmpeg_exe: Optional[str],
        slide_ids: List[str],
        fps: int,
        hold_sec: float,
        bg_mode: str,
        include_opening_stinger: bool,
    ) -> None:
        t_start = time.perf_counter()
        workers: List[_HeadlessWorker] = []
        ff_proc: Optional[subprocess.Popen] = None
        out_path: Optional[Path] = None

        try:
            server_base = self._server_url_fn().rstrip("/")
            target_url = f"{server_base}/?stage=1&export=1&bg={bg_mode}"
            creationflags = getattr(subprocess, "CREATE_NO_WINDOW", 0)
            use_ffmpeg = bool(ffmpeg_exe)

            # Start primary worker (disable_gpu=True gives 18x faster screenshot readback in headless Edge!)
            primary = _HeadlessWorker(browser_exe, target_url, disable_gpu=use_ffmpeg)
            workers.append(primary)
            primary.start(self._cancel_event)
            assert primary.cdp is not None

            plan_dict = {
                "slideIds": slide_ids,
                "fps": fps,
                "holdSec": hold_sec,
                "includeOpeningStinger": include_opening_stinger,
                "useBrowserEncoder": not use_ffmpeg,
            }
            plan_json = json.dumps(plan_dict)
            plan = primary.cdp.eval_js(f"window.__exportApi.prepare({plan_json})")
            segments: List[Dict[str, Any]] = plan.get("segments") or []
            total_frames = int(plan.get("totalFrames") or 0)
            if not segments or total_frames <= 0:
                raise RuntimeError("没有可渲染的模板画面，请至少勾选 1 个有数据的模板")

            self.exports_dir.mkdir(parents=True, exist_ok=True)
            ts_str = datetime.now().strftime("%Y%m%d_%H%M%S")
            out_name = f"sports_broadcast_{ts_str}_1080p_{fps}fps.mp4"
            out_path = self.exports_dir / out_name

            frame_ms = 1000.0 / float(fps)

            if use_ffmpeg and ffmpeg_exe:
                # =====================================================================
                # HYBRID ORIGINAL-3D + ZERO-SCREENSHOT FFMPEG CASCADE ENGINE
                # - Cross-sport 3D stingers: captured in parallel (6 workers) directly
                #   from the real 3D CSS monolith stinger (100% original luxury look!)
                # - Same-sport / same-slide: zero screenshots! FFmpeg native 10-row
                #   staggered wave cascade (header locked on same-slide)
                # - Outro fade-to-black: zero screenshots! FFmpeg native fade=t=out
                # - Static holds (85%+ of video): 1 keyframe -> 1s GOP lossless -c copy!
                # =====================================================================
                # Capture tasks: (tid, kind, cache_key_or_seg_idx, seek_ms, label)
                key_tasks: List[Tuple[str, int, float, str]] = []
                planned_keys: set[str] = set()
                stinger_tasks: List[Tuple[int, int, float, str]] = []  # (tid, seg_idx, t_ms, label)

                for seg_idx, seg in enumerate(segments):
                    seg_type = seg["type"]
                    lbl = seg.get("label") or f"画板 {seg_idx + 1}"
                    if seg_type == "intro_hold":
                        if "intro" not in planned_keys:
                            planned_keys.add("intro")
                            key_tasks.append(("intro", seg_idx, float(seg["durationMs"]), "片头画板"))
                    elif seg_type == "hold":
                        k = f"slide_{seg['toSlide']}_{seg['toPage']}"
                        if k not in planned_keys:
                            planned_keys.add(k)
                            key_tasks.append((k, seg_idx, float(seg["durationMs"]), lbl))
                    elif seg_type == "stinger":
                        # Capture active 3D stinger motion at up to 30Hz (2x fewer Edge captures at 60fps,
                        # smooth 60fps output via FFmpeg) while all static holds remain native 1920x1080!
                        st_fps = min(fps, 30)
                        st_step_ms = 1000.0 / float(st_fps)
                        st_count = max(1, int(round(float(seg["durationMs"]) / st_step_ms)))
                        for fi in range(st_count):
                            stinger_tasks.append((len(stinger_tasks), seg_idx, round(fi * st_step_ms, 3), lbl))

                codec_name, codec_args, codec_label = probe_best_h264_encoder(ffmpeg_exe)

                cpu_cnt = os.cpu_count() or 4
                total_cap_work = len(key_tasks) + len(stinger_tasks)
                if total_cap_work >= 120:
                    desired_workers = min(6, max(2, (cpu_cnt + 2) // 3))
                elif total_cap_work >= 20:
                    desired_workers = min(4, max(2, cpu_cnt // 4))
                else:
                    desired_workers = 1

                if desired_workers > 1:
                    self._update(
                        total_frames=total_frames,
                        percent=3,
                        label=f"正在启动 {desired_workers} 路并发采集原版 3D 金属转场与关键画板…",
                        elapsed_sec=round(time.perf_counter() - t_start, 1),
                    )
                    extra_workers = [_HeadlessWorker(browser_exe, target_url, disable_gpu=True) for _ in range(desired_workers - 1)]
                    workers.extend(extra_workers)

                    def _init_extra(w: _HeadlessWorker) -> None:
                        w.start(self._cancel_event)
                        assert w.cdp is not None
                        w.cdp.eval_js(f"window.__exportApi.prepare({plan_json})")

                    with concurrent.futures.ThreadPoolExecutor(max_workers=len(extra_workers)) as init_pool:
                        for f in [init_pool.submit(_init_extra, w) for w in extra_workers]:
                            f.result()
                else:
                    self._update(
                        total_frames=total_frames,
                        percent=3,
                        label=f"正在采集原版 3D 转场与关键画板…",
                        elapsed_sec=round(time.perf_counter() - t_start, 1),
                    )

                frames_dir = Path(tempfile.mkdtemp(prefix="sports_frames_"))
                try:
                    n_w = len(workers)
                    key_files: Dict[str, Path] = {}
                    stinger_captured: List[Optional[Tuple[bytes, str, int]]] = [None] * len(stinger_tasks)
                    worker_error: List[BaseException] = []

                    # Combined work-stealing queue: keyframes (PNG) + stinger chunks (JPEG q=90)
                    work_items: List[Tuple[str, Any]] = [("key", kt) for kt in key_tasks]
                    chunk_sz = 6
                    for i in range(0, len(stinger_tasks), chunk_sz):
                        work_items.append(("stinger_batch", stinger_tasks[i : i + chunk_sz]))

                    w_idx = 0
                    done_caps = 0
                    w_lock = threading.Lock()
                    shot_png = {"format": "png"}
                    shot_jpg = {"format": "jpeg", "quality": 90, "optimizeForSpeed": True}

                    # Switch workers to 1280x720 (2.25x faster readback!) for fast-moving 3D stinger batches,
                    # and 1920x1080 native (scale 1.5) for crisp static PNG keyframes!
                    def _set_dpr(w: _HeadlessWorker, dpr: float) -> None:
                        assert w.cdp is not None
                        w.cdp.call(
                            "Emulation.setDeviceMetricsOverride",
                            {"width": 1280, "height": 720, "deviceScaleFactor": dpr, "mobile": False},
                        )

                    def _cap_worker(w: _HeadlessWorker) -> None:
                        nonlocal w_idx, done_caps
                        assert w.cdp is not None
                        cur_dpr = 1.5
                        while not self._cancel_event.is_set() and not worker_error:
                            with w_lock:
                                if w_idx >= len(work_items):
                                    return
                                kind, payload = work_items[w_idx]
                                w_idx += 1
                            if kind == "key":
                                if cur_dpr != 1.5:
                                    _set_dpr(w, 1.5)
                                    cur_dpr = 1.5
                                ckey, sidx, seek_ms, lbl = payload
                                w.cdp.eval_js(f"window.__exportApi.seekSegment({sidx}, {seek_ms})")
                                shot = w.cdp.call("Page.captureScreenshot", shot_png)
                                img_path = frames_dir / f"key_{ckey}.png"
                                img_path.write_bytes(base64.b64decode(shot["data"]))
                                with w_lock:
                                    key_files[ckey] = img_path
                                    done_caps += 1
                                    cur = done_caps
                                pct = 3 + int(cur * 52 / max(1, total_cap_work))
                                self._update(
                                    percent=min(55, pct),
                                    label=f"正在 {n_w} 路并发采集关键画板：{lbl}",
                                    elapsed_sec=round(time.perf_counter() - t_start, 1),
                                )
                            else:
                                if cur_dpr != 1.0:
                                    _set_dpr(w, 1.0)
                                    cur_dpr = 1.0
                                for tid, sidx, t_ms, lbl in payload:
                                    if self._cancel_event.is_set() or worker_error:
                                        return
                                    w.cdp.eval_js(f"window.__exportApi.seekSegment({sidx}, {t_ms})")
                                    shot = w.cdp.call("Page.captureScreenshot", shot_jpg)
                                    img_bytes = base64.b64decode(shot["data"])
                                    digest = hashlib.sha1(img_bytes).digest()
                                    fname = f"st_{tid:06d}.jpg"
                                    (frames_dir / fname).write_bytes(img_bytes)
                                    stinger_captured[tid] = (digest, fname, sidx)
                                    with w_lock:
                                        done_caps += 1
                                        cur = done_caps
                                    if tid % 4 == 0 or cur >= total_cap_work:
                                        pct = 3 + int(cur * 52 / max(1, total_cap_work))
                                        self._update(
                                            rendered_frames=int(total_frames * cur / max(1, total_cap_work) * 0.5),
                                            percent=min(55, pct),
                                            label=f"正在 {n_w} 路并发渲染原版 3D 转场：{lbl}",
                                            elapsed_sec=round(time.perf_counter() - t_start, 1),
                                        )

                    with concurrent.futures.ThreadPoolExecutor(max_workers=n_w) as cap_pool:
                        for f in [cap_pool.submit(_cap_worker, w) for w in workers]:
                            try:
                                f.result()
                            except BaseException as exc:
                                worker_error.append(exc)

                    if self._cancel_event.is_set():
                        raise InterruptedError("已取消渲染")
                    if worker_error:
                        raise worker_error[0]

                    # Close headless Edge workers immediately to give 100% CPU/GPU to parallel FFmpeg!
                    for w in workers:
                        w.close()
                    workers.clear()

                    # Group deduplicated stinger frames per segment
                    stinger_per_seg: Dict[int, List[List[Any]]] = {}
                    unique_stinger_frames = 0
                    for item in stinger_captured:
                        if item is None:
                            continue
                        digest, fname, sidx = item
                        bucket = stinger_per_seg.setdefault(sidx, [])
                        if bucket and bucket[-1][2] == digest:
                            bucket[-1][1] += 1
                        else:
                            bucket.append([fname, 1, digest])
                            unique_stinger_frames += 1

                    unique_captured = len(key_tasks) + unique_stinger_frames
                    skipped_frames = max(0, total_frames - unique_captured)
                    self._update(
                        status="muxing",
                        percent=58,
                        label=f"已跳过 {skipped_frames} 重复帧，正在多核并行合成逐行入场与 3D 转场…",
                        elapsed_sec=round(time.perf_counter() - t_start, 1),
                    )

                    timescale = fps * 1000
                    x264_fallback = [
                        "-c:v", "libx264", "-preset", "ultrafast", "-crf", "15", "-x264-params", "qpmin=10:ipratio=1.05",
                        "-profile:v", "high", "-level", "4.2", "-bf", "0", "-pix_fmt", "yuv420p",
                    ]
                    active_enc_args = list(codec_args)
                    used_label = codec_label
                    common_out_args = [
                        "-g", str(fps), "-keyint_min", str(fps), "-sc_threshold", "0",
                        "-colorspace", "bt709", "-color_primaries", "bt709", "-color_trc", "bt709",
                        "-video_track_timescale", str(timescale), "-r", str(fps),
                    ]
                    norm_vf = f"scale={WIDTH}:{HEIGHT}:in_range=full:out_range=tv:flags=fast_bilinear,format=yuv420p,fps={fps},settb=AVTB"

                    def _img_for_slide(slide_idx: int, page: int) -> Path:
                        if slide_idx == -2 and "intro" in key_files:
                            return key_files["intro"]
                        k = f"slide_{slide_idx}_{page}"
                        return key_files.get(k) or next(iter(key_files.values()))

                    def _run_ff(cmd: List[str]) -> None:
                        r = subprocess.run(cmd, stdout=subprocess.DEVNULL, stderr=subprocess.PIPE, creationflags=creationflags, timeout=120)
                        if r.returncode != 0:
                            raise RuntimeError(r.stderr.decode("utf-8", errors="replace").strip())

                    clip_specs: List[Tuple[str, Dict[str, Any], Path]] = []
                    seg_concat_refs: List[List[str]] = [[] for _ in range(len(segments))]

                    for sidx, seg in enumerate(segments):
                        stype = seg["type"]
                        seg_frames = int(seg["frames"])
                        dur_sec = seg_frames / float(fps)

                        if stype in ("intro_hold", "hold"):
                            src_img = key_files["intro"] if stype == "intro_hold" else _img_for_slide(seg["toSlide"], seg["toPage"])
                            full_secs, rem_frames = divmod(seg_frames, fps)
                            if full_secs > 0:
                                c1 = frames_dir / f"clip_s{sidx}_1s.mp4"
                                clip_specs.append(("static", {"img": src_img, "frames": fps, "dur": 1.0}, c1))
                                seg_concat_refs[sidx].extend([c1.name] * full_secs)
                            if rem_frames > 0:
                                cr = frames_dir / f"clip_s{sidx}_rem.mp4"
                                clip_specs.append(("static", {"img": src_img, "frames": rem_frames, "dur": rem_frames / float(fps)}, cr))
                                seg_concat_refs[sidx].append(cr.name)

                        elif stype == "outro_black":
                            full_secs, rem_frames = divmod(seg_frames, fps)
                            if full_secs > 0:
                                cb = frames_dir / f"clip_s{sidx}_blk1s.mp4"
                                clip_specs.append(("black", {"frames": fps, "dur": 1.0}, cb))
                                seg_concat_refs[sidx].extend([cb.name] * full_secs)
                            if rem_frames > 0:
                                cbr = frames_dir / f"clip_s{sidx}_blkrem.mp4"
                                clip_specs.append(("black", {"frames": rem_frames, "dur": rem_frames / float(fps)}, cbr))
                                seg_concat_refs[sidx].append(cbr.name)

                        elif stype == "outro_fade":
                            src_img = _img_for_slide(seg["fromSlide"], seg["fromPage"])
                            cf = frames_dir / f"clip_s{sidx}_fade.mp4"
                            clip_specs.append(("outro_fade", {"img": src_img, "frames": seg_frames, "dur": dur_sec}, cf))
                            seg_concat_refs[sidx].append(cf.name)

                        elif stype == "intro_exit":
                            f_img = key_files.get("intro") or _img_for_slide(seg["toSlide"], seg["toPage"])
                            t_img = _img_for_slide(seg["toSlide"], seg["toPage"])
                            ci = frames_dir / f"clip_s{sidx}_introexit.mp4"
                            clip_specs.append(("xfade", {"a": f_img, "b": t_img, "frames": seg_frames, "dur": dur_sec, "trans": "fade", "tdur": min(0.75, dur_sec * 0.6), "off": 0.12}, ci))
                            seg_concat_refs[sidx].append(ci.name)

                        elif stype in ("same_slide", "same_sport"):
                            f_img = _img_for_slide(seg["fromSlide"], seg["fromPage"])
                            t_img = _img_for_slide(seg["toSlide"], seg["toPage"])
                            cs = frames_dir / f"clip_s{sidx}_{stype}.mp4"
                            clip_specs.append(("row_cascade", {"a": f_img, "b": t_img, "frames": seg_frames, "dur": dur_sec, "lock_header": stype == "same_slide"}, cs))
                            seg_concat_refs[sidx].append(cs.name)

                        elif stype == "stinger":
                            entries = stinger_per_seg.get(sidx) or []
                            if entries:
                                st_fps = min(fps, 30)
                                pl_lines: List[str] = []
                                for fname, rep, _ in entries:
                                    pl_lines.append(f"file '{fname}'")
                                    pl_lines.append(f"duration {rep / float(st_fps):.9f}")
                                pl_lines.append(f"file '{entries[-1][0]}'")
                                pl_path = frames_dir / f"pl_st_{sidx}.txt"
                                pl_path.write_text("\n".join(pl_lines) + "\n", encoding="utf-8")
                                cst = frames_dir / f"clip_s{sidx}_stinger.mp4"
                                clip_specs.append(("playlist", {"pl": pl_path, "frames": seg_frames, "dur": dur_sec}, cst))
                                seg_concat_refs[sidx].append(cst.name)

                        else:
                            t_img = _img_for_slide(seg["toSlide"], seg["toPage"])
                            co = frames_dir / f"clip_s{sidx}_other.mp4"
                            clip_specs.append(("static", {"img": t_img, "frames": seg_frames, "dur": dur_sec}, co))
                            seg_concat_refs[sidx].append(co.name)

                    done_clips = 0
                    clip_lock = threading.Lock()

                    def _exec_clip_spec(kind: str, p: Dict[str, Any], out_clip: Path, enc_args: List[str]) -> None:
                        nonlocal done_clips
                        if self._cancel_event.is_set():
                            raise InterruptedError("已取消渲染")
                        fcnt = int(p["frames"])
                        dur = float(p["dur"])
                        pad_dur = dur + 0.15

                        if kind == "playlist":
                            cmd = [
                                ffmpeg_exe, "-y", "-hide_banner", "-loglevel", "error",
                                "-f", "concat", "-safe", "0", "-i", str(p["pl"]),
                                "-vf", f"scale={WIDTH}:{HEIGHT}:in_range=full:out_range=tv:flags=fast_bilinear,format=yuv420p,fps={fps}",
                                "-frames:v", str(fcnt), *enc_args, *common_out_args, str(out_clip),
                            ]
                        elif kind == "static":
                            cmd = [
                                ffmpeg_exe, "-y", "-hide_banner", "-loglevel", "error",
                                "-loop", "1", "-framerate", str(fps), "-t", f"{pad_dur:.4f}", "-i", str(p["img"]),
                                "-vf", f"scale={WIDTH}:{HEIGHT}:in_range=full:out_range=tv:flags=fast_bilinear,format=yuv420p,fps={fps}",
                                "-frames:v", str(fcnt), *enc_args, *common_out_args, str(out_clip),
                            ]
                        elif kind == "black":
                            cmd = [
                                ffmpeg_exe, "-y", "-hide_banner", "-loglevel", "error",
                                "-f", "lavfi", "-i", f"color=c=black:s={WIDTH}x{HEIGHT}:r={fps}:d={pad_dur:.4f}",
                                "-vf", "format=yuv420p",
                                "-frames:v", str(fcnt), *enc_args, *common_out_args, str(out_clip),
                            ]
                        elif kind == "outro_fade":
                            fade_d = max(0.2, dur - 0.08)
                            cmd = [
                                ffmpeg_exe, "-y", "-hide_banner", "-loglevel", "error",
                                "-loop", "1", "-framerate", str(fps), "-t", f"{pad_dur:.4f}", "-i", str(p["img"]),
                                "-vf", f"scale={WIDTH}:{HEIGHT}:in_range=full:out_range=tv:flags=fast_bilinear,fade=t=out:st=0:d={fade_d:.4f},format=yuv420p,fps={fps}",
                                "-frames:v", str(fcnt), *enc_args, *common_out_args, str(out_clip),
                            ]
                        elif kind == "xfade":
                            off = float(p["off"])
                            tdur = float(p["tdur"])
                            a_dur = off + tdur + 0.08
                            b_dur = max(0.3, dur - off + 0.25)
                            fc = (
                                f"[0:v]{norm_vf}[va];"
                                f"[1:v]{norm_vf}[vb];"
                                f"[va][vb]xfade=transition={p['trans']}:duration={tdur:.4f}:offset={off:.4f},format=yuv420p[vout]"
                            )
                            cmd = [
                                ffmpeg_exe, "-y", "-hide_banner", "-loglevel", "error",
                                "-loop", "1", "-framerate", str(fps), "-t", f"{a_dur:.4f}", "-i", str(p["a"]),
                                "-loop", "1", "-framerate", str(fps), "-t", f"{b_dur:.4f}", "-i", str(p["b"]),
                                "-filter_complex", fc, "-map", "[vout]",
                                "-frames:v", str(fcnt), *enc_args, *common_out_args, str(out_clip),
                            ]
                        else:  # row_cascade: staggered 10-band horizontal cascade + optional header lock!
                            lock_hdr = bool(p.get("lock_header", True))
                            n_rows = 10
                            hdr_h = 168
                            foot_h = 62
                            body_h = HEIGHT - hdr_h - foot_h  # 850px -> 10 rows of 85px
                            row_h = body_h // n_rows
                            # Build clean staggered xfade per horizontal band, then vstack!
                            split_a = "".join(f"[a{r}]" for r in range(n_rows))
                            split_b = "".join(f"[b{r}]" for r in range(n_rows))
                            parts: List[str] = []
                            if lock_hdr:
                                parts.append(f"[0:v]{norm_vf},split={n_rows}{split_a};")
                                parts.append(f"[1:v]{norm_vf},split={n_rows + 2}[bhdr][bfoot]{split_b};")
                                parts.append(f"[bhdr]crop={WIDTH}:{hdr_h}:0:0,trim=duration={pad_dur:.4f},setpts=PTS-STARTPTS[vhdr];")
                            else:
                                parts.append(f"[0:v]{norm_vf},split={n_rows + 1}[ahdr]{split_a};")
                                parts.append(f"[1:v]{norm_vf},split={n_rows + 2}[bhdr][bfoot]{split_b};")
                                parts.append(f"[ahdr]crop={WIDTH}:{hdr_h}:0:0[ah];[bhdr]crop={WIDTH}:{hdr_h}:0:0[bh];")
                                parts.append(f"[ah][bh]xfade=transition=fade:duration=0.35:offset=0.08[vhdr];")

                            row_outs: List[str] = ["[vhdr]"]
                            for r in range(n_rows):
                                y0 = hdr_h + r * row_h
                                off = 0.06 + r * 0.036
                                tdur = 0.42
                                parts.append(f"[a{r}]crop={WIDTH}:{row_h}:0:{y0}[ra{r}];")
                                parts.append(f"[b{r}]crop={WIDTH}:{row_h}:0:{y0}[rb{r}];")
                                parts.append(f"[ra{r}][rb{r}]xfade=transition=smoothleft:duration={tdur:.3f}:offset={off:.3f}[rv{r}];")
                                row_outs.append(f"[rv{r}]")

                            parts.append(f"[bfoot]crop={WIDTH}:{foot_h}:0:{HEIGHT - foot_h},trim=duration={pad_dur:.4f},setpts=PTS-STARTPTS[vfoot];")
                            row_outs.append("[vfoot]")
                            parts.append(f"{''.join(row_outs)}vstack=inputs={len(row_outs)},format=yuv420p[vout]")
                            fc = "".join(parts)

                            cmd = [
                                ffmpeg_exe, "-y", "-hide_banner", "-loglevel", "error",
                                "-loop", "1", "-framerate", str(fps), "-t", f"{pad_dur:.4f}", "-i", str(p["a"]),
                                "-loop", "1", "-framerate", str(fps), "-t", f"{pad_dur:.4f}", "-i", str(p["b"]),
                                "-filter_complex", fc, "-map", "[vout]",
                                "-frames:v", str(fcnt), *enc_args, *common_out_args, str(out_clip),
                            ]

                        _run_ff(cmd)
                        with clip_lock:
                            done_clips += 1
                            pct = 58 + int(done_clips * 36 / max(1, len(clip_specs)))
                        self._update(
                            rendered_frames=int(total_frames * (0.5 + 0.5 * done_clips / max(1, len(clip_specs)))),
                            percent=min(94, pct),
                            label=f"正在多核并行编码转场片段 {done_clips}/{len(clip_specs)}…",
                            elapsed_sec=round(time.perf_counter() - t_start, 1),
                        )

                    enc_workers = min(6, max(2, cpu_cnt // 2))
                    try:
                        with concurrent.futures.ThreadPoolExecutor(max_workers=enc_workers) as enc_pool:
                            futs = [
                                enc_pool.submit(_exec_clip_spec, kind, spec, clp, active_enc_args)
                                for kind, spec, clp in clip_specs
                            ]
                            for f in futs:
                                f.result()
                    except Exception:
                        if codec_name != "libx264":
                            done_clips = 0
                            used_label = "FFmpeg 原版3D转场 + 逐行级联引擎 (x264 极速并发)"
                            with concurrent.futures.ThreadPoolExecutor(max_workers=enc_workers) as enc_pool:
                                futs = [
                                    enc_pool.submit(_exec_clip_spec, kind, spec, clp, x264_fallback)
                                    for kind, spec, clp in clip_specs
                                ]
                                for f in futs:
                                    f.result()
                        else:
                            raise

                    # Lossless `-c copy` stitch (~0.08 seconds!)
                    final_clips: List[str] = []
                    for refs in seg_concat_refs:
                        final_clips.extend(refs)
                    master_list = frames_dir / "master_clips.txt"
                    master_list.write_text("\n".join(f"file '{c}'" for c in final_clips) + "\n", encoding="utf-8")

                    stitch_cmd = [
                        ffmpeg_exe,
                        "-y",
                        "-hide_banner",
                        "-loglevel",
                        "error",
                        "-f",
                        "concat",
                        "-safe",
                        "0",
                        "-i",
                        str(master_list),
                        "-c",
                        "copy",
                        "-movflags",
                        "+faststart",
                        str(out_path),
                    ]
                    ff_proc = subprocess.Popen(
                        stitch_cmd,
                        stdout=subprocess.DEVNULL,
                        stderr=subprocess.PIPE,
                        creationflags=creationflags,
                    )
                    ff_stderr = ff_proc.stderr.read().decode("utf-8", errors="replace") if ff_proc.stderr else ""
                    rc = ff_proc.wait(timeout=60)
                    if rc != 0 or not out_path.is_file():
                        raise RuntimeError(f"FFmpeg 封装拼接失败 (code {rc}): {ff_stderr.strip()}")
                finally:
                    shutil.rmtree(frames_dir, ignore_errors=True)

                fsize = out_path.stat().st_size
                mux_info = {
                    "path": str(out_path),
                    "filename": out_path.name,
                    "width": WIDTH,
                    "height": HEIGHT,
                    "fps": fps,
                    "frame_count": total_frames,
                    "unique_frames": unique_captured,
                    "skipped_frames": skipped_frames,
                    "duration_sec": round(total_frames / float(fps), 2),
                    "file_size": fsize,
                    "size_mb": round(fsize / (1024 * 1024), 2),
                    "render_sec": round(time.perf_counter() - t_start, 1),
                    "encoder": f"{used_label} ({n_w}路并发 · 跳过{skipped_frames}帧)",
                }
            else:
                # Fallback: Single-worker Browser WebCodecs H.264 + Pure-Python MP4 Muxer
                rendered_frames = 0
                for seg_idx, seg in enumerate(segments):
                    if self._cancel_event.is_set():
                        raise InterruptedError("已取消渲染")
                    seg_type = seg["type"]
                    seg_frames = int(seg["frames"])
                    seg_label = seg.get("label") or f"片段 {seg_idx + 1}/{len(segments)}"
                    if bool(seg.get("static")) or seg_type in ("hold", "intro_hold", "outro_black"):
                        primary.cdp.eval_js(f"window.__exportApi.seekSegment({seg_idx}, {seg['durationMs']})")
                        shot = primary.cdp.call("Page.captureScreenshot", {"format": "jpeg", "quality": 95})
                        primary.cdp.eval_js(f"window.__exportApi.encodeFrame({json.dumps(shot['data'])}, {seg_frames})")
                        rendered_frames += seg_frames
                        pct = min(94, int(rendered_frames * 94 / max(1, total_frames)))
                        self._update(
                            rendered_frames=rendered_frames,
                            percent=pct,
                            label=f"正在渲染：{seg_label}",
                            elapsed_sec=round(time.perf_counter() - t_start, 1),
                        )
                    else:
                        for fi in range(seg_frames):
                            if self._cancel_event.is_set():
                                raise InterruptedError("已取消渲染")
                            t_ms = round(fi * frame_ms, 3)
                            primary.cdp.eval_js(f"window.__exportApi.seekSegment({seg_idx}, {t_ms})")
                            shot = primary.cdp.call("Page.captureScreenshot", {"format": "jpeg", "quality": 95})
                            primary.cdp.eval_js(f"window.__exportApi.encodeFrame({json.dumps(shot['data'])}, 1)")
                            rendered_frames += 1
                            if fi % 4 == 0 or fi == seg_frames - 1:
                                pct = min(94, int(rendered_frames * 94 / max(1, total_frames)))
                                self._update(
                                    rendered_frames=rendered_frames,
                                    percent=pct,
                                    label=f"正在渲染：{seg_label}",
                                    elapsed_sec=round(time.perf_counter() - t_start, 1),
                                )

                self._update(
                    status="muxing",
                    percent=96,
                    label="正在封装标准 1080p H.264 MP4 视频文件…",
                    elapsed_sec=round(time.perf_counter() - t_start, 1),
                )
                upload_url = f"{server_base}/api/render/upload/{job_id}"
                primary.cdp.eval_js(f"window.__exportApi.finishAndUpload({json.dumps(upload_url)})")
                if not self._upload_event.wait(timeout=30.0):
                    raise RuntimeError("编码数据回传超时")
                with self._lock:
                    blob = self._uploaded_blob
                if not blob:
                    raise RuntimeError("编码器未返回有效视频流")

                avcc_config, samples = parse_h264_upload_blob(blob)
                mux_info = mux_h264_mp4(
                    output_path=out_path,
                    width=WIDTH,
                    height=HEIGHT,
                    fps=fps,
                    avcc_config=avcc_config,
                    samples=samples,
                )
                mux_info["size_mb"] = round(mux_info["file_size"] / (1024 * 1024), 2)
                mux_info["render_sec"] = round(time.perf_counter() - t_start, 1)
                mux_info["encoder"] = "内置 H.264"

            self._update(
                status="done",
                percent=100,
                rendered_frames=mux_info["frame_count"],
                label=f"导出成功：{out_name}（{mux_info['size_mb']} MB）",
                elapsed_sec=mux_info["render_sec"],
                result=mux_info,
            )
        except InterruptedError as exc:
            if ff_proc is not None:
                try:
                    ff_proc.kill()
                except Exception:
                    pass
            if out_path and out_path.exists():
                try:
                    out_path.unlink()
                except Exception:
                    pass
            self._update(
                status="cancelled",
                label=str(exc),
                elapsed_sec=round(time.perf_counter() - t_start, 1),
            )
        except Exception as exc:
            if ff_proc is not None:
                try:
                    ff_proc.kill()
                except Exception:
                    pass
            self._update(
                status="error",
                label=f"导出失败：{exc}",
                error=str(exc),
                elapsed_sec=round(time.perf_counter() - t_start, 1),
            )
        finally:
            for w in workers:
                w.close()
