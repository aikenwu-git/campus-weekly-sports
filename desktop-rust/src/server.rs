use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, Path as AxumPath, State};
use axum::http::{header, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde_json::{json, Value};

use crate::fetchers::fetch_all_sports;
use crate::renderer::RenderManager;
use crate::storage::{load_settings, load_sports_data, save_settings, save_sports_data};

const INDEX_HTML: &[u8] = include_bytes!("../../web/index.html");
const FAVICON_PNG: &[u8] = include_bytes!("../../web/favicon.png");

const LOGO_EPL: &[u8] = include_bytes!("../../web/logos/epl.png");
const LOGO_F1: &[u8] = include_bytes!("../../web/logos/f1.png");
const LOGO_LOL: &[u8] = include_bytes!("../../web/logos/lol.png");
const LOGO_NBA: &[u8] = include_bytes!("../../web/logos/nba.png");
const LOGO_OLYMPICS: &[u8] = include_bytes!("../../web/logos/olympics.png");
const LOGO_UCL: &[u8] = include_bytes!("../../web/logos/ucl.png");
const LOGO_VAL: &[u8] = include_bytes!("../../web/logos/val.png");
const LOGO_WORLDCUP: &[u8] = include_bytes!("../../web/logos/worldcup.png");

const FONT_CHAKRA_600: &[u8] = include_bytes!("../../web/fonts/ChakraPetch-600.woff2");
const FONT_CHAKRA_700: &[u8] = include_bytes!("../../web/fonts/ChakraPetch-700.woff2");
const FONT_SMILEY: &[u8] = include_bytes!("../../web/fonts/SmileySans-Oblique.woff2");
const FONT_SHS_BOLD: &[u8] = include_bytes!("../../web/fonts/SourceHanSansCN-Bold.otf");
const FONT_SHS_REG: &[u8] = include_bytes!("../../web/fonts/SourceHanSansCN-Regular.otf");

pub struct AppState {
    pub base_dir: PathBuf,
    pub render_manager: Arc<RenderManager>,
}

pub fn build_router(state: Arc<AppState>) -> Router {
    Router::new()
        .route("/", get(serve_index))
        .route("/index.html", get(serve_index))
        .route("/stage", get(serve_index))
        .route("/favicon.png", get(serve_favicon))
        .route("/favicon.ico", get(serve_favicon))
        .route("/logos/{name}", get(serve_logo))
        .route("/fonts/{name}", get(serve_font))
        .route("/api/health", get(api_health))
        .route("/api/data", get(api_data))
        .route("/api/fetch", post(api_fetch))
        .route("/api/settings", post(api_settings))
        .route("/api/render/status", get(api_render_status))
        .route("/api/render/start", post(api_render_start))
        .route("/api/render/cancel", post(api_render_cancel))
        .route("/api/render/pick_folder", post(api_render_pick_folder))
        .route("/api/render/set_dir", post(api_render_set_dir))
        .route("/api/render/open_folder", post(api_render_open_folder))
        .route(
            "/api/render/upload/{job_id}",
            post(api_render_upload).layer(DefaultBodyLimit::max(512 * 1024 * 1024)),
        )
        .route("/api/heartbeat", post(api_ok))
        .route("/api/bye", post(api_ok))
        .with_state(state)
}

async fn serve_index() -> Response {
    (
        [
            (header::CONTENT_TYPE, "text/html; charset=utf-8"),
            (header::CACHE_CONTROL, "no-store, no-cache, must-revalidate"),
        ],
        INDEX_HTML,
    )
        .into_response()
}

async fn serve_favicon() -> Response {
    (
        [
            (header::CONTENT_TYPE, "image/png"),
            (header::CACHE_CONTROL, "public, max-age=86400"),
        ],
        FAVICON_PNG,
    )
        .into_response()
}

async fn serve_logo(AxumPath(name): AxumPath<String>) -> Response {
    let bytes: Option<&'static [u8]> = match name.as_str() {
        "epl.png" => Some(LOGO_EPL),
        "f1.png" => Some(LOGO_F1),
        "lol.png" => Some(LOGO_LOL),
        "nba.png" => Some(LOGO_NBA),
        "olympics.png" => Some(LOGO_OLYMPICS),
        "ucl.png" => Some(LOGO_UCL),
        "val.png" => Some(LOGO_VAL),
        "worldcup.png" => Some(LOGO_WORLDCUP),
        _ => None,
    };
    match bytes {
        Some(b) => (
            [
                (header::CONTENT_TYPE, "image/png"),
                (header::CACHE_CONTROL, "public, max-age=86400"),
            ],
            b,
        )
            .into_response(),
        None => (StatusCode::NOT_FOUND, "Logo not found").into_response(),
    }
}

async fn serve_font(AxumPath(name): AxumPath<String>) -> Response {
    let found: Option<(&'static str, &'static [u8])> = match name.as_str() {
        "ChakraPetch-600.woff2" => Some(("font/woff2", FONT_CHAKRA_600)),
        "ChakraPetch-700.woff2" => Some(("font/woff2", FONT_CHAKRA_700)),
        "SmileySans-Oblique.woff2" => Some(("font/woff2", FONT_SMILEY)),
        "SourceHanSansCN-Bold.otf" => Some(("font/otf", FONT_SHS_BOLD)),
        "SourceHanSansCN-Regular.otf" => Some(("font/otf", FONT_SHS_REG)),
        _ => None,
    };
    match found {
        Some((ctype, b)) => (
            [
                (header::CONTENT_TYPE, ctype),
                (header::CACHE_CONTROL, "public, max-age=86400"),
            ],
            b,
        )
            .into_response(),
        None => (StatusCode::NOT_FOUND, "Font not found").into_response(),
    }
}

async fn api_health() -> Json<Value> {
    Json(json!({ "ok": true, "engine": "rust-native", "version": env!("CARGO_PKG_VERSION") }))
}

async fn api_ok() -> Json<Value> {
    Json(json!({ "ok": true }))
}

async fn api_data(State(st): State<Arc<AppState>>) -> Json<Value> {
    let cached = load_sports_data(&st.base_dir);
    let settings = load_settings(&st.base_dir);
    Json(json!({
        "ok": true,
        "has_data": cached.is_some(),
        "data": cached,
        "settings": Value::Object(settings),
    }))
}

async fn api_fetch(State(st): State<Arc<AppState>>, Json(body): Json<Value>) -> Json<Value> {
    let days = body
        .get("days")
        .and_then(Value::as_i64)
        .unwrap_or(7)
        .clamp(1, 14);
    let settings = load_settings(&st.base_dir);
    let proxy_url = body
        .get("proxy_url")
        .and_then(Value::as_str)
        .or_else(|| settings.get("proxy_url").and_then(Value::as_str))
        .unwrap_or("")
        .trim()
        .to_string();

    let data = fetch_all_sports(days, &proxy_url).await;
    save_sports_data(&st.base_dir, &data);
    Json(json!({ "ok": true, "data": data }))
}

async fn api_settings(
    State(st): State<Arc<AppState>>,
    Json(body): Json<Value>,
) -> (StatusCode, Json<Value>) {
    if let Some(raw_proxy) = body.get("proxy_url").and_then(Value::as_str) {
        let p = raw_proxy.trim();
        if !p.is_empty() {
            let lower = p.to_lowercase();
            if !lower.starts_with("http://")
                && !lower.starts_with("https://")
                && !lower.starts_with("socks5://")
            {
                return (
                    StatusCode::BAD_REQUEST,
                    Json(json!({ "ok": false, "message": "代理地址须以 http://、https:// 或 socks5:// 开头" })),
                );
            }
            if let Err(err) = reqwest::Proxy::all(p) {
                return (
                    StatusCode::BAD_REQUEST,
                    Json(json!({ "ok": false, "message": format!("代理格式错误：{err}") })),
                );
            }
        }
    }
    let mut settings = load_settings(&st.base_dir);
    if let Some(obj) = body.as_object() {
        for key in [
            "proxy_url",
            "program_title",
            "top_n",
            "auto_interval",
            "bg_mode",
            "export_dir",
            "auto_fetch_on_open",
        ] {
            if let Some(v) = obj.get(key) {
                settings.insert(key.to_string(), v.clone());
            }
        }
        if let Some(raw_dir) = obj.get("export_dir").and_then(Value::as_str) {
            let _ = st.render_manager.set_exports_dir(raw_dir);
        }
    }
    save_settings(&st.base_dir, &settings);
    (StatusCode::OK, Json(json!({ "ok": true, "settings": Value::Object(settings) })))
}

async fn api_render_status(State(st): State<Arc<AppState>>) -> Json<Value> {
    let mut status = st.render_manager.get_status();
    if let Some(obj) = status.as_object_mut() {
        obj.insert("ok".into(), json!(true));
    }
    Json(status)
}

async fn api_render_start(
    State(st): State<Arc<AppState>>,
    Json(body): Json<Value>,
) -> (StatusCode, Json<Value>) {
    if let Some(raw_dir) = body.get("export_dir").and_then(Value::as_str) {
        let trimmed = raw_dir.trim();
        match st.render_manager.set_exports_dir(trimmed) {
            Ok(new_dir) => {
                let mut settings = load_settings(&st.base_dir);
                settings.insert(
                    "export_dir".into(),
                    json!(if trimmed.is_empty() {
                        String::new()
                    } else {
                        new_dir.to_string_lossy().to_string()
                    }),
                );
                save_settings(&st.base_dir, &settings);
            }
            Err(err) => {
                return (
                    StatusCode::BAD_REQUEST,
                    Json(json!({ "ok": false, "message": format!("导出目录无效或无写入权限：{err}") })),
                );
            }
        }
    }

    let slide_ids: Vec<String> = body
        .get("slide_ids")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(Value::as_str)
                .map(String::from)
                .collect()
        })
        .unwrap_or_default();
    let fps = body.get("fps").and_then(Value::as_u64).unwrap_or(50) as u32;
    let hold_sec = body.get("hold_sec").and_then(Value::as_f64).unwrap_or(8.0);
    let bg_mode = body
        .get("bg_mode")
        .and_then(Value::as_str)
        .unwrap_or("broadcast")
        .to_string();
    let include_opening = body
        .get("include_opening_stinger")
        .and_then(Value::as_bool)
        .unwrap_or(true);

    let res = st
        .render_manager
        .start_export(slide_ids, fps, hold_sec, bg_mode, include_opening);
    let code = if res.get("ok").and_then(Value::as_bool) == Some(true) {
        StatusCode::OK
    } else {
        StatusCode::BAD_REQUEST
    };
    (code, Json(res))
}

async fn api_render_cancel(State(st): State<Arc<AppState>>) -> Json<Value> {
    st.render_manager.cancel();
    Json(json!({ "ok": true }))
}

async fn api_render_pick_folder(State(st): State<Arc<AppState>>) -> (StatusCode, Json<Value>) {
    let init_dir = st.render_manager.exports_dir();
    let picked = tokio::task::spawn_blocking(move || {
        let mut dlg = rfd::FileDialog::new().set_title("选择 1080p 视频导出目录");
        if init_dir.is_dir() {
            dlg = dlg.set_directory(&init_dir);
        }
        dlg.pick_folder()
    })
    .await
    .ok()
    .flatten();

    let Some(chosen) = picked else {
        let mut status = st.render_manager.get_status();
        if let Some(obj) = status.as_object_mut() {
            obj.insert("ok".into(), json!(true));
            obj.insert("cancelled".into(), json!(true));
        }
        return (StatusCode::OK, Json(status));
    };

    let chosen_str = chosen.to_string_lossy().to_string();
    match st.render_manager.set_exports_dir(&chosen_str) {
        Ok(new_dir) => {
            let mut settings = load_settings(&st.base_dir);
            settings.insert("export_dir".into(), json!(new_dir.to_string_lossy()));
            save_settings(&st.base_dir, &settings);
            let mut status = st.render_manager.get_status();
            if let Some(obj) = status.as_object_mut() {
                obj.insert("ok".into(), json!(true));
                obj.insert("cancelled".into(), json!(false));
            }
            (StatusCode::OK, Json(status))
        }
        Err(err) => (
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "message": format!("无法使用所选目录：{err}") })),
        ),
    }
}

async fn api_render_set_dir(
    State(st): State<Arc<AppState>>,
    Json(body): Json<Value>,
) -> (StatusCode, Json<Value>) {
    let raw = body
        .get("export_dir")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim();
    match st.render_manager.set_exports_dir(raw) {
        Ok(new_dir) => {
            let mut settings = load_settings(&st.base_dir);
            settings.insert(
                "export_dir".into(),
                json!(if raw.is_empty() {
                    String::new()
                } else {
                    new_dir.to_string_lossy().to_string()
                }),
            );
            save_settings(&st.base_dir, &settings);
            let mut status = st.render_manager.get_status();
            if let Some(obj) = status.as_object_mut() {
                obj.insert("ok".into(), json!(true));
            }
            (StatusCode::OK, Json(status))
        }
        Err(err) => (
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "message": format!("目录无效或无写入权限：{err}") })),
        ),
    }
}

async fn api_render_open_folder(
    State(st): State<Arc<AppState>>,
    Json(body): Json<Value>,
) -> (StatusCode, Json<Value>) {
    let target_file = body
        .get("filename")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim();
    let exports_dir = st.render_manager.exports_dir();
    let _ = fs::create_dir_all(&exports_dir);
    let safe_path = if !target_file.is_empty() {
        PathBuf::from(target_file)
            .file_name()
            .map(|f| exports_dir.join(f))
            .filter(|p| p.is_file())
    } else {
        None
    };

    let open_res = {
        #[cfg(target_os = "windows")]
        {
            if let Some(sp) = safe_path {
                Command::new("explorer")
                    .arg(format!("/select,{}", sp.display()))
                    .spawn()
            } else {
                Command::new("explorer").arg(&exports_dir).spawn()
            }
        }
        #[cfg(target_os = "macos")]
        {
            if let Some(sp) = safe_path {
                Command::new("open").arg("-R").arg(&sp).spawn()
            } else {
                Command::new("open").arg(&exports_dir).spawn()
            }
        }
        #[cfg(all(unix, not(target_os = "macos")))]
        {
            let _ = safe_path;
            Command::new("xdg-open").arg(&exports_dir).spawn()
        }
    };

    match open_res {
        Ok(_) => (
            StatusCode::OK,
            Json(json!({ "ok": true, "exports_dir": exports_dir.to_string_lossy() })),
        ),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "ok": false, "message": e.to_string() })),
        ),
    }
}

async fn api_render_upload(
    State(st): State<Arc<AppState>>,
    AxumPath(job_id): AxumPath<String>,
    body: Bytes,
) -> (StatusCode, Json<Value>) {
    if body.is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "message": "Empty upload" })),
        );
    }
    let accepted = st.render_manager.receive_upload(&job_id, body.to_vec());
    if accepted {
        (StatusCode::OK, Json(json!({ "ok": true })))
    } else {
        (StatusCode::NOT_FOUND, Json(json!({ "ok": false })))
    }
}
