"""Guarda as escolhas do usuário (pasta, formato, qualidade...) entre uma execução e outra."""

import json
from pathlib import Path

from tools import app_data_dir

DEFAULTS = {
    "folder": str(Path.home() / "Downloads" / "YT-dlp"),
    "mode": "Vídeo",
    "video_format": "MP4",
    "video_quality": "1080p",
    "audio_format": "MP3",
    "audio_quality": "Melhor disponível",
    "last_update_check": "",
}


def _file() -> Path:
    return app_data_dir() / "settings.json"


def load() -> dict:
    data = dict(DEFAULTS)
    try:
        saved = json.loads(_file().read_text(encoding="utf-8"))
        data.update({key: value for key, value in saved.items() if key in DEFAULTS})
    except (OSError, ValueError):
        pass  # primeira execução ou arquivo corrompido: usa o padrão
    return data


def save(data: dict) -> None:
    try:
        _file().write_text(json.dumps(data, indent=2, ensure_ascii=False), encoding="utf-8")
    except OSError:
        pass
