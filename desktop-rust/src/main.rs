#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod fetchers;
mod mp4_muxer;
mod renderer;
mod server;
mod storage;
mod translations;

use std::fs;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;

use tao::dpi::LogicalSize;
use tao::event::{Event, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoop};
use tao::window::{Icon, WindowBuilder};
use wry::{WebContext, WebViewBuilder};

#[cfg(target_os = "linux")]
use tao::platform::unix::WindowExtUnix;
#[cfg(target_os = "linux")]
use wry::WebViewBuilderExtUnix;

const FAVICON_PNG: &[u8] = include_bytes!("../../web/favicon.png");

/// Suppress Windows modal crash/critical-error popups for this process and inherited children
/// (never wraps Explorer or WebView2 in a Job Object; headless Edge/FFmpeg use a dedicated
/// render-only Job Object inside `renderer.rs`).
#[cfg(target_os = "windows")]
fn suppress_os_error_dialogs() {
    const SEM_FAILCRITICALERRORS: u32 = 0x0001;
    const SEM_NOGPFAULTERRORBOX: u32 = 0x0002;
    const SEM_NOOPENFILEERRORBOX: u32 = 0x8000;
    extern "system" {
        fn SetErrorMode(mode: u32) -> u32;
    }
    unsafe {
        SetErrorMode(SEM_FAILCRITICALERRORS | SEM_NOGPFAULTERRORBOX | SEM_NOOPENFILEERRORBOX);
    }
}

#[cfg(not(target_os = "windows"))]
fn suppress_os_error_dialogs() {}

fn resolve_data_dir() -> PathBuf {
    let root = dirs::document_dir()
        .map(|d| d.join("CampusWeeklySports"))
        .or_else(|| dirs::home_dir().map(|h| h.join(".CampusWeeklySports")))
        .unwrap_or_else(|| PathBuf::from("CampusWeeklySports"));
    let _ = fs::create_dir_all(&root);
    root
}

fn load_window_icon() -> Option<Icon> {
    let img = image::load_from_memory(FAVICON_PNG).ok()?.into_rgba8();
    let (w, h) = img.dimensions();
    Icon::from_rgba(img.into_raw(), w, h).ok()
}

fn unique_download_path(suggested: &std::path::Path) -> PathBuf {
    let base_dir = dirs::download_dir().unwrap_or_else(resolve_data_dir);
    let _ = fs::create_dir_all(&base_dir);
    let fname = suggested
        .file_name()
        .and_then(|s| s.to_str())
        .filter(|s| !s.is_empty())
        .unwrap_or("sports_weekly_export.json");
    let first = base_dir.join(fname);
    if !first.exists() {
        return first;
    }
    let stem = first
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("export");
    let ext = first.extension().and_then(|s| s.to_str()).unwrap_or("");
    for i in 1..1000 {
        let cand_name = if ext.is_empty() {
            format!("{stem}_{i}")
        } else {
            format!("{stem}_{i}.{ext}")
        };
        let cand = base_dir.join(cand_name);
        if !cand.exists() {
            return cand;
        }
    }
    first
}

fn main() {
    suppress_os_error_dialogs();
    renderer::sweep_stale_temp_dirs();
    let headless_test = std::env::args().any(|a| a == "--headless-test");
    let base_dir = resolve_data_dir();
    let init_settings = storage::load_settings(&base_dir);
    let init_export_dir = init_settings
        .get("export_dir")
        .and_then(serde_json::Value::as_str)
        .unwrap_or("");

    let render_manager = Arc::new(renderer::RenderManager::new(
        base_dir.clone(),
        init_export_dir,
    ));
    let state = Arc::new(server::AppState {
        base_dir: base_dir.clone(),
        render_manager: Arc::clone(&render_manager),
    });

    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .expect("tokio runtime");

    let (port_tx, port_rx) = std::sync::mpsc::channel::<u16>();
    let srv_state = Arc::clone(&state);
    rt.spawn(async move {
        let router = server::build_router(srv_state);
        let addr: SocketAddr = ([127, 0, 0, 1], 0).into();
        let listener = tokio::net::TcpListener::bind(addr)
            .await
            .expect("bind loopback port");
        let local_port = listener.local_addr().expect("local addr").port();
        let _ = port_tx.send(local_port);
        let _ = axum::serve(listener, router).await;
    });

    let port = port_rx.recv().expect("server startup port");
    let server_base = format!("http://127.0.0.1:{port}");
    render_manager.set_server_url(server_base.clone());
    let url = format!("{server_base}/");

    if headless_test {
        println!("HEADLESS_PORT={port}");
        println!("HEADLESS_URL={url}");
        std::thread::sleep(std::time::Duration::from_secs(300));
        return;
    }

    let event_loop = EventLoop::new();
    let mut win_builder = WindowBuilder::new()
        .with_title("校园每周体育 · Campus Weekly Sports")
        .with_inner_size(LogicalSize::new(1400.0, 840.0))
        .with_min_inner_size(LogicalSize::new(1020.0, 660.0));
    if let Some(icon) = load_window_icon() {
        win_builder = win_builder.with_window_icon(Some(icon));
    }
    let window = win_builder
        .build(&event_loop)
        .expect("create desktop window");

    // Store WebView2 cache cleanly inside Documents/CampusWeeklySports/webview2 (zero clutter next to EXE!)
    let wv_data_dir = base_dir.join("webview2");
    let _ = fs::create_dir_all(&wv_data_dir);
    let mut web_ctx = WebContext::new(Some(wv_data_dir));

    let allowed_origin = format!("{server_base}/");
    let builder = WebViewBuilder::new_with_web_context(&mut web_ctx)
        .with_url(&url)
        .with_clipboard(true)
        .with_devtools(cfg!(debug_assertions))
        .with_navigation_handler(move |uri| {
            uri.starts_with(&allowed_origin)
                || uri.starts_with("blob:")
                || uri.starts_with("data:")
                || uri == "about:blank"
        })
        .with_new_window_req_handler(|_, _| wry::NewWindowResponse::Deny)
        .with_download_started_handler(|_uri, dest_path| {
            *dest_path = unique_download_path(dest_path);
            true
        });

    #[cfg(not(target_os = "linux"))]
    let _webview = builder.build(&window).expect("initialize WebView");
    #[cfg(target_os = "linux")]
    let _webview = builder
        .build_gtk(window.default_vbox().expect("gtk default vbox"))
        .expect("initialize WebKitGTK");

    let rm_close = Arc::clone(&render_manager);
    event_loop.run(move |event, _, control_flow| {
        *control_flow = ControlFlow::Wait;
        if let Event::WindowEvent {
            event: WindowEvent::CloseRequested,
            ..
        } = event
        {
            rm_close.cancel();
            renderer::terminate_render_children_and_cleanup();
            *control_flow = ControlFlow::Exit;
        }
    });
}
