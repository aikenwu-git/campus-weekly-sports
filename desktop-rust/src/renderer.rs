use std::collections::{HashMap, HashSet, VecDeque};
use std::fs;
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use base64::Engine;
use chrono::Utc;
use futures::{SinkExt, StreamExt};
use serde_json::{json, Value};
use tokio::net::TcpStream;
use tokio::sync::{Notify, Semaphore};
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream};

use crate::fetchers::local_tz;
use crate::mp4_muxer::{mux_h264_mp4, parse_h264_upload_blob};

#[cfg(target_os = "windows")]
use std::os::windows::process::CommandExt;

#[cfg(target_os = "windows")]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

pub const WIDTH: u16 = 1920;
pub const HEIGHT: u16 = 1080;

// =============================================================================
// Dedicated Render-Only Windows Job Object + Live Memory Headroom Query
// - Assigns ONLY headless Edge & FFmpeg render children (never Explorer/WebView2)
// - Guarantees ZERO orphaned msedge.exe / ffmpeg.exe on window close or crash
// - Queries GlobalMemoryStatusEx so concurrent workers NEVER exhaust commit RAM
// =============================================================================
#[cfg(target_os = "windows")]
mod win_guard {
    use std::ffi::c_void;
    use std::mem::size_of;
    use std::os::windows::io::AsRawHandle;
    use std::process::Child;
    use std::sync::{Mutex, OnceLock};

    #[repr(C)]
    #[derive(Default)]
    struct IoCounters {
        read_op: u64,
        write_op: u64,
        other_op: u64,
        read_tr: u64,
        write_tr: u64,
        other_tr: u64,
    }

    #[repr(C)]
    #[derive(Default)]
    struct BasicLimitInfo {
        per_process_user_time: i64,
        per_job_user_time: i64,
        limit_flags: u32,
        min_ws: usize,
        max_ws: usize,
        active_limit: u32,
        affinity: usize,
        priority_class: u32,
        scheduling_class: u32,
    }

    #[repr(C)]
    #[derive(Default)]
    struct ExtendedLimitInfo {
        basic: BasicLimitInfo,
        io_info: IoCounters,
        process_mem_limit: usize,
        job_mem_limit: usize,
        peak_process_mem: usize,
        peak_job_mem: usize,
    }

    #[repr(C)]
    struct MemoryStatusEx {
        dw_length: u32,
        dw_memory_load: u32,
        ull_total_phys: u64,
        ull_avail_phys: u64,
        ull_total_page_file: u64,
        ull_avail_page_file: u64,
        ull_total_virtual: u64,
        ull_avail_virtual: u64,
        ull_avail_extended_virtual: u64,
    }

    const JOB_OBJECT_EXTENDED_LIMIT_INFORMATION: u32 = 9;
    const JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE: u32 = 0x0000_2000;

    extern "system" {
        fn CreateJobObjectW(attrs: *const c_void, name: *const u16) -> *mut c_void;
        fn SetInformationJobObject(
            job: *mut c_void,
            info_class: u32,
            info: *const c_void,
            info_len: u32,
        ) -> i32;
        fn AssignProcessToJobObject(job: *mut c_void, proc: *mut c_void) -> i32;
        fn TerminateJobObject(job: *mut c_void, exit_code: u32) -> i32;
        fn CloseHandle(handle: *mut c_void) -> i32;
        fn GlobalMemoryStatusEx(buf: *mut MemoryStatusEx) -> i32;
    }

    struct JobHandle(usize);

    static RENDER_JOB: OnceLock<Mutex<Option<JobHandle>>> = OnceLock::new();

    fn get_or_create_job() -> Option<usize> {
        let cell = RENDER_JOB.get_or_init(|| Mutex::new(None));
        let mut guard = cell.lock().ok()?;
        if let Some(ref h) = *guard {
            return Some(h.0);
        }
        unsafe {
            let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
            if job.is_null() {
                return None;
            }
            let mut info = ExtendedLimitInfo::default();
            info.basic.limit_flags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            if SetInformationJobObject(
                job,
                JOB_OBJECT_EXTENDED_LIMIT_INFORMATION,
                (&info as *const ExtendedLimitInfo).cast(),
                size_of::<ExtendedLimitInfo>() as u32,
            ) == 0
            {
                let _ = CloseHandle(job);
                return None;
            }
            let raw = job as usize;
            *guard = Some(JobHandle(raw));
            Some(raw)
        }
    }

    pub fn assign_render_child(child: &Child) {
        if let Some(raw_job) = get_or_create_job() {
            unsafe {
                let _ = AssignProcessToJobObject(raw_job as *mut c_void, child.as_raw_handle());
            }
        }
    }

    pub fn terminate_all_render_children() {
        if let Some(cell) = RENDER_JOB.get() {
            if let Ok(mut guard) = cell.lock() {
                if let Some(h) = guard.take() {
                    unsafe {
                        let _ = TerminateJobObject(h.0 as *mut c_void, 0);
                        let _ = CloseHandle(h.0 as *mut c_void);
                    }
                }
            }
        }
    }

    /// Returns conservative available commit headroom in MB (minimum of available pagefile commit and physical RAM).
    pub fn available_memory_mb() -> u64 {
        let mut ms = MemoryStatusEx {
            dw_length: size_of::<MemoryStatusEx>() as u32,
            dw_memory_load: 0,
            ull_total_phys: 0,
            ull_avail_phys: 0,
            ull_total_page_file: 0,
            ull_avail_page_file: 0,
            ull_total_virtual: 0,
            ull_avail_virtual: 0,
            ull_avail_extended_virtual: 0,
        };
        unsafe {
            if GlobalMemoryStatusEx(&mut ms) != 0 {
                let avail_commit_mb = ms.ull_avail_page_file / (1024 * 1024);
                let avail_phys_mb = ms.ull_avail_phys / (1024 * 1024);
                // Commit exhaustion triggers Chromium 0xE0000008 OOM; stay well below commit ceiling!
                return avail_commit_mb.min(avail_phys_mb.saturating_add(1024));
            }
        }
        4096
    }
}

#[cfg(not(target_os = "windows"))]
mod win_guard {
    use std::process::Child;
    pub fn assign_render_child(_child: &Child) {}
    pub fn terminate_all_render_children() {}
    pub fn available_memory_mb() -> u64 {
        4096
    }
}

static ACTIVE_TEMP_DIRS: OnceLock<Mutex<Vec<PathBuf>>> = OnceLock::new();

fn register_temp_dir(p: &Path) {
    let list = ACTIVE_TEMP_DIRS.get_or_init(|| Mutex::new(Vec::new()));
    if let Ok(mut g) = list.lock() {
        g.push(p.to_path_buf());
    }
}

fn unregister_temp_dir(p: &Path) {
    let list = ACTIVE_TEMP_DIRS.get_or_init(|| Mutex::new(Vec::new()));
    if let Ok(mut g) = list.lock() {
        g.retain(|x| x != p);
    }
}

pub fn terminate_render_children_and_cleanup() {
    win_guard::terminate_all_render_children();
    std::thread::sleep(Duration::from_millis(120));
    if let Some(list) = ACTIVE_TEMP_DIRS.get() {
        if let Ok(mut g) = list.lock() {
            for p in g.drain(..) {
                let _ = fs::remove_dir_all(p);
            }
        }
    }
}

/// Best-effort cleanup of stale temp folders older than 2 hours left from any crashed/killed prior runs.
pub fn sweep_stale_temp_dirs() {
    let tmp = std::env::temp_dir();
    let Ok(rd) = fs::read_dir(&tmp) else { return };
    let cutoff = std::time::SystemTime::now()
        .checked_sub(Duration::from_secs(7200))
        .unwrap_or(std::time::UNIX_EPOCH);
    for entry in rd.flatten() {
        let name = entry.file_name();
        let Some(ns) = name.to_str() else { continue };
        if !ns.starts_with("sports_rust_frames_") && !ns.starts_with("sports_rust_w_") {
            continue;
        }
        if let Ok(meta) = entry.metadata() {
            if meta.is_dir() {
                if let Ok(mod_t) = meta.modified() {
                    if mod_t < cutoff {
                        let _ = fs::remove_dir_all(entry.path());
                    }
                }
            }
        }
    }
}

fn apply_no_window(cmd: &mut Command) -> &mut Command {
    #[cfg(target_os = "windows")]
    {
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

fn unique_suffix() -> u64 {
    static SEQ: AtomicU64 = AtomicU64::new(1);
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);
    (ts << 12) ^ n ^ (std::process::id() as u64)
}

pub fn find_browser_exe() -> Option<PathBuf> {
    let mut candidates: Vec<PathBuf> = Vec::new();
    #[cfg(target_os = "windows")]
    {
        candidates.extend([
            PathBuf::from(r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe"),
            PathBuf::from(r"C:\Program Files\Microsoft\Edge\Application\msedge.exe"),
            PathBuf::from(r"C:\Program Files\Google\Chrome\Application\chrome.exe"),
            PathBuf::from(r"C:\Program Files (x86)\Google\Chrome\Application\chrome.exe"),
        ]);
        for name in ["msedge.exe", "chrome.exe"] {
            if let Some(p) = which_in_path(name) {
                candidates.push(p);
            }
        }
    }
    #[cfg(target_os = "macos")]
    {
        candidates.extend([
            PathBuf::from("/Applications/Google Chrome.app/Contents/MacOS/Google Chrome"),
            PathBuf::from("/Applications/Microsoft Edge.app/Contents/MacOS/Microsoft Edge"),
            PathBuf::from("/Applications/Chromium.app/Contents/MacOS/Chromium"),
        ]);
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        for name in [
            "google-chrome",
            "google-chrome-stable",
            "chromium",
            "chromium-browser",
            "microsoft-edge",
        ] {
            if let Some(p) = which_in_path(name) {
                candidates.push(p);
            }
        }
    }
    candidates.into_iter().find(|p| p.is_file())
}

fn which_in_path(name: &str) -> Option<PathBuf> {
    let paths = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&paths) {
        let cand = dir.join(name);
        if cand.is_file() {
            return Some(cand);
        }
    }
    None
}

#[cfg(feature = "embed-ffmpeg")]
fn extract_embedded_ffmpeg(base_dir: &Path) -> Option<PathBuf> {
    #[cfg(target_os = "windows")]
    const EMBEDDED_FFMPEG: &[u8] = include_bytes!("../../tools/ffmpeg.exe");
    #[cfg(not(target_os = "windows"))]
    const EMBEDDED_FFMPEG: &[u8] = include_bytes!("../../tools/ffmpeg");

    let ff_name = if cfg!(target_os = "windows") {
        "ffmpeg.exe"
    } else {
        "ffmpeg"
    };
    let tools_dir = base_dir.join("tools");
    let target = tools_dir.join(ff_name);
    let need_write = match fs::metadata(&target) {
        Ok(m) => m.len() != EMBEDDED_FFMPEG.len() as u64,
        Err(_) => true,
    };
    if need_write {
        let _ = fs::create_dir_all(&tools_dir);
        let tmp = tools_dir.join(format!(".{}.{}.tmp", ff_name, std::process::id()));
        if fs::write(&tmp, EMBEDDED_FFMPEG).is_ok() {
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let _ = fs::set_permissions(&tmp, fs::Permissions::from_mode(0o755));
            }
            if fs::rename(&tmp, &target).is_err() {
                let _ = fs::remove_file(&tmp);
                if !target.is_file() {
                    return None;
                }
            }
        } else {
            let _ = fs::remove_file(&tmp);
            return None;
        }
    }
    target.is_file().then_some(target)
}

pub fn find_ffmpeg_exe(base_dir: &Path) -> Option<PathBuf> {
    let ff_name = if cfg!(target_os = "windows") {
        "ffmpeg.exe"
    } else {
        "ffmpeg"
    };
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        if let Some(exe_dir) = exe.parent() {
            candidates.push(exe_dir.join("tools").join(ff_name));
            candidates.push(exe_dir.join(ff_name));
            // Dev builds inside desktop-rust/target/release or debug -> check repo root tools/
            let mut cur = exe_dir.to_path_buf();
            for _ in 0..4 {
                if let Some(parent) = cur.parent() {
                    candidates.push(parent.join("tools").join(ff_name));
                    cur = parent.to_path_buf();
                } else {
                    break;
                }
            }
        }
    }
    candidates.push(base_dir.join("tools").join(ff_name));
    if let Some(docs) = dirs::document_dir() {
        candidates.push(docs.join("CampusWeeklySports").join("tools").join(ff_name));
    }
    if let Some(found) = candidates.into_iter().find(|p| p.is_file()) {
        return Some(found);
    }
    #[cfg(feature = "embed-ffmpeg")]
    if let Some(extracted) = extract_embedded_ffmpeg(base_dir) {
        return Some(extracted);
    }
    which_in_path(ff_name)
}

pub fn resolve_default_exports_dir(base_dir: &Path) -> PathBuf {
    if let Some(dl) = dirs::download_dir() {
        if dl.is_dir() {
            return dl;
        }
    }
    let fb = base_dir.join("exports");
    let _ = fs::create_dir_all(&fb);
    fb
}

#[derive(Debug, Clone)]
struct EncoderChoice {
    name: String,
    args: Vec<String>,
    label: String,
}

fn x264_fallback_args() -> Vec<String> {
    vec![
        "-c:v".into(),
        "libx264".into(),
        "-preset".into(),
        "ultrafast".into(),
        "-crf".into(),
        "15".into(),
        "-x264-params".into(),
        "qpmin=10:ipratio=1.05".into(),
        "-profile:v".into(),
        "high".into(),
        "-level".into(),
        "4.2".into(),
        "-bf".into(),
        "0".into(),
        "-pix_fmt".into(),
        "yuv420p".into(),
    ]
}

fn probe_best_h264_encoder(ffmpeg_exe: &Path) -> EncoderChoice {
    static CACHE: OnceLock<Mutex<HashMap<PathBuf, EncoderChoice>>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Ok(guard) = cache.lock() {
        if let Some(found) = guard.get(ffmpeg_exe) {
            return found.clone();
        }
    }

    let candidates = [
        EncoderChoice {
            name: "h264_nvenc".into(),
            args: vec![
                "-c:v", "h264_nvenc", "-preset", "p4", "-rc", "vbr", "-cq", "18", "-b:v", "0",
                "-bf", "0", "-pix_fmt", "yuv420p",
            ]
            .into_iter()
            .map(String::from)
            .collect(),
            label: "FFmpeg NVENC GPU 极速合成".into(),
        },
        EncoderChoice {
            name: "h264_qsv".into(),
            args: vec![
                "-c:v", "h264_qsv", "-preset", "faster", "-global_quality", "18", "-bf", "0",
                "-pix_fmt", "yuv420p",
            ]
            .into_iter()
            .map(String::from)
            .collect(),
            label: "FFmpeg Intel QSV 硬件加速".into(),
        },
    ];

    let mut chosen = EncoderChoice {
        name: "libx264".into(),
        args: x264_fallback_args(),
        label: "Rust + FFmpeg 原生多核渲染引擎 (x264)".into(),
    };

    for cand in candidates {
        let mut cmd = Command::new(ffmpeg_exe);
        apply_no_window(&mut cmd);
        cmd.args([
            "-y",
            "-hide_banner",
            "-loglevel",
            "error",
            "-f",
            "lavfi",
            "-i",
            "color=c=black:s=1920x1080:r=60:d=0.05",
        ])
        .args(&cand.args)
        .args(["-f", "null", "-"])
        .stdout(Stdio::null())
        .stderr(Stdio::null());
        if let Ok(st) = cmd.status() {
            if st.success() {
                chosen = cand;
                break;
            }
        }
    }

    if let Ok(mut guard) = cache.lock() {
        guard.insert(ffmpeg_exe.to_path_buf(), chosen.clone());
    }
    chosen
}

fn pick_free_port() -> Result<u16, String> {
    let listener = TcpListener::bind(("127.0.0.1", 0)).map_err(|e| e.to_string())?;
    Ok(listener.local_addr().map_err(|e| e.to_string())?.port())
}

// =============================================================================
// Async Chrome DevTools Protocol Client + RAII Headless Edge Worker
// =============================================================================
struct CdpClient {
    ws: WebSocketStream<MaybeTlsStream<TcpStream>>,
    next_id: u64,
}

impl CdpClient {
    async fn connect(ws_url: &str) -> Result<Self, String> {
        let (ws, _) = tokio_tungstenite::connect_async(ws_url)
            .await
            .map_err(|e| format!("CDP WebSocket 连接失败: {e}"))?;
        Ok(Self { ws, next_id: 0 })
    }

    async fn call(&mut self, method: &str, params: Value) -> Result<Value, String> {
        self.next_id += 1;
        let req_id = self.next_id;
        let payload = json!({ "id": req_id, "method": method, "params": params }).to_string();
        self.ws
            .send(Message::Text(payload.into()))
            .await
            .map_err(|e| format!("CDP 发送失败: {e}"))?;

        loop {
            let msg = tokio::time::timeout(Duration::from_secs(60), self.ws.next())
                .await
                .map_err(|_| format!("CDP {method} 响应超时"))?
                .ok_or_else(|| "CDP WebSocket 已断开".to_string())?
                .map_err(|e| format!("CDP 读取错误: {e}"))?;

            match msg {
                Message::Text(txt) => {
                    let parsed: Value = serde_json::from_str(txt.as_str())
                        .map_err(|e| format!("CDP JSON 解析错误: {e}"))?;
                    if parsed.get("id").and_then(Value::as_u64) == Some(req_id) {
                        if let Some(err) = parsed.get("error") {
                            return Err(format!("CDP {method} failed: {err}"));
                        }
                        return Ok(parsed.get("result").cloned().unwrap_or(Value::Null));
                    }
                }
                Message::Ping(p) => {
                    let _ = self.ws.send(Message::Pong(p)).await;
                }
                Message::Close(_) => return Err("CDP 连接被远端关闭".into()),
                _ => {}
            }
        }
    }

    async fn eval_js(&mut self, expr: &str) -> Result<Value, String> {
        let res = self
            .call(
                "Runtime.evaluate",
                json!({
                    "expression": expr,
                    "awaitPromise": true,
                    "returnByValue": true,
                }),
            )
            .await?;
        if let Some(exc) = res.get("exceptionDetails") {
            let desc = exc
                .pointer("/exception/description")
                .and_then(Value::as_str)
                .or_else(|| exc.get("text").and_then(Value::as_str))
                .unwrap_or("JS exception");
            return Err(format!("JS exception during render: {desc}"));
        }
        Ok(res.pointer("/result/value").cloned().unwrap_or(Value::Null))
    }

    async fn capture_screenshot(&mut self, params: Value) -> Result<Value, String> {
        let mut last_err = String::new();
        for attempt in 0..4 {
            match self.call("Page.captureScreenshot", params.clone()).await {
                Ok(v) => return Ok(v),
                Err(e) => {
                    last_err = e;
                    if attempt < 3 && last_err.contains("Unable to capture screenshot") {
                        tokio::time::sleep(Duration::from_millis(80 * (attempt as u64 + 1))).await;
                        continue;
                    }
                    return Err(last_err);
                }
            }
        }
        Err(last_err)
    }
}

struct HeadlessWorker {
    tmp_profile: PathBuf,
    proc: Option<Child>,
    cdp: CdpClient,
}

impl Drop for HeadlessWorker {
    fn drop(&mut self) {
        if let Some(mut child) = self.proc.take() {
            let exited = child.try_wait().ok().flatten().is_some();
            if !exited {
                let _ = child.kill();
                let _ = child.wait();
            }
        }
        // Brief retry if Chromium file handles are still releasing on Windows
        if fs::remove_dir_all(&self.tmp_profile).is_err() {
            std::thread::sleep(Duration::from_millis(80));
            let _ = fs::remove_dir_all(&self.tmp_profile);
        }
        unregister_temp_dir(&self.tmp_profile);
    }
}

impl HeadlessWorker {
    /// Gracefully ask Edge to shut down via CDP `Browser.close` before falling back to kill,
    /// eliminating Windows WER crash reports (0xc0000005 / 0xe0000008) & locked profile files!
    async fn shutdown(mut self) {
        let _ = tokio::time::timeout(
            Duration::from_millis(800),
            self.cdp.call("Browser.close", json!({})),
        )
        .await;
        if let Some(ref mut child) = self.proc {
            for _ in 0..25 {
                if child.try_wait().ok().flatten().is_some() {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(80)).await;
            }
        }
        // Drop runs cleanly now (proc already exited with code 0!)
    }

    async fn start(
        browser_exe: &Path,
        target_url: &str,
        disable_gpu: bool,
        cancel: &AtomicBool,
    ) -> Result<Self, String> {
        let cdp_port = pick_free_port()?;
        let tmp_profile = std::env::temp_dir().join(format!("sports_rust_w_{}", unique_suffix()));
        let _ = fs::create_dir_all(&tmp_profile);
        register_temp_dir(&tmp_profile);

        let mut cmd = Command::new(browser_exe);
        apply_no_window(&mut cmd);
        cmd.args([
            "--headless=new",
            &format!("--remote-debugging-port={cdp_port}"),
            &format!("--user-data-dir={}", tmp_profile.display()),
            "--window-size=1280,720",
            "--force-device-scale-factor=1.5",
            "--hide-scrollbars",
            "--disable-background-timer-throttling",
            "--disable-renderer-backgrounding",
            "--disable-backgrounding-occluded-windows",
            "--disable-gpu-vsync",
            "--disable-frame-rate-limit",
            "--disable-crash-reporter",
            "--noerrdialogs",
            "--disable-extensions",
            "--disable-sync",
            "--disable-component-update",
            "--disable-default-apps",
            "--disable-background-networking",
            "--metrics-recording-only",
            "--disk-cache-size=1",
            "--js-flags=--max-old-space-size=384",
            "--disable-features=Translate,BackForwardCache,MediaRouter,OptimizationHints,CalculateNativeWinOcclusion",
            "--no-first-run",
            "--no-default-browser-check",
        ]);
        if disable_gpu {
            cmd.arg("--disable-gpu");
        }
        cmd.arg(target_url)
            .stdout(Stdio::null())
            .stderr(Stdio::null());

        let mut child = cmd.spawn().map_err(|e| format!("启动离屏浏览器失败: {e}"))?;
        win_guard::assign_render_child(&child);

        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(2))
            .no_proxy()
            .build()
            .map_err(|e| e.to_string())?;

        let mut ws_url = String::new();
        for _ in 0..80 {
            if cancel.load(Ordering::Relaxed) {
                let _ = child.kill();
                let _ = child.wait();
                let _ = fs::remove_dir_all(&tmp_profile);
                return Err("已取消渲染".into());
            }
            if let Ok(resp) = client
                .get(format!("http://127.0.0.1:{cdp_port}/json"))
                .send()
                .await
            {
                if let Ok(targets) = resp.json::<Value>().await {
                    if let Some(arr) = targets.as_array() {
                        for tg in arr {
                            if tg.get("type").and_then(Value::as_str) == Some("page") {
                                if let Some(u) =
                                    tg.get("webSocketDebuggerUrl").and_then(Value::as_str)
                                {
                                    ws_url = u.to_string();
                                    break;
                                }
                            }
                        }
                    }
                }
            }
            if !ws_url.is_empty() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }

        if ws_url.is_empty() {
            let _ = child.kill();
            let _ = child.wait();
            let _ = fs::remove_dir_all(&tmp_profile);
            return Err("离屏浏览器启动超时，未能建立渲染通道".into());
        }

        let cdp = match CdpClient::connect(&ws_url).await {
            Ok(c) => c,
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                let _ = fs::remove_dir_all(&tmp_profile);
                return Err(e);
            }
        };

        let mut worker = Self {
            tmp_profile,
            proc: Some(child),
            cdp,
        };

        worker.cdp.call("Page.enable", json!({})).await?;
        worker.cdp.call("Runtime.enable", json!({})).await?;
        // Strictly lock native 1920x1080 (1280x720 @ dpr 1.5) for 0.0px stretch across every frame!
        worker
            .cdp
            .call(
                "Emulation.setDeviceMetricsOverride",
                json!({
                    "width": 1280,
                    "height": 720,
                    "deviceScaleFactor": 1.5,
                    "mobile": false,
                }),
            )
            .await?;

        for _ in 0..250 {
            if cancel.load(Ordering::Relaxed) {
                return Err("已取消渲染".into());
            }
            let ready = worker
                .cdp
                .eval_js("Boolean(window.__exportApi && window.__exportApi.isReady())")
                .await
                .unwrap_or(Value::Bool(false));
            if ready.as_bool() == Some(true) {
                return Ok(worker);
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        Err("舞台数据加载超时，请先抓取赛事数据后再导出".into())
    }
}

// =============================================================================
// Render Manager State & Parallel Pipeline
// =============================================================================
struct RenderState {
    status: String,
    job_id: String,
    percent: u32,
    label: String,
    fps: u32,
    rendered_frames: usize,
    total_frames: usize,
    elapsed_sec: f64,
    result: Value,
    error: String,
    exports_dir: PathBuf,
    encoder_engine: String,
}

pub struct RenderManager {
    base_dir: PathBuf,
    default_exports_dir: PathBuf,
    server_url: Mutex<String>,
    state: Mutex<RenderState>,
    cancel_flag: Arc<AtomicBool>,
    upload_slot: Mutex<(String, Option<Vec<u8>>)>,
    upload_notify: Arc<Notify>,
}

impl RenderManager {
    pub fn new(base_dir: PathBuf, initial_export_dir: &str) -> Self {
        let default_dir = resolve_default_exports_dir(&base_dir);
        let mut exports_dir = default_dir.clone();
        if !initial_export_dir.trim().is_empty() {
            let p = PathBuf::from(initial_export_dir.trim());
            if fs::create_dir_all(&p).is_ok() && p.is_dir() {
                exports_dir = p;
            }
        }
        Self {
            base_dir,
            default_exports_dir: default_dir,
            server_url: Mutex::new(String::new()),
            state: Mutex::new(RenderState {
                status: "idle".into(),
                job_id: String::new(),
                percent: 0,
                label: String::new(),
                fps: 50,
                rendered_frames: 0,
                total_frames: 0,
                elapsed_sec: 0.0,
                result: Value::Null,
                error: String::new(),
                exports_dir,
                encoder_engine: String::new(),
            }),
            cancel_flag: Arc::new(AtomicBool::new(false)),
            upload_slot: Mutex::new((String::new(), None)),
            upload_notify: Arc::new(Notify::new()),
        }
    }

    pub fn set_server_url(&self, url: String) {
        if let Ok(mut g) = self.server_url.lock() {
            *g = url;
        }
    }

    pub fn exports_dir(&self) -> PathBuf {
        self.state
            .lock()
            .map(|g| g.exports_dir.clone())
            .unwrap_or_else(|_| self.default_exports_dir.clone())
    }

    pub fn set_exports_dir(&self, raw: &str) -> Result<PathBuf, String> {
        let trimmed = raw.trim();
        let target = if trimmed.is_empty() {
            self.default_exports_dir.clone()
        } else {
            PathBuf::from(trimmed)
        };
        fs::create_dir_all(&target).map_err(|e| format!("无法创建目录: {e}"))?;
        if !target.is_dir() {
            return Err("所选路径不是有效文件夹".into());
        }
        if let Ok(mut g) = self.state.lock() {
            g.exports_dir = target.clone();
        }
        Ok(target)
    }

    pub fn cancel(&self) {
        self.cancel_flag.store(true, Ordering::Relaxed);
    }

    pub fn receive_upload(&self, job_id: &str, blob: Vec<u8>) -> bool {
        let mut accepted = false;
        if let Ok(mut slot) = self.upload_slot.lock() {
            if slot.0 == job_id {
                slot.1 = Some(blob);
                accepted = true;
            }
        }
        if accepted {
            self.upload_notify.notify_waiters();
        }
        accepted
    }

    pub fn get_status(&self) -> Value {
        let ff = find_ffmpeg_exe(&self.base_dir);
        let enc_label = if let Some(ref ff_exe) = ff {
            let enc = probe_best_h264_encoder(ff_exe);
            format!("{} · 真帧率原画", enc.label)
        } else {
            "浏览器内置 H.264 编码器".into()
        };

        let g = self.state.lock().expect("render state lock");
        json!({
            "status": g.status,
            "job_id": g.job_id,
            "percent": g.percent,
            "label": g.label,
            "fps": g.fps,
            "width": WIDTH,
            "height": HEIGHT,
            "rendered_frames": g.rendered_frames,
            "total_frames": g.total_frames,
            "elapsed_sec": g.elapsed_sec,
            "result": g.result,
            "error": g.error,
            "exports_dir": g.exports_dir.to_string_lossy(),
            "default_exports_dir": self.default_exports_dir.to_string_lossy(),
            "has_ffmpeg": ff.is_some(),
            "encoder_engine": if g.encoder_engine.is_empty() { enc_label } else { g.encoder_engine.clone() },
        })
    }

    fn update_state<F: FnOnce(&mut RenderState)>(&self, f: F) {
        if let Ok(mut g) = self.state.lock() {
            f(&mut g);
        }
    }

    pub fn start_export(
        self: &Arc<Self>,
        slide_ids: Vec<String>,
        fps: u32,
        hold_sec: f64,
        bg_mode: String,
        include_opening_stinger: bool,
    ) -> Value {
        let fps_val = if [25, 30, 50, 60].contains(&fps) { fps } else { 50 };
        let hold_val = hold_sec.clamp(2.0, 20.0);
        let Some(browser_exe) = find_browser_exe() else {
            return json!({ "ok": false, "message": "未找到 Microsoft Edge 或 Chrome 浏览器，无法进行 1080p 渲染" });
        };
        let ffmpeg_exe = find_ffmpeg_exe(&self.base_dir);
        let job_id = format!("{:012x}", unique_suffix());

        {
            let mut g = self.state.lock().expect("state lock");
            if g.status == "running" || g.status == "muxing" {
                return json!({ "ok": false, "message": "当前已有渲染任务正在进行中" });
            }
            self.cancel_flag.store(false, Ordering::Relaxed);
            if let Ok(mut slot) = self.upload_slot.lock() {
                *slot = (job_id.clone(), None);
            }
            g.status = "running".into();
            g.job_id = job_id.clone();
            g.percent = 1;
            g.label = "正在启动 Rust 多路并发 1080p 离屏渲染引擎…".into();
            g.fps = fps_val;
            g.rendered_frames = 0;
            g.total_frames = 0;
            g.elapsed_sec = 0.0;
            g.result = Value::Null;
            g.error.clear();
            g.encoder_engine = if let Some(ref ff_exe) = ffmpeg_exe {
                let enc = probe_best_h264_encoder(ff_exe);
                format!("{} · 真帧率原画", enc.label)
            } else {
                "浏览器内置 H.264 编码器".into()
            };
        }

        let mgr = Arc::clone(self);
        let jid = job_id.clone();
        tokio::spawn(async move {
            mgr.run_job(
                jid,
                browser_exe,
                ffmpeg_exe,
                slide_ids,
                fps_val,
                hold_val,
                bg_mode,
                include_opening_stinger,
            )
            .await;
        });

        json!({ "ok": true, "job_id": job_id })
    }

    #[allow(clippy::too_many_arguments)]
    async fn run_job(
        self: Arc<Self>,
        job_id: String,
        browser_exe: PathBuf,
        ffmpeg_exe: Option<PathBuf>,
        slide_ids: Vec<String>,
        fps: u32,
        hold_sec: f64,
        bg_mode: String,
        include_opening_stinger: bool,
    ) {
        let t_start = Instant::now();
        let res = self
            .run_job_inner(
                &job_id,
                &browser_exe,
                ffmpeg_exe.as_deref(),
                &slide_ids,
                fps,
                hold_sec,
                &bg_mode,
                include_opening_stinger,
                t_start,
            )
            .await;

        match res {
            Ok(info) => {
                let fname = info.get("filename").and_then(Value::as_str).unwrap_or("");
                let size_mb = info.get("size_mb").and_then(Value::as_f64).unwrap_or(0.0);
                let frames = info.get("frame_count").and_then(Value::as_u64).unwrap_or(0) as usize;
                let rsec = info.get("render_sec").and_then(Value::as_f64).unwrap_or(0.0);
                let msg = format!("导出成功：{fname}（{size_mb} MB）");
                self.update_state(|s| {
                    s.status = "done".into();
                    s.percent = 100;
                    s.rendered_frames = frames;
                    s.label = msg;
                    s.elapsed_sec = rsec;
                    s.result = info;
                });
            }
            Err(err) => {
                let is_cancel = self.cancel_flag.load(Ordering::Relaxed) || err.contains("已取消");
                let elapsed = (t_start.elapsed().as_secs_f64() * 10.0).round() / 10.0;
                self.update_state(|s| {
                    if is_cancel {
                        s.status = "cancelled".into();
                        s.label = "已取消渲染".into();
                    } else {
                        s.status = "error".into();
                        s.label = format!("导出失败：{err}");
                        s.error = err;
                    }
                    s.elapsed_sec = elapsed;
                });
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    async fn run_job_inner(
        self: &Arc<Self>,
        job_id: &str,
        browser_exe: &Path,
        ffmpeg_exe: Option<&Path>,
        slide_ids: &[String],
        fps: u32,
        hold_sec: f64,
        bg_mode: &str,
        include_opening_stinger: bool,
        t_start: Instant,
    ) -> Result<Value, String> {
        let server_base = self
            .server_url
            .lock()
            .map(|g| g.trim_end_matches('/').to_string())
            .unwrap_or_default();
        let target_url = format!("{server_base}/?stage=1&export=1&bg={bg_mode}");
        let use_ffmpeg = ffmpeg_exe.is_some();

        let mut primary =
            HeadlessWorker::start(browser_exe, &target_url, use_ffmpeg, &self.cancel_flag).await?;

        let plan_json = json!({
            "slideIds": slide_ids,
            "fps": fps,
            "holdSec": hold_sec,
            "includeOpeningStinger": include_opening_stinger,
            "useBrowserEncoder": !use_ffmpeg,
        })
        .to_string();

        let plan = primary
            .cdp
            .eval_js(&format!("window.__exportApi.prepare({plan_json})"))
            .await?;

        let segments = plan
            .get("segments")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let total_frames = plan
            .get("totalFrames")
            .and_then(Value::as_u64)
            .unwrap_or(0) as usize;
        if segments.is_empty() || total_frames == 0 {
            return Err("没有可渲染的模板画面，请至少勾选 1 个有数据的模板".into());
        }

        let exports_dir = self.exports_dir();
        fs::create_dir_all(&exports_dir).map_err(|e| format!("无法创建导出目录: {e}"))?;
        let ts_str = Utc::now()
            .with_timezone(&local_tz())
            .format("%Y%m%d_%H%M%S")
            .to_string();
        let out_name = format!("sports_broadcast_{ts_str}_1080p_{fps}fps.mp4");
        let out_path = exports_dir.join(&out_name);

        if let Some(ff_exe) = ffmpeg_exe {
            return self
                .run_ffmpeg_pipeline(
                    primary,
                    browser_exe,
                    &target_url,
                    &plan_json,
                    &segments,
                    total_frames,
                    fps,
                    ff_exe,
                    &out_path,
                    &out_name,
                    t_start,
                )
                .await;
        }

        // Fallback: WebCodecs H.264 + Pure-Rust MP4 Muxer
        let frame_ms = 1000.0 / (fps as f64);
        let mut rendered_frames = 0usize;
        for (seg_idx, seg) in segments.iter().enumerate() {
            if self.cancel_flag.load(Ordering::Relaxed) {
                return Err("已取消渲染".into());
            }
            let stype = seg.get("type").and_then(Value::as_str).unwrap_or("");
            let seg_frames = seg.get("frames").and_then(Value::as_u64).unwrap_or(1) as usize;
            let dur_ms = seg.get("durationMs").and_then(Value::as_f64).unwrap_or(1000.0);
            let lbl = seg
                .get("label")
                .and_then(Value::as_str)
                .unwrap_or("渲染片段")
                .to_string();
            let is_static = seg.get("static").and_then(Value::as_bool).unwrap_or(false)
                || matches!(stype, "hold" | "intro_hold" | "outro_black");

            if is_static {
                primary
                    .cdp
                    .eval_js(&format!("window.__exportApi.seekSegment({seg_idx}, {dur_ms})"))
                    .await?;
                let shot = primary
                    .cdp
                    .call("Page.captureScreenshot", json!({ "format": "jpeg", "quality": 95 }))
                    .await?;
                let b64 = shot.get("data").and_then(Value::as_str).unwrap_or("");
                let b64_json = serde_json::to_string(b64).unwrap_or_else(|_| "\"\"".into());
                primary
                    .cdp
                    .eval_js(&format!("window.__exportApi.encodeFrame({b64_json}, {seg_frames})"))
                    .await?;
                rendered_frames += seg_frames;
                let pct = ((rendered_frames * 94) / total_frames.max(1)).min(94) as u32;
                let el = (t_start.elapsed().as_secs_f64() * 10.0).round() / 10.0;
                self.update_state(|s| {
                    s.rendered_frames = rendered_frames;
                    s.total_frames = total_frames;
                    s.percent = pct;
                    s.label = format!("正在渲染：{lbl}");
                    s.elapsed_sec = el;
                });
            } else {
                for fi in 0..seg_frames {
                    if self.cancel_flag.load(Ordering::Relaxed) {
                        return Err("已取消渲染".into());
                    }
                    let t_ms = ((fi as f64) * frame_ms * 1000.0).round() / 1000.0;
                    primary
                        .cdp
                        .eval_js(&format!("window.__exportApi.seekSegment({seg_idx}, {t_ms})"))
                        .await?;
                    let shot = primary
                        .cdp
                        .call("Page.captureScreenshot", json!({ "format": "jpeg", "quality": 95 }))
                        .await?;
                    let b64 = shot.get("data").and_then(Value::as_str).unwrap_or("");
                    let b64_json = serde_json::to_string(b64).unwrap_or_else(|_| "\"\"".into());
                    primary
                        .cdp
                        .eval_js(&format!("window.__exportApi.encodeFrame({b64_json}, 1)"))
                        .await?;
                    rendered_frames += 1;
                    if fi % 4 == 0 || fi + 1 == seg_frames {
                        let pct = ((rendered_frames * 94) / total_frames.max(1)).min(94) as u32;
                        let el = (t_start.elapsed().as_secs_f64() * 10.0).round() / 10.0;
                        self.update_state(|s| {
                            s.rendered_frames = rendered_frames;
                            s.total_frames = total_frames;
                            s.percent = pct;
                            s.label = format!("正在渲染：{lbl}");
                            s.elapsed_sec = el;
                        });
                    }
                }
            }
        }

        self.update_state(|s| {
            s.status = "muxing".into();
            s.percent = 96;
            s.label = "正在封装标准 1080p H.264 MP4 视频文件…".into();
        });
        let upload_url = format!("{server_base}/api/render/upload/{job_id}");
        let url_json = serde_json::to_string(&upload_url).unwrap_or_default();
        let notified = self.upload_notify.notified();
        primary
            .cdp
            .eval_js(&format!("window.__exportApi.finishAndUpload({url_json})"))
            .await?;

        let blob = {
            let existing = self.upload_slot.lock().ok().and_then(|mut s| s.1.take());
            if let Some(b) = existing {
                b
            } else {
                let _ = tokio::time::timeout(Duration::from_secs(30), notified).await;
                self.upload_slot
                    .lock()
                    .ok()
                    .and_then(|mut s| s.1.take())
                    .ok_or_else(|| "编码数据回传超时".to_string())?
            }
        };
        primary.shutdown().await;

        let (avcc, samples) = parse_h264_upload_blob(&blob)?;
        let fsize = mux_h264_mp4(&out_path, WIDTH, HEIGHT, fps, &avcc, &samples)?;
        let dur_sec = ((samples.len() as f64 / fps as f64) * 100.0).round() / 100.0;
        let size_mb = ((fsize as f64 / (1024.0 * 1024.0)) * 100.0).round() / 100.0;
        let rsec = (t_start.elapsed().as_secs_f64() * 10.0).round() / 10.0;

        Ok(json!({
            "path": out_path.to_string_lossy(),
            "filename": out_name,
            "width": WIDTH,
            "height": HEIGHT,
            "fps": fps,
            "frame_count": samples.len(),
            "duration_sec": dur_sec,
            "file_size": fsize,
            "size_mb": size_mb,
            "render_sec": rsec,
            "encoder": "Rust 内置 H.264 MP4 封装",
        }))
    }

    #[allow(clippy::too_many_arguments)]
    async fn run_ffmpeg_pipeline(
        self: &Arc<Self>,
        primary: HeadlessWorker,
        browser_exe: &Path,
        target_url: &str,
        plan_json: &str,
        segments: &[Value],
        total_frames: usize,
        fps: u32,
        ffmpeg_exe: &Path,
        out_path: &Path,
        out_name: &str,
        t_start: Instant,
    ) -> Result<Value, String> {
        #[derive(Clone)]
        enum CapWork {
            Key {
                ckey: String,
                sidx: usize,
                seek_ms: f64,
                label: String,
            },
            AnimBatch(Vec<(usize, usize, usize, f64, String)>),
        }

        let mut key_tasks = Vec::new();
        let mut planned_keys = HashSet::new();
        let mut anim_tasks: Vec<(usize, usize, usize, f64, String)> = Vec::new();
        let step_ms = 1000.0 / (fps as f64);

        for (seg_idx, seg) in segments.iter().enumerate() {
            let stype = seg.get("type").and_then(Value::as_str).unwrap_or("");
            let lbl = seg
                .get("label")
                .and_then(Value::as_str)
                .unwrap_or("画板")
                .to_string();
            let dur_ms = seg.get("durationMs").and_then(Value::as_f64).unwrap_or(1000.0);
            let seg_frames = seg.get("frames").and_then(Value::as_u64).unwrap_or(1) as usize;

            if stype == "intro_hold" {
                if planned_keys.insert("intro".to_string()) {
                    key_tasks.push(("intro".to_string(), seg_idx, dur_ms, "片头画板".to_string()));
                }
            } else if stype == "hold" {
                let ts = seg.get("toSlide").and_then(Value::as_i64).unwrap_or(0);
                let tp = seg.get("toPage").and_then(Value::as_i64).unwrap_or(0);
                let k = format!("slide_{ts}_{tp}");
                if planned_keys.insert(k.clone()) {
                    key_tasks.push((k, seg_idx, dur_ms, lbl));
                }
            } else if matches!(stype, "stinger" | "same_sport" | "same_slide" | "intro_exit" | "entrance") {
                // Capture ALL DOM animations at TRUE NATIVE fps (no 30fps cap, no 25fps concat bug!)
                for fi in 0..seg_frames {
                    let t_ms = ((fi as f64) * step_ms * 1000.0).round() / 1000.0;
                    anim_tasks.push((anim_tasks.len(), seg_idx, fi, t_ms, lbl.clone()));
                }
            }
        }

        let enc_choice = probe_best_h264_encoder(ffmpeg_exe);
        let cpu_cnt = std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(4);
        let total_cap_work = key_tasks.len() + anim_tasks.len();
        let cpu_cap = if total_cap_work >= 120 {
            cpu_cnt.div_ceil(4).clamp(2, 4)
        } else if total_cap_work >= 20 {
            (cpu_cnt / 4).clamp(2, 3)
        } else {
            1
        };
        // Dynamic memory-aware cap: reserve >= 1.6 GB commit headroom so Edge NEVER hits 0xE0000008 OOM
        // (automatically scales from 4 workers on 16GB+ PCs down to 1-2 workers on tight 8GB school PCs!)
        let avail_mb = win_guard::available_memory_mb();
        let mem_cap = ((avail_mb.saturating_sub(1600)) / 550).clamp(1, 4) as usize;
        let desired_workers = cpu_cap.min(mem_cap).max(1);

        self.update_state(|s| {
            s.total_frames = total_frames;
            s.percent = 3;
            s.label = format!("正在启动 {desired_workers} 路并发真 {fps}fps 原画动效采集引擎…");
            s.elapsed_sec = (t_start.elapsed().as_secs_f64() * 10.0).round() / 10.0;
        });

        let mut workers = vec![primary];
        if desired_workers > 1 {
            let mut futs = Vec::new();
            for wi in 1..desired_workers {
                let b_exe = browser_exe.to_path_buf();
                let u = target_url.to_string();
                let pj = plan_json.to_string();
                let cflag = Arc::clone(&self.cancel_flag);
                futs.push(tokio::spawn(async move {
                    // Slight stagger prevents simultaneous cold-start commit spikes
                    tokio::time::sleep(Duration::from_millis(180 * (wi as u64))).await;
                    let mut w = HeadlessWorker::start(&b_exe, &u, true, &cflag).await?;
                    w.cdp
                        .eval_js(&format!("window.__exportApi.prepare({pj})"))
                        .await?;
                    Ok::<HeadlessWorker, String>(w)
                }));
            }
            for f in futs {
                match f.await.map_err(|e| e.to_string())? {
                    Ok(w) => workers.push(w),
                    Err(_) if !self.cancel_flag.load(Ordering::Relaxed) => {
                        // Graceful degradation: continue with the healthy workers already started
                    }
                    Err(e) => return Err(e),
                }
            }
        }

        let frames_dir = std::env::temp_dir().join(format!("sports_rust_frames_{}", unique_suffix()));
        fs::create_dir_all(&frames_dir).map_err(|e| e.to_string())?;
        register_temp_dir(&frames_dir);
        struct TempDirGuard(PathBuf);
        impl Drop for TempDirGuard {
            fn drop(&mut self) {
                let _ = fs::remove_dir_all(&self.0);
                unregister_temp_dir(&self.0);
            }
        }
        let _frames_guard = TempDirGuard(frames_dir.clone());

        let n_w = workers.len();
        let mut queue = VecDeque::new();
        for (ckey, sidx, seek_ms, label) in &key_tasks {
            queue.push_back(CapWork::Key {
                ckey: ckey.clone(),
                sidx: *sidx,
                seek_ms: *seek_ms,
                label: label.clone(),
            });
        }
        // Sequential 12-frame chunks keep each worker inside the same segment (minimal DOM swaps)
        for chunk in anim_tasks.chunks(12) {
            queue.push_back(CapWork::AnimBatch(chunk.to_vec()));
        }

        let work_queue = Arc::new(Mutex::new(queue));
        let key_files: Arc<Mutex<HashMap<String, PathBuf>>> = Arc::new(Mutex::new(HashMap::new()));
        let done_caps = Arc::new(AtomicUsize::new(0));
        let first_err: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));

        let mut cap_handles = Vec::with_capacity(n_w);
        for mut w in workers {
            let q = Arc::clone(&work_queue);
            let kf = Arc::clone(&key_files);
            let dc = Arc::clone(&done_caps);
            let fe = Arc::clone(&first_err);
            let mgr = Arc::clone(self);
            let fdir = frames_dir.clone();
            let cflag = Arc::clone(&self.cancel_flag);
            cap_handles.push(tokio::spawn(async move {
                let b64_engine = base64::engine::general_purpose::STANDARD;
                loop {
                    if cflag.load(Ordering::Relaxed) || fe.lock().map(|g| g.is_some()).unwrap_or(false) {
                        break;
                    }
                    let next_item = q.lock().ok().and_then(|mut g| g.pop_front());
                    let Some(item) = next_item else { break };

                    match item {
                        CapWork::Key { ckey, sidx, seek_ms, label } => {
                            if let Err(e) = w
                                .cdp
                                .eval_js(&format!("window.__exportApi.seekSegment({sidx}, {seek_ms})"))
                                .await
                            {
                                if let Ok(mut g) = fe.lock() { *g = Some(e); }
                                break;
                            }
                            let shot = match w
                                .cdp
                                .capture_screenshot(
                                    json!({ "format": "jpeg", "quality": 94, "optimizeForSpeed": true }),
                                )
                                .await
                            {
                                Ok(s) => s,
                                Err(e) => {
                                    if let Ok(mut g) = fe.lock() { *g = Some(e); }
                                    break;
                                }
                            };
                            let data_b64 = shot.get("data").and_then(Value::as_str).unwrap_or("");
                            let raw = match b64_engine.decode(data_b64) {
                                Ok(b) => b,
                                Err(e) => {
                                    if let Ok(mut g) = fe.lock() { *g = Some(e.to_string()); }
                                    break;
                                }
                            };
                            let img_path = fdir.join(format!("key_{ckey}.jpg"));
                            if let Err(e) = fs::write(&img_path, &raw) {
                                if let Ok(mut g) = fe.lock() { *g = Some(e.to_string()); }
                                break;
                            }
                            if let Ok(mut map) = kf.lock() {
                                map.insert(ckey, img_path);
                            }
                            let cur = dc.fetch_add(1, Ordering::Relaxed) + 1;
                            let pct = (3 + (cur * 62) / total_cap_work.max(1)).min(65) as u32;
                            let el = (t_start.elapsed().as_secs_f64() * 10.0).round() / 10.0;
                            mgr.update_state(|s| {
                                s.percent = pct;
                                s.label = format!("正在 {n_w} 路并发采集关键画板：{label}");
                                s.elapsed_sec = el;
                            });
                        }
                        CapWork::AnimBatch(batch) => {
                            for (tid, sidx, fi, t_ms, label) in batch {
                                if cflag.load(Ordering::Relaxed)
                                    || fe.lock().map(|g| g.is_some()).unwrap_or(false)
                                {
                                    break;
                                }
                                if let Err(e) = w
                                    .cdp
                                    .eval_js(&format!("window.__exportApi.seekSegment({sidx}, {t_ms})"))
                                    .await
                                {
                                    if let Ok(mut g) = fe.lock() { *g = Some(e); }
                                    break;
                                }
                                let shot = match w
                                    .cdp
                                    .capture_screenshot(
                                        json!({ "format": "jpeg", "quality": 94, "optimizeForSpeed": true }),
                                    )
                                    .await
                                {
                                    Ok(s) => s,
                                    Err(e) => {
                                        if let Ok(mut g) = fe.lock() { *g = Some(e); }
                                        break;
                                    }
                                };
                                let data_b64 = shot.get("data").and_then(Value::as_str).unwrap_or("");
                                let raw = match b64_engine.decode(data_b64) {
                                    Ok(b) => b,
                                    Err(e) => {
                                        if let Ok(mut g) = fe.lock() { *g = Some(e.to_string()); }
                                        break;
                                    }
                                };
                                // Direct per-segment sequential image2 naming guarantees exact 1:1 native fps
                                // (completely avoids FFmpeg concat demuxer's 25fps timebase quantization bug!)
                                let fname = format!("s{sidx:03}_{fi:06}.jpg");
                                if let Err(e) = fs::write(fdir.join(&fname), &raw) {
                                    if let Ok(mut g) = fe.lock() { *g = Some(e.to_string()); }
                                    break;
                                }
                                let cur = dc.fetch_add(1, Ordering::Relaxed) + 1;
                                if tid % 6 == 0 || cur >= total_cap_work {
                                    let pct = (3 + (cur * 62) / total_cap_work.max(1)).min(65) as u32;
                                    let el = (t_start.elapsed().as_secs_f64() * 10.0).round() / 10.0;
                                    let rframes = (total_frames * cur) / (total_cap_work.max(1) * 2);
                                    mgr.update_state(|s| {
                                        s.rendered_frames = rframes;
                                        s.percent = pct;
                                        s.label = format!("正在 {n_w} 路并发渲染真 {fps}fps 原画动效：{label}");
                                        s.elapsed_sec = el;
                                    });
                                }
                            }
                        }
                    }
                }
                // Gracefully close Edge via CDP Browser.close (0 WER crashes, 0 locked profiles!)
                w.shutdown().await;
            }));
        }

        for h in cap_handles {
            let _ = h.await;
        }
        if self.cancel_flag.load(Ordering::Relaxed) {
            return Err("已取消渲染".into());
        }
        if let Some(err) = first_err.lock().ok().and_then(|mut g| g.take()) {
            return Err(err);
        }

        let key_map = key_files.lock().map(|g| g.clone()).unwrap_or_default();
        let unique_captured = key_tasks.len() + anim_tasks.len();
        let skipped_frames = total_frames.saturating_sub(unique_captured);

        self.update_state(|s| {
            s.status = "muxing".into();
            s.percent = 68;
            s.label = format!("静态停留已跳过 {skipped_frames} 重复帧，正在多核并行编码真 {fps}fps 视频…");
            s.elapsed_sec = (t_start.elapsed().as_secs_f64() * 10.0).round() / 10.0;
        });

        let img_for_slide = |slide_idx: i64, page: i64| -> PathBuf {
            if slide_idx == -2 {
                if let Some(p) = key_map.get("intro") {
                    return p.clone();
                }
            }
            let k = format!("slide_{slide_idx}_{page}");
            key_map
                .get(&k)
                .cloned()
                .or_else(|| key_map.values().next().cloned())
                .unwrap_or_default()
        };

        #[derive(Clone)]
        enum ClipKind {
            Static { img: PathBuf, frames: usize, dur: f64 },
            Black { frames: usize, dur: f64 },
            OutroFade { img: PathBuf, frames: usize, dur: f64 },
            ImageSeq { pattern: PathBuf, frames: usize },
        }

        let mut clip_specs: Vec<(ClipKind, PathBuf)> = Vec::new();
        let mut seg_concat_refs: Vec<Vec<String>> = vec![Vec::new(); segments.len()];

        for (sidx, seg) in segments.iter().enumerate() {
            let stype = seg.get("type").and_then(Value::as_str).unwrap_or("");
            let seg_frames = seg.get("frames").and_then(Value::as_u64).unwrap_or(1) as usize;
            let dur_sec = (seg_frames as f64) / (fps as f64);
            let to_s = seg.get("toSlide").and_then(Value::as_i64).unwrap_or(0);
            let to_p = seg.get("toPage").and_then(Value::as_i64).unwrap_or(0);
            let from_s = seg.get("fromSlide").and_then(Value::as_i64).unwrap_or(0);
            let from_p = seg.get("fromPage").and_then(Value::as_i64).unwrap_or(0);

            match stype {
                "intro_hold" | "hold" => {
                    let src_img = if stype == "intro_hold" {
                        key_map.get("intro").cloned().unwrap_or_else(|| img_for_slide(to_s, to_p))
                    } else {
                        img_for_slide(to_s, to_p)
                    };
                    let full_secs = seg_frames / (fps as usize);
                    let rem_frames = seg_frames % (fps as usize);
                    if full_secs > 0 {
                        let c1 = frames_dir.join(format!("clip_s{sidx}_1s.mp4"));
                        let name = c1.file_name().unwrap_or_default().to_string_lossy().to_string();
                        clip_specs.push((ClipKind::Static { img: src_img.clone(), frames: fps as usize, dur: 1.0 }, c1));
                        for _ in 0..full_secs {
                            seg_concat_refs[sidx].push(name.clone());
                        }
                    }
                    if rem_frames > 0 {
                        let cr = frames_dir.join(format!("clip_s{sidx}_rem.mp4"));
                        let name = cr.file_name().unwrap_or_default().to_string_lossy().to_string();
                        clip_specs.push((ClipKind::Static { img: src_img, frames: rem_frames, dur: rem_frames as f64 / fps as f64 }, cr));
                        seg_concat_refs[sidx].push(name);
                    }
                }
                "outro_black" => {
                    let full_secs = seg_frames / (fps as usize);
                    let rem_frames = seg_frames % (fps as usize);
                    if full_secs > 0 {
                        let cb = frames_dir.join(format!("clip_s{sidx}_blk1s.mp4"));
                        let name = cb.file_name().unwrap_or_default().to_string_lossy().to_string();
                        clip_specs.push((ClipKind::Black { frames: fps as usize, dur: 1.0 }, cb));
                        for _ in 0..full_secs {
                            seg_concat_refs[sidx].push(name.clone());
                        }
                    }
                    if rem_frames > 0 {
                        let cbr = frames_dir.join(format!("clip_s{sidx}_blkrem.mp4"));
                        let name = cbr.file_name().unwrap_or_default().to_string_lossy().to_string();
                        clip_specs.push((ClipKind::Black { frames: rem_frames, dur: rem_frames as f64 / fps as f64 }, cbr));
                        seg_concat_refs[sidx].push(name);
                    }
                }
                "outro_fade" => {
                    let src_img = img_for_slide(from_s, from_p);
                    let cf = frames_dir.join(format!("clip_s{sidx}_fade.mp4"));
                    let name = cf.file_name().unwrap_or_default().to_string_lossy().to_string();
                    clip_specs.push((ClipKind::OutroFade { img: src_img, frames: seg_frames, dur: dur_sec }, cf));
                    seg_concat_refs[sidx].push(name);
                }
                "stinger" | "same_sport" | "same_slide" | "intro_exit" | "entrance" => {
                    let pattern = frames_dir.join(format!("s{sidx:03}_%06d.jpg"));
                    let canim = frames_dir.join(format!("clip_s{sidx}_{stype}.mp4"));
                    let name = canim.file_name().unwrap_or_default().to_string_lossy().to_string();
                    clip_specs.push((ClipKind::ImageSeq { pattern, frames: seg_frames }, canim));
                    seg_concat_refs[sidx].push(name);
                }
                _ => {
                    let t_img = img_for_slide(to_s, to_p);
                    let co = frames_dir.join(format!("clip_s{sidx}_other.mp4"));
                    let name = co.file_name().unwrap_or_default().to_string_lossy().to_string();
                    clip_specs.push((ClipKind::Static { img: t_img, frames: seg_frames, dur: dur_sec }, co));
                    seg_concat_refs[sidx].push(name);
                }
            }
        }

        let timescale = fps * 1000;
        let common_out_args: Vec<String> = vec![
            "-g", &fps.to_string(), "-keyint_min", &fps.to_string(), "-sc_threshold", "0",
            "-colorspace", "bt709", "-color_primaries", "bt709", "-color_trc", "bt709",
            "-video_track_timescale", &timescale.to_string(), "-r", &fps.to_string(),
        ]
        .into_iter()
        .map(String::from)
        .collect();

        let run_batch = |enc_args: Vec<String>| {
            let specs = clip_specs.clone();
            let ff_path = ffmpeg_exe.to_path_buf();
            let common = common_out_args.clone();
            let mgr = Arc::clone(self);
            let cflag = Arc::clone(&self.cancel_flag);
            async move {
                let enc_workers = (cpu_cnt / 2).clamp(2, 6);
                let sem = Arc::new(Semaphore::new(enc_workers));
                let done_clips = Arc::new(AtomicUsize::new(0));
                let total_clips = specs.len();
                let mut handles = Vec::with_capacity(total_clips);

                for (kind, out_clip) in specs {
                    let permit = sem.clone().acquire_owned().await.map_err(|e| e.to_string())?;
                    let ff = ff_path.clone();
                    let ea = enc_args.clone();
                    let ca = common.clone();
                    let dc = Arc::clone(&done_clips);
                    let m = Arc::clone(&mgr);
                    let cf = Arc::clone(&cflag);
                    handles.push(tokio::task::spawn_blocking(move || {
                        let _p = permit;
                        if cf.load(Ordering::Relaxed) {
                            return Err("已取消渲染".to_string());
                        }
                        let mut cmd = Command::new(&ff);
                        apply_no_window(&mut cmd);
                        cmd.args(["-y", "-hide_banner", "-loglevel", "error"]);
                        match kind {
                            ClipKind::ImageSeq { pattern, frames } => {
                                cmd.args(["-framerate", &fps.to_string(), "-start_number", "0", "-i"])
                                    .arg(&pattern)
                                    .args([
                                        "-vf",
                                        &format!("scale={WIDTH}:{HEIGHT}:in_range=full:out_range=tv:flags=fast_bilinear,format=yuv420p"),
                                        "-frames:v",
                                        &frames.to_string(),
                                    ]);
                            }
                            ClipKind::Static { img, frames, dur } => {
                                let pad = dur + 0.15;
                                cmd.args(["-loop", "1", "-framerate", &fps.to_string(), "-t", &format!("{pad:.4}"), "-i"])
                                    .arg(&img)
                                    .args([
                                        "-vf",
                                        &format!("scale={WIDTH}:{HEIGHT}:in_range=full:out_range=tv:flags=fast_bilinear,format=yuv420p,fps={fps}"),
                                        "-frames:v",
                                        &frames.to_string(),
                                    ]);
                            }
                            ClipKind::Black { frames, dur } => {
                                let pad = dur + 0.15;
                                cmd.args([
                                    "-f",
                                    "lavfi",
                                    "-i",
                                    &format!("color=c=black:s={WIDTH}x{HEIGHT}:r={fps}:d={pad:.4}"),
                                    "-vf",
                                    "format=yuv420p",
                                    "-frames:v",
                                    &frames.to_string(),
                                ]);
                            }
                            ClipKind::OutroFade { img, frames, dur } => {
                                let pad = dur + 0.15;
                                let fade_d = (dur - 0.08).max(0.2);
                                cmd.args(["-loop", "1", "-framerate", &fps.to_string(), "-t", &format!("{pad:.4}"), "-i"])
                                    .arg(&img)
                                    .args([
                                        "-vf",
                                        &format!("scale={WIDTH}:{HEIGHT}:in_range=full:out_range=tv:flags=fast_bilinear,fade=t=out:st=0:d={fade_d:.4},format=yuv420p,fps={fps}"),
                                        "-frames:v",
                                        &frames.to_string(),
                                    ]);
                            }
                        }
                        cmd.args(&ea)
                            .args(&ca)
                            .arg(&out_clip)
                            .stdout(Stdio::null())
                            .stderr(Stdio::piped());
                        let child = cmd.spawn().map_err(|e| e.to_string())?;
                        win_guard::assign_render_child(&child);
                        let out = child.wait_with_output().map_err(|e| e.to_string())?;
                        if !out.status.success() {
                            return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
                        }
                        let cur = dc.fetch_add(1, Ordering::Relaxed) + 1;
                        let pct = (68 + (cur * 26) / total_clips.max(1)).min(94) as u32;
                        let rframes = ((total_frames as f64) * (0.55 + 0.45 * cur as f64 / total_clips.max(1) as f64)) as usize;
                        let el = (t_start.elapsed().as_secs_f64() * 10.0).round() / 10.0;
                        m.update_state(|s| {
                            s.rendered_frames = rframes;
                            s.percent = pct;
                            s.label = format!("正在多核并行编码真 {fps}fps 片段 {cur}/{total_clips}…");
                            s.elapsed_sec = el;
                        });
                        Ok::<(), String>(())
                    }));
                }

                for h in handles {
                    h.await.map_err(|e| e.to_string())??;
                }
                Ok::<(), String>(())
            }
        };

        let mut used_label = enc_choice.label.clone();
        if let Err(e) = run_batch(enc_choice.args.clone()).await {
            if enc_choice.name != "libx264" && !self.cancel_flag.load(Ordering::Relaxed) {
                used_label = "Rust + FFmpeg 原生多核渲染引擎 (x264)".into();
                run_batch(x264_fallback_args()).await?;
            } else {
                return Err(e);
            }
        }

        // Lossless `-c copy` stitch (~0.08s)
        let final_clips: Vec<String> = seg_concat_refs.into_iter().flatten().collect();
        let master_list = frames_dir.join("master_clips.txt");
        let list_txt = final_clips
            .iter()
            .map(|c| format!("file '{c}'"))
            .collect::<Vec<_>>()
            .join("\n")
            + "\n";
        fs::write(&master_list, list_txt).map_err(|e| e.to_string())?;

        let ff_stitch = ffmpeg_exe.to_path_buf();
        let out_p = out_path.to_path_buf();
        let stitch_out = tokio::task::spawn_blocking(move || {
            let mut cmd = Command::new(&ff_stitch);
            apply_no_window(&mut cmd);
            cmd.args(["-y", "-hide_banner", "-loglevel", "error", "-f", "concat", "-safe", "0", "-i"])
                .arg(&master_list)
                .args(["-c", "copy", "-movflags", "+faststart"])
                .arg(&out_p)
                .output()
        })
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())?;

        if !stitch_out.status.success() || !out_path.is_file() {
            let err = String::from_utf8_lossy(&stitch_out.stderr).trim().to_string();
            return Err(format!("FFmpeg 封装拼接失败: {err}"));
        }

        let fsize = fs::metadata(out_path).map(|m| m.len()).unwrap_or(0);
        let dur_sec = ((total_frames as f64 / fps as f64) * 100.0).round() / 100.0;
        let size_mb = ((fsize as f64 / (1024.0 * 1024.0)) * 100.0).round() / 100.0;
        let rsec = (t_start.elapsed().as_secs_f64() * 10.0).round() / 10.0;

        Ok(json!({
            "path": out_path.to_string_lossy(),
            "filename": out_name,
            "width": WIDTH,
            "height": HEIGHT,
            "fps": fps,
            "frame_count": total_frames,
            "unique_frames": unique_captured,
            "skipped_frames": skipped_frames,
            "duration_sec": dur_sec,
            "file_size": fsize,
            "size_mb": size_mb,
            "render_sec": rsec,
            "encoder": format!("{used_label} ({n_w}路并发 · 跳过{skipped_frames}帧)"),
        }))
    }
}
