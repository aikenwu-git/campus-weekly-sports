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
    """Locate Microsoft Edge or Google Chrome on Windows."""
    candidates = [
        r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe",
        r"C:\Program Files\Microsoft\Edge\Application\msedge.exe",
        r"C:\Program Files\Google\Chrome\Application\chrome.exe",
        r"C:\Program Files (x86)\Google\Chrome\Application\chrome.exe",
        shutil.which("msedge") or "",
        shutil.which("chrome") or "",
    ]
    for path in candidates:
        if path and os.path.isfile(path):
            return path
    return None


def find_ffmpeg_exe(base_dir: Path) -> Optional[str]:
    """Locate portable FFmpeg inside project tools/ or system PATH."""
    candidates = [
        str(base_dir / "tools" / "ffmpeg.exe"),
        str(base_dir / "ffmpeg.exe"),
        shutil.which("ffmpeg") or "",
    ]
    for path in candidates:
        if path and os.path.isfile(path):
            return path
    return None


def resolve_default_exports_dir(base_dir: Path) -> Path:
    """Use Windows Downloads folder by default; fall back to project exports/."""
    downloads = Path.home() / "Downloads"
    if downloads.exists() and downloads.is_dir():
        return downloads
    fallback = base_dir / "exports"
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
        for _ in range(100):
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
        with self._lock:
            snap = dict(self._state)
            snap["exports_dir"] = str(self.exports_dir)
            snap["default_exports_dir"] = str(self.default_exports_dir)
            snap["has_ffmpeg"] = bool(ffmpeg_exe)
            snap["encoder_engine"] = "便携版 FFmpeg (多核并发 · libx264)" if ffmpeg_exe else "浏览器内置 H.264 编码器"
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
                # Flatten timeline into exact ordered Capture Tasks: (task_id, seg_idx, t_ms, repeat, label)
                tasks: List[Tuple[int, int, float, int, str]] = []
                for seg_idx, seg in enumerate(segments):
                    seg_type = seg["type"]
                    seg_frames = int(seg["frames"])
                    seg_label = seg.get("label") or f"片段 {seg_idx + 1}/{len(segments)}"
                    if seg_type == "hold":
                        tasks.append((len(tasks), seg_idx, float(seg["durationMs"]), seg_frames, seg_label))
                    else:
                        for fi in range(seg_frames):
                            tasks.append((len(tasks), seg_idx, round(fi * frame_ms, 3), 1, seg_label))

                # Launch up to 4 parallel workers when enough capture tasks exist
                cpu_cnt = os.cpu_count() or 4
                desired_workers = min(4, max(1, cpu_cnt // 3)) if len(tasks) >= 20 else 1

                if desired_workers > 1:
                    self._update(
                        total_frames=total_frames,
                        label=f"正在启动 {desired_workers} 路并发渲染通道（{fps}fps · 共 {total_frames} 帧）…",
                        elapsed_sec=round(time.perf_counter() - t_start, 1),
                    )
                    extra_workers = [_HeadlessWorker(browser_exe, target_url, disable_gpu=True) for _ in range(desired_workers - 1)]
                    workers.extend(extra_workers)

                    def _init_extra(w: _HeadlessWorker) -> None:
                        w.start(self._cancel_event)
                        assert w.cdp is not None
                        w.cdp.eval_js(f"window.__exportApi.prepare({plan_json})")

                    with concurrent.futures.ThreadPoolExecutor(max_workers=len(extra_workers)) as init_pool:
                        futs = [init_pool.submit(_init_extra, w) for w in extra_workers]
                        for f in futs:
                            f.result()
                else:
                    self._update(
                        total_frames=total_frames,
                        label=f"正在渲染 1920×1080 · {fps}fps（共 {total_frames} 帧）…",
                        elapsed_sec=round(time.perf_counter() - t_start, 1),
                    )

                # Spawn FFmpeg libx264 broadcast mastering encoder
                ff_cmd = [
                    ffmpeg_exe,
                    "-y",
                    "-hide_banner",
                    "-loglevel",
                    "error",
                    "-f",
                    "image2pipe",
                    "-vcodec",
                    "mjpeg",
                    "-framerate",
                    str(fps),
                    "-i",
                    "-",
                    "-vf",
                    f"scale={WIDTH}:{HEIGHT}:in_range=full:out_range=tv:flags=lanczos,format=yuv420p",
                    "-c:v",
                    "libx264",
                    "-preset",
                    "veryfast",
                    "-crf",
                    "16",
                    "-pix_fmt",
                    "yuv420p",
                    "-colorspace",
                    "bt709",
                    "-color_primaries",
                    "bt709",
                    "-color_trc",
                    "bt709",
                    "-g",
                    str(fps * 2),
                    "-movflags",
                    "+faststart",
                    "-r",
                    str(fps),
                    str(out_path),
                ]
                ff_proc = subprocess.Popen(
                    ff_cmd,
                    stdin=subprocess.PIPE,
                    stdout=subprocess.DEVNULL,
                    stderr=subprocess.PIPE,
                    creationflags=creationflags,
                )
                assert ff_proc.stdin is not None

                # Ordered concurrent streaming buffer: workers fill slots, feeder streams in exact order to FFmpeg!
                ready_cond = threading.Condition()
                ready_slots: Dict[int, Tuple[bytes, int, str]] = {}
                progress_frames = 0
                worker_error: List[BaseException] = []
                total_tasks = len(tasks)

                def _feeder() -> None:
                    nonlocal progress_frames
                    next_tid = 0
                    try:
                        while next_tid < total_tasks:
                            with ready_cond:
                                while next_tid not in ready_slots and not self._cancel_event.is_set() and not worker_error:
                                    ready_cond.wait(timeout=0.1)
                                if self._cancel_event.is_set() or worker_error:
                                    return
                                img_bytes, repeat_cnt, lbl = ready_slots.pop(next_tid)
                            for _ in range(repeat_cnt):
                                if self._cancel_event.is_set():
                                    return
                                ff_proc.stdin.write(img_bytes)
                            next_tid += 1
                    except BaseException as exc:
                        with ready_cond:
                            worker_error.append(exc)
                            ready_cond.notify_all()

                feeder_thread = threading.Thread(target=_feeder, daemon=True)
                feeder_thread.start()

                # Contiguous task slicing preserves DOM/animation locality per worker!
                n_w = len(workers)
                slices: List[List[Tuple[int, int, float, int, str]]] = []
                base_sz, rem = divmod(total_tasks, n_w)
                cursor = 0
                for wi in range(n_w):
                    sz = base_sz + (1 if wi < rem else 0)
                    slices.append(tasks[cursor : cursor + sz])
                    cursor += sz

                prog_lock = threading.Lock()
                shot_params = {"format": "jpeg", "quality": 95, "optimizeForSpeed": True}

                def _run_slice(w: _HeadlessWorker, task_slice: List[Tuple[int, int, float, int, str]]) -> None:
                    nonlocal progress_frames
                    assert w.cdp is not None
                    for tid, seg_idx, t_ms, repeat_cnt, lbl in task_slice:
                        if self._cancel_event.is_set() or worker_error:
                            return
                        w.cdp.eval_js(f"window.__exportApi.seekSegment({seg_idx}, {t_ms})")
                        shot = w.cdp.call("Page.captureScreenshot", shot_params)
                        img_bytes = base64.b64decode(shot["data"])
                        with ready_cond:
                            ready_slots[tid] = (img_bytes, repeat_cnt, lbl)
                            ready_cond.notify_all()
                        with prog_lock:
                            progress_frames += repeat_cnt
                            done_f = progress_frames
                        if tid % 3 == 0 or repeat_cnt > 1 or done_f >= total_frames:
                            pct = min(94, int(done_f * 94 / max(1, total_frames)))
                            self._update(
                                rendered_frames=done_f,
                                percent=pct,
                                label=f"正在并发渲染（{n_w}路）：{lbl}",
                                elapsed_sec=round(time.perf_counter() - t_start, 1),
                            )

                with concurrent.futures.ThreadPoolExecutor(max_workers=n_w) as render_pool:
                    futs = [render_pool.submit(_run_slice, workers[i], slices[i]) for i in range(n_w) if slices[i]]
                    for f in futs:
                        try:
                            f.result()
                        except BaseException as exc:
                            with ready_cond:
                                worker_error.append(exc)
                                ready_cond.notify_all()

                with ready_cond:
                    ready_cond.notify_all()
                feeder_thread.join(timeout=30)

                if self._cancel_event.is_set():
                    raise InterruptedError("已取消渲染")
                if worker_error:
                    raise worker_error[0]

                self._update(
                    status="muxing",
                    percent=96,
                    label="正在通过 FFmpeg 封装广播级 1080p H.264 MP4…",
                    elapsed_sec=round(time.perf_counter() - t_start, 1),
                )
                ff_proc.stdin.close()
                ff_stderr = ff_proc.stderr.read().decode("utf-8", errors="replace") if ff_proc.stderr else ""
                rc = ff_proc.wait(timeout=60)
                if rc != 0 or not out_path.is_file():
                    raise RuntimeError(f"FFmpeg 编码失败 (code {rc}): {ff_stderr.strip()}")

                fsize = out_path.stat().st_size
                mux_info = {
                    "path": str(out_path),
                    "filename": out_path.name,
                    "width": WIDTH,
                    "height": HEIGHT,
                    "fps": fps,
                    "frame_count": total_frames,
                    "duration_sec": round(total_frames / float(fps), 2),
                    "file_size": fsize,
                    "size_mb": round(fsize / (1024 * 1024), 2),
                    "render_sec": round(time.perf_counter() - t_start, 1),
                    "encoder": f"FFmpeg libx264 ({n_w}路并发)",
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
                    if seg_type == "hold":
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
