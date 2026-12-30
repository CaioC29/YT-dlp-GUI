//! Guarda as escolhas do usuário (pasta, formato, qualidade...) entre uma execução e outra.
//!
//! É o mesmo arquivo da 2.0.0, que era em Python, com os mesmos campos: dá para trocar de uma
//! versão para a outra sem perder nada.

use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::tools::{app_data_dir, home_dir};

/// O `serde` transforma esta estrutura em JSON e vice-versa, usando os nomes dos campos.
/// O `default` preenche com o padrão o que faltar no arquivo.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub folder: PathBuf,
    pub mode: String, // "Vídeo" ou "Áudio"
    pub video_format: String,
    pub video_quality: String,
    pub audio_format: String,
    pub audio_quality: String,
    pub last_update_check: String, // dia da última atualização do yt-dlp (ex.: "2026-12-30")
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            folder: home_dir().join("Downloads").join("YT-dlp"),
            mode: "Vídeo".into(),
            video_format: "MP4".into(),
            video_quality: "1080p".into(),
            audio_format: "MP3".into(),
            audio_quality: "Melhor disponível".into(),
            last_update_check: String::new(),
        }
    }
}

pub fn load() -> Settings {
    load_from(&file())
}

pub fn save(settings: &Settings) {
    save_to(&file(), settings);
}

fn file() -> PathBuf {
    app_data_dir().join("settings.json")
}

fn load_from(file: &Path) -> Settings {
    // Primeira execução ou arquivo corrompido: usa o padrão
    fs::read(file).ok().and_then(|bytes| serde_json::from_slice(&bytes).ok()).unwrap_or_default()
}

fn save_to(file: &Path, settings: &Settings) {
    if let Ok(text) = serde_json::to_string_pretty(settings) {
        let _ = fs::write(file, text); // sem permissão ou sem espaço: o app funciona igual
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::TempDir;

    #[test]
    fn reads_what_version_2_saved() {
        let temp = TempDir::create(&std::env::temp_dir(), "teste-config-").unwrap();
        let file = temp.path().join("settings.json");
        assert_eq!(load_from(&file), Settings::default()); // ainda não existe

        fs::write(&file, r#"{ "folder": "D:\\Vídeos", "mode": "Áudio", "campo_antigo": 1 }"#).unwrap();
        let mut settings = load_from(&file);
        assert_eq!((settings.folder.to_str(), settings.mode.as_str()), (Some("D:\\Vídeos"), "Áudio"));
        assert_eq!(settings.video_quality, "1080p"); // faltava no arquivo

        settings.last_update_check = "2026-12-30".into();
        save_to(&file, &settings);
        assert_eq!(load_from(&file), settings);

        fs::write(&file, "{ quebrado").unwrap();
        assert_eq!(load_from(&file), Settings::default());
    }
}
