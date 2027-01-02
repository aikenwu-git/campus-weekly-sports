use std::fs;
use std::path::{Path, PathBuf};

use serde_json::{json, Map, Value};

fn atomic_write(path: &Path, text: &str) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let tmp = path.with_extension("tmp");
    fs::write(&tmp, text.as_bytes())?;
    if fs::rename(&tmp, path).is_err() {
        fs::write(path, text.as_bytes())?;
        let _ = fs::remove_file(&tmp);
    }
    Ok(())
}

pub fn data_file_path(base_dir: &Path) -> PathBuf {
    base_dir.join("output").join("sports_data.json")
}

pub fn settings_file_path(base_dir: &Path) -> PathBuf {
    base_dir.join("settings.json")
}

pub fn load_sports_data(base_dir: &Path) -> Option<Value> {
    let text = fs::read_to_string(data_file_path(base_dir)).ok()?;
    serde_json::from_str::<Value>(&text).ok()
}

pub fn save_sports_data(base_dir: &Path, payload: &Value) {
    if let Ok(text) = serde_json::to_string_pretty(payload) {
        let _ = atomic_write(&data_file_path(base_dir), &text);
    }
}

pub fn default_settings() -> Map<String, Value> {
    let mut map = Map::new();
    map.insert("proxy_url".into(), json!(""));
    map.insert("program_title".into(), json!("校园体育快讯 · SPORTS CENTER"));
    map.insert("top_n".into(), json!(10));
    map.insert("auto_interval".into(), json!(8));
    map.insert("bg_mode".into(), json!("broadcast"));
    map.insert("export_dir".into(), json!(""));
    map.insert("auto_fetch_on_open".into(), json!(true));
    map
}

pub fn load_settings(base_dir: &Path) -> Map<String, Value> {
    let mut defaults = default_settings();
    if let Ok(text) = fs::read_to_string(settings_file_path(base_dir)) {
        if let Ok(Value::Object(obj)) = serde_json::from_str::<Value>(&text) {
            for (k, v) in obj {
                defaults.insert(k, v);
            }
        }
    }
    defaults
}

pub fn save_settings(base_dir: &Path, cfg: &Map<String, Value>) {
    if let Ok(text) = serde_json::to_string_pretty(&Value::Object(cfg.clone())) {
        let _ = atomic_write(&settings_file_path(base_dir), &text);
    }
}
