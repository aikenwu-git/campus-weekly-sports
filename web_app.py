"""Zero-dependency local web server for the Sports Broadcast Template Workbench."""

from __future__ import annotations

import argparse
import json
import os
import subprocess
import sys
import threading
import time
import urllib.parse
import webbrowser
from http import HTTPStatus
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from typing import Any, Dict, Optional

from fetchers import fetch_all_sports
from renderer import RenderManager
from storage import load_settings, load_sports_data, save_settings, save_sports_data

def _resolve_data_dir(app_dir: Path) -> Path:
    """Store runtime cache and settings cleanly inside Documents/CampusWeeklySports (never next to EXE)."""
    docs = Path.home() / "Documents"
    root = (docs / "CampusWeeklySports") if docs.exists() else (Path.home() / ".CampusWeeklySports")
    root.mkdir(parents=True, exist_ok=True)
    # One-time seamless migration if legacy local cache exists next to source/EXE
    legacy_data = app_dir / "output" / "sports_data.json"
    new_data = root / "output" / "sports_data.json"
    if not new_data.exists() and legacy_data.is_file():
        try:
            new_data.parent.mkdir(parents=True, exist_ok=True)
            new_data.write_bytes(legacy_data.read_bytes())
        except Exception:
            pass
    legacy_cfg = app_dir / "settings.json"
    new_cfg = root / "settings.json"
    if not new_cfg.exists() and legacy_cfg.is_file():
        try:
            new_cfg.write_bytes(legacy_cfg.read_bytes())
        except Exception:
            pass
    return root


IS_FROZEN = bool(getattr(sys, "frozen", False))
APP_DIR = Path(sys.executable).resolve().parent if IS_FROZEN else Path(__file__).resolve().parent
RESOURCE_DIR = Path(getattr(sys, "_MEIPASS", Path(__file__).resolve().parent))
WEB_DIR = RESOURCE_DIR / "web"
BASE_DIR = _resolve_data_dir(APP_DIR)

_SERVER_VERSION = "2.0.0-py"
_SERVER_URL = "http://127.0.0.1:8766"
_INIT_SETTINGS = load_settings(BASE_DIR)
_RENDER_MANAGER = RenderManager(
    APP_DIR,
    lambda: _SERVER_URL,
    initial_export_dir=str(_INIT_SETTINGS.get("export_dir") or ""),
)
_DIALOG_OPEN_COUNT = 0


def _pick_folder_dialog(initial_dir: str) -> str:
    """Open a native Windows folder selection dialog safe for both Python and PyInstaller EXE.

    Uses PowerShell + System.Windows.Forms.FolderBrowserDialog on Windows (works even
    inside a frozen --onefile EXE where sys.executable is not python.exe), falling back
    to tkinter on non-Windows platforms.
    """
    import tempfile

    fd, out_tmp = tempfile.mkstemp(prefix="sports_pick_dir_", suffix=".txt")
    os.close(fd)
    try:
        creationflags = getattr(subprocess, "CREATE_NO_WINDOW", 0)
        if os.name == "nt":
            ps_script = (
                "Add-Type -AssemblyName System.Windows.Forms; "
                "$f = New-Object System.Windows.Forms.Form; "
                "$f.TopMost = $true; $f.StartPosition = 'CenterScreen'; "
                "$d = New-Object System.Windows.Forms.FolderBrowserDialog; "
                "$d.Description = '选择 1080p 视频导出目录'; "
                "$d.UseDescriptionForTitle = $true; "
                "$d.ShowNewFolderButton = $true; "
                "if ($env:SPORTS_INIT_DIR -and (Test-Path $env:SPORTS_INIT_DIR)) { $d.SelectedPath = $env:SPORTS_INIT_DIR }; "
                "$res = $d.ShowDialog($f); "
                "$f.Dispose(); "
                "$p = if ($res -eq [System.Windows.Forms.DialogResult]::OK) { $d.SelectedPath } else { '' }; "
                "[System.IO.File]::WriteAllText($env:SPORTS_PICK_OUT, $p, [System.Text.Encoding]::UTF8)"
            )
            env = dict(os.environ)
            env["SPORTS_INIT_DIR"] = initial_dir or ""
            env["SPORTS_PICK_OUT"] = out_tmp
            subprocess.run(
                ["powershell", "-NoProfile", "-STA", "-Command", ps_script],
                env=env,
                stdout=subprocess.DEVNULL,
                stderr=subprocess.DEVNULL,
                timeout=180,
                creationflags=creationflags,
            )
        elif sys.platform == "darwin":
            script = 'POSIX path of (choose folder with prompt "选择 1080p 视频导出目录")'
            r = subprocess.run(
                ["osascript", "-e", script],
                capture_output=True,
                text=True,
                timeout=180,
            )
            chosen = r.stdout.strip() if r.returncode == 0 else ""
            Path(out_tmp).write_text(chosen, encoding="utf-8")
        else:
            import shutil as _shutil

            chosen = ""
            if _shutil.which("zenity"):
                r = subprocess.run(
                    ["zenity", "--file-selection", "--directory", "--title=选择 1080p 视频导出目录"],
                    capture_output=True,
                    text=True,
                    timeout=180,
                )
                chosen = r.stdout.strip() if r.returncode == 0 else ""
            elif _shutil.which("kdialog"):
                r = subprocess.run(
                    ["kdialog", "--getexistingdirectory", initial_dir or str(Path.home())],
                    capture_output=True,
                    text=True,
                    timeout=180,
                )
                chosen = r.stdout.strip() if r.returncode == 0 else ""
            else:
                import tkinter as tk
                from tkinter import filedialog

                root = tk.Tk()
                root.withdraw()
                chosen = filedialog.askdirectory(title="选择 1080p 视频导出目录", initialdir=initial_dir) or ""
                root.destroy()
            Path(out_tmp).write_text(chosen, encoding="utf-8")
        return Path(out_tmp).read_text(encoding="utf-8", errors="replace").strip()
    finally:
        try:
            os.remove(out_tmp)
        except Exception:
            pass

_STATE_LOCK = threading.Lock()
_FONT_CACHE: Dict[str, bytes] = {}
_FONT_CACHE_LOCK = threading.Lock()
_HAS_CLIENT = False
_LAST_HEARTBEAT = 0.0
_BYE_AT: Optional[float] = None


class BroadcastHTTPServer(ThreadingHTTPServer):
    """High-backlog multi-threaded HTTP server so 6 parallel render workers never drop font/logo requests."""
    allow_reuse_address = True
    request_queue_size = 128
    daemon_threads = True


def _prewarm_font_cache() -> None:
    fonts_dir = WEB_DIR / "fonts"
    if not fonts_dir.is_dir():
        return
    with _FONT_CACHE_LOCK:
        for fp in fonts_dir.iterdir():
            if fp.is_file() and fp.name not in _FONT_CACHE:
                try:
                    _FONT_CACHE[fp.name] = fp.read_bytes()
                except Exception:
                    pass


_prewarm_font_cache()


def _json_response(handler: BaseHTTPRequestHandler, data: Dict[str, Any], status: int = 200) -> None:
    body = json.dumps(data, ensure_ascii=False).encode("utf-8")
    handler.send_response(status)
    handler.send_header("Content-Type", "application/json; charset=utf-8")
    handler.send_header("Content-Length", str(len(body)))
    handler.send_header("Cache-Control", "no-store")
    handler.end_headers()
    handler.wfile.write(body)


def _read_json_body(handler: BaseHTTPRequestHandler) -> Dict[str, Any]:
    length = int(handler.headers.get("Content-Length", "0") or "0")
    if length <= 0:
        return {}
    return json.loads(handler.rfile.read(length).decode("utf-8", errors="replace"))


class SportsWorkbenchHandler(BaseHTTPRequestHandler):
    def log_message(self, format: str, *args: Any) -> None:  # noqa: A002
        pass

    def do_GET(self) -> None:  # noqa: N802
        parsed = urllib.parse.urlparse(self.path)
        path = parsed.path

        if path in ("/", "/index.html", "/stage"):
            index_file = WEB_DIR / "index.html"
            if not index_file.exists():
                self.send_error(HTTPStatus.NOT_FOUND, "web/index.html not found")
                return
            content = index_file.read_bytes()
            self.send_response(HTTPStatus.OK)
            self.send_header("Content-Type", "text/html; charset=utf-8")
            self.send_header("Content-Length", str(len(content)))
            self.send_header("Cache-Control", "no-store, no-cache, must-revalidate")
            self.end_headers()
            self.wfile.write(content)
            return

        if path in ("/favicon.png", "/favicon.ico"):
            icon_file = WEB_DIR / "favicon.png"
            if not icon_file.is_file():
                self.send_error(HTTPStatus.NOT_FOUND, "favicon not found")
                return
            content = icon_file.read_bytes()
            self.send_response(HTTPStatus.OK)
            self.send_header("Content-Type", "image/png")
            self.send_header("Content-Length", str(len(content)))
            self.send_header("Cache-Control", "public, max-age=86400")
            self.end_headers()
            self.wfile.write(content)
            return

        if path.startswith("/logos/"):
            fname = os.path.basename(path[len("/logos/"):])
            if not fname or ".." in fname or "/" in fname or "\\" in fname:
                self.send_error(HTTPStatus.BAD_REQUEST, "Invalid logo path")
                return
            logo_file = WEB_DIR / "logos" / fname
            if not logo_file.is_file():
                self.send_error(HTTPStatus.NOT_FOUND, "Logo not found")
                return
            ext = logo_file.suffix.lower()
            ctype = {
                ".png": "image/png",
                ".webp": "image/webp",
                ".svg": "image/svg+xml",
                ".jpg": "image/jpeg",
                ".jpeg": "image/jpeg",
            }.get(ext, "application/octet-stream")
            content = logo_file.read_bytes()
            self.send_response(HTTPStatus.OK)
            self.send_header("Content-Type", ctype)
            self.send_header("Content-Length", str(len(content)))
            self.send_header("Cache-Control", "public, max-age=3600")
            self.end_headers()
            self.wfile.write(content)
            return

        if path.startswith("/fonts/"):
            fname = os.path.basename(path[len("/fonts/"):])
            if not fname or ".." in fname or "/" in fname or "\\" in fname:
                self.send_error(HTTPStatus.BAD_REQUEST, "Invalid font path")
                return
            font_file = WEB_DIR / "fonts" / fname
            if not font_file.is_file():
                self.send_error(HTTPStatus.NOT_FOUND, "Font not found")
                return
            ctype = {
                ".woff2": "font/woff2",
                ".woff": "font/woff",
                ".otf": "font/otf",
                ".ttf": "font/ttf",
            }.get(font_file.suffix.lower(), "application/octet-stream")
            with _FONT_CACHE_LOCK:
                content = _FONT_CACHE.get(fname)
                if content is None:
                    content = font_file.read_bytes()
                    _FONT_CACHE[fname] = content
            self.send_response(HTTPStatus.OK)
            self.send_header("Content-Type", ctype)
            self.send_header("Content-Length", str(len(content)))
            self.send_header("Cache-Control", "public, max-age=86400")
            self.end_headers()
            self.wfile.write(content)
            return

        if path == "/api/data":
            cached = load_sports_data(BASE_DIR)
            settings = load_settings(BASE_DIR)
            _json_response(
                self,
                {
                    "ok": True,
                    "has_data": cached is not None,
                    "data": cached,
                    "settings": settings,
                },
            )
            return

        if path == "/api/health":
            _json_response(self, {"ok": True, "version": _SERVER_VERSION})
            return

        if path == "/api/render/status":
            _json_response(self, {"ok": True, **_RENDER_MANAGER.get_status()})
            return

        self.send_error(HTTPStatus.NOT_FOUND, "Not found")

    def do_POST(self) -> None:  # noqa: N802
        global _HAS_CLIENT, _LAST_HEARTBEAT, _BYE_AT
        parsed = urllib.parse.urlparse(self.path)
        path = parsed.path

        if path == "/api/heartbeat":
            with _STATE_LOCK:
                _HAS_CLIENT = True
                _LAST_HEARTBEAT = time.monotonic()
                _BYE_AT = None
            _json_response(self, {"ok": True})
            return

        if path == "/api/bye":
            with _STATE_LOCK:
                _BYE_AT = time.monotonic()
            _json_response(self, {"ok": True})
            return

        if path.startswith("/api/render/upload/"):
            job_id = path[len("/api/render/upload/"):].strip("/")
            length = int(self.headers.get("Content-Length", "0") or "0")
            if length <= 0:
                _json_response(self, {"ok": False, "message": "Empty upload"}, 400)
                return
            blob = self.rfile.read(length)
            accepted = _RENDER_MANAGER.receive_upload(job_id, blob)
            _json_response(self, {"ok": accepted}, 200 if accepted else 404)
            return

        if path == "/api/render/cancel":
            _RENDER_MANAGER.cancel()
            _json_response(self, {"ok": True})
            return

        try:
            body = _read_json_body(self)
        except Exception as exc:
            _json_response(self, {"ok": False, "message": f"请求格式错误: {exc}"}, 400)
            return

        if path == "/api/render/start":
            if "export_dir" in body:
                try:
                    raw_dir = str(body.get("export_dir") or "").strip()
                    new_dir = _RENDER_MANAGER.set_exports_dir(raw_dir)
                    settings = load_settings(BASE_DIR)
                    settings["export_dir"] = str(new_dir) if raw_dir else ""
                    save_settings(BASE_DIR, settings)
                except Exception as exc:
                    _json_response(self, {"ok": False, "message": f"导出目录无效或无写入权限：{exc}"}, 400)
                    return
            slide_ids = body.get("slide_ids") or []
            fps = int(body.get("fps") or 50)
            hold_sec = float(body.get("hold_sec") or 8.0)
            bg_mode = str(body.get("bg_mode") or "broadcast")
            include_opening = bool(body.get("include_opening_stinger", True))
            res = _RENDER_MANAGER.start_export(
                slide_ids=slide_ids,
                fps=fps,
                hold_sec=hold_sec,
                bg_mode=bg_mode,
                include_opening_stinger=include_opening,
            )
            _json_response(self, res, 200 if res.get("ok") else 400)
            return

        if path == "/api/render/pick_folder":
            global _DIALOG_OPEN_COUNT
            with _STATE_LOCK:
                _DIALOG_OPEN_COUNT += 1
            try:
                chosen = _pick_folder_dialog(str(_RENDER_MANAGER.exports_dir))
                if not chosen:
                    _json_response(self, {"ok": True, "cancelled": True, **_RENDER_MANAGER.get_status()})
                    return
                new_dir = _RENDER_MANAGER.set_exports_dir(chosen)
                settings = load_settings(BASE_DIR)
                settings["export_dir"] = str(new_dir)
                save_settings(BASE_DIR, settings)
                _json_response(self, {"ok": True, "cancelled": False, **_RENDER_MANAGER.get_status()})
            except Exception as exc:
                _json_response(self, {"ok": False, "message": f"无法打开目录选择框：{exc}"}, 500)
            finally:
                with _STATE_LOCK:
                    _DIALOG_OPEN_COUNT = max(0, _DIALOG_OPEN_COUNT - 1)
                    _LAST_HEARTBEAT = time.monotonic()
            return

        if path == "/api/render/set_dir":
            try:
                new_path = str(body.get("export_dir") or "").strip()
                new_dir = _RENDER_MANAGER.set_exports_dir(new_path)
                settings = load_settings(BASE_DIR)
                settings["export_dir"] = str(new_dir) if new_path else ""
                save_settings(BASE_DIR, settings)
                _json_response(self, {"ok": True, **_RENDER_MANAGER.get_status()})
            except Exception as exc:
                _json_response(self, {"ok": False, "message": f"目录无效或无写入权限：{exc}"}, 400)
            return

        if path == "/api/render/open_folder":
            target_file = str(body.get("filename") or "").strip()
            exports_dir = _RENDER_MANAGER.exports_dir
            exports_dir.mkdir(parents=True, exist_ok=True)
            try:
                safe_path = (exports_dir / os.path.basename(target_file)) if target_file else None
                if os.name == "nt":
                    if safe_path and safe_path.is_file():
                        subprocess.Popen(["explorer", f"/select,{safe_path}"])
                    else:
                        os.startfile(str(exports_dir))
                elif sys.platform == "darwin":
                    if safe_path and safe_path.is_file():
                        subprocess.Popen(["open", "-R", str(safe_path)])
                    else:
                        subprocess.Popen(["open", str(exports_dir)])
                else:
                    subprocess.Popen(["xdg-open", str(exports_dir)])
                _json_response(self, {"ok": True, "exports_dir": str(exports_dir)})
            except Exception as exc:
                _json_response(self, {"ok": False, "message": str(exc)}, 500)
            return

        if path == "/api/fetch":
            days = max(1, min(14, int(body.get("days") or 7)))
            settings = load_settings(BASE_DIR)
            proxy_url = str(
                body.get("proxy_url") if "proxy_url" in body else settings.get("proxy_url", "")
            ).strip()
            data = fetch_all_sports(days=days, proxy_url=proxy_url)
            save_sports_data(BASE_DIR, data)
            _json_response(self, {"ok": True, "data": data})
            return

        if path == "/api/settings":
            if "proxy_url" in body:
                raw_proxy = str(body.get("proxy_url") or "").strip()
                if raw_proxy:
                    parsed_p = urllib.parse.urlparse(raw_proxy)
                    if parsed_p.scheme.lower() not in ("http", "https", "socks5", "socks5h", "socks") or not parsed_p.hostname:
                        _json_response(
                            self,
                            {"ok": False, "message": "代理地址格式无效，请使用 http:// 或 socks5:// 开头（例如 http://127.0.0.1:7890）"},
                            400,
                        )
                        return
            settings = load_settings(BASE_DIR)
            for key in ("proxy_url", "program_title", "top_n", "auto_interval", "bg_mode", "export_dir", "auto_fetch_on_open"):
                if key in body:
                    settings[key] = body[key]
            if "export_dir" in body:
                try:
                    _RENDER_MANAGER.set_exports_dir(str(body.get("export_dir") or ""))
                except Exception:
                    pass
            save_settings(BASE_DIR, settings)
            _json_response(self, {"ok": True, "settings": settings})
            return

        self.send_error(HTTPStatus.NOT_FOUND, "API not found")


def _start_auto_exit_watchdog(server: ThreadingHTTPServer) -> None:
    start_ts = time.monotonic()

    def _watch() -> None:
        while True:
            time.sleep(0.5)
            now_ts = time.monotonic()
            with _STATE_LOCK:
                has_client = _HAS_CLIENT
                last_hb = _LAST_HEARTBEAT
                bye_at = _BYE_AT
                dialog_open = _DIALOG_OPEN_COUNT > 0
            # Never auto-exit while a 1080p render or native folder dialog is active!
            if _RENDER_MANAGER.is_busy() or dialog_open:
                continue
            if bye_at is not None and (now_ts - bye_at) >= 4.0 and last_hb <= bye_at:
                server.shutdown()
                return
            if has_client and (now_ts - last_hb) >= 15.0:
                server.shutdown()
                return
            if not has_client and (now_ts - start_ts) >= 45.0:
                server.shutdown()
                return

    threading.Thread(target=_watch, daemon=True).start()


def main() -> int:
    if sys.stdout is None:
        sys.stdout = open(os.devnull, "w", encoding="utf-8")
    elif hasattr(sys.stdout, "reconfigure"):
        sys.stdout.reconfigure(encoding="utf-8")
    if sys.stderr is None:
        sys.stderr = open(os.devnull, "w", encoding="utf-8")

    parser = argparse.ArgumentParser(description="启动体育赛事广播模板与数据工作台")
    parser.add_argument("--host", default="127.0.0.1", help="监听地址")
    parser.add_argument("--port", type=int, default=8766, help="端口，默认 8766")
    parser.add_argument("--no-browser", action="store_true", help="不自动打开浏览器")
    parser.add_argument(
        "--auto-exit",
        action="store_true",
        default=IS_FROZEN,
        help="关闭网页后自动退出后台服务",
    )
    args = parser.parse_args()

    global _SERVER_URL
    chosen_port = args.port
    url = f"http://{args.host}:{chosen_port}"
    _SERVER_URL = url
    server: Optional[BroadcastHTTPServer] = None
    try:
        server = BroadcastHTTPServer((args.host, chosen_port), SportsWorkbenchHandler)
    except OSError:
        # Check if existing server on default port lacks FFmpeg while THIS launch has FFmpeg!
        reuse_existing = True
        this_has_ff = bool(_RENDER_MANAGER.get_status().get("has_ffmpeg"))
        if this_has_ff:
            try:
                import urllib.request as _ureq

                with _ureq.urlopen(f"{url}/api/render/status", timeout=1.5) as _resp:
                    _existing = json.loads(_resp.read().decode("utf-8"))
                if not _existing.get("has_ffmpeg"):
                    reuse_existing = False
            except Exception:
                reuse_existing = False

        if reuse_existing:
            print(f"提示：端口 {chosen_port} 已有服务在运行，直接打开浏览器：{url}")
            if not args.no_browser:
                webbrowser.open(url)
            return 0

        # Bind next free port so full-FFmpeg EXE never gets shadowed by an older lite instance
        for cand_port in range(chosen_port + 1, chosen_port + 20):
            try:
                server = BroadcastHTTPServer((args.host, cand_port), SportsWorkbenchHandler)
                chosen_port = cand_port
                url = f"http://{args.host}:{chosen_port}"
                _SERVER_URL = url
                break
            except OSError:
                continue
        if server is None:
            raise RuntimeError("未能找到可用本地端口启动服务")

    print("=" * 60)
    print("  体育赛事广播模板工作台 已启动")
    print(f"  工作台地址: {url}")
    print("=" * 60)

    if args.auto_exit:
        _start_auto_exit_watchdog(server)

    if not args.no_browser:
        threading.Timer(0.4, lambda: webbrowser.open(url)).start()

    try:
        server.serve_forever()
    except KeyboardInterrupt:
        pass
    finally:
        server.server_close()
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
