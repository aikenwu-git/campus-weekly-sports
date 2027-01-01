"""Local JSON persistence for fetched sports data and user settings."""

from __future__ import annotations

import json
from pathlib import Path
from typing import Any, Dict, Optional


def data_file_path(base_dir: Path) -> Path:
    return base_dir / "output" / "sports_data.json"


def settings_file_path(base_dir: Path) -> Path:
    return base_dir / "settings.json"


def load_sports_data(base_dir: Path) -> Optional[Dict[str, Any]]:
    path = data_file_path(base_dir)
    if not path.exists():
        return None
    try:
        return json.loads(path.read_text(encoding="utf-8"))
    except Exception:
        return None


def save_sports_data(base_dir: Path, payload: Dict[str, Any]) -> Path:
    path = data_file_path(base_dir)
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(json.dumps(payload, ensure_ascii=False, indent=2), encoding="utf-8")
    return path


def load_settings(base_dir: Path) -> Dict[str, Any]:
    path = settings_file_path(base_dir)
    defaults: Dict[str, Any] = {
        "proxy_url": "",
        "program_title": "校园体育快讯 · SPORTS CENTER",
        "top_n": 10,
        "auto_interval": 8,
        "bg_mode": "broadcast",
        "export_dir": "",
        "auto_fetch_on_open": True,
    }
    if not path.exists():
        return defaults
    try:
        raw = json.loads(path.read_text(encoding="utf-8"))
        if isinstance(raw, dict):
            defaults.update(raw)
    except Exception:
        pass
    return defaults


def save_settings(base_dir: Path, cfg: Dict[str, Any]) -> None:
    path = settings_file_path(base_dir)
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(json.dumps(cfg, ensure_ascii=False, indent=2), encoding="utf-8")
