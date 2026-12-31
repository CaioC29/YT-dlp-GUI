//! Guarda as escolhas do usuário (pasta, formato, qualidade...) entre uma execução e outra.
//!
//! É o mesmo arquivo da 2.0.0, que era em Python, com os mesmos campos: dá para trocar de uma
//! versão para a outra sem perder nada.

use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::downloader::Mode;
use crate::folders::{app_data_dir, home_dir};

/// O `serde` transforma esta estrutura em JSON e vice-versa, usando os nomes dos campos.
/// O `default` preenche com o padrão o que faltar no arquivo.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub folder: PathBuf,
    pub mode: Mode,
    pub video_format: String,
    pub video_quality: String,
    pub audio_format: String,
    pub audio_quality: String,
    pub last_update_check: String, // dia da última atualização do yt-dlp (ex.: "2026-12-30")
    pub window: WindowSize,
}

/// O tamanho da janela na última vez que o app foi usado.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WindowSize {
    pub width: f32,
    pub height: Option<f32>, // None = acompanha o conteúdo
    pub maximized: bool,
}

impl Default for WindowSize {
    fn default() -> Self {
        Self { width: 600.0, height: None, maximized: false }
    }
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            folder: home_dir().join("Downloads").join("YT-dlp"),
            mode: Mode::Video,
            video_format: "MP4".into(),
            video_quality: "1080p".into(),
            audio_format: "MP3".into(),
            audio_quality: "Melhor disponível".into(),
            last_update_check: String::new(),
            window: WindowSize::default(),
        }
    }
}

impl Settings {
    pub fn load() -> Self {
        Self::load_from(&file())
    }

    pub fn save(&self) {
        self.save_to(&file());
    }

    /// O formato e a qualidade escolhidos, que são guardados à parte para vídeo e áudio.
    pub fn choices(&mut self) -> (&mut String, &mut String) {
        match self.mode {
            Mode::Video => (&mut self.video_format, &mut self.video_quality),
            Mode::Audio => (&mut self.audio_format, &mut self.audio_quality),
        }
    }

    fn load_from(file: &Path) -> Self {
        // Primeira execução ou arquivo corrompido: usa o padrão
        fs::read(file).ok().and_then(|bytes| serde_json::from_slice(&bytes).ok()).unwrap_or_default()
    }

    fn save_to(&self, file: &Path) {
        if let Ok(text) = serde_json::to_string_pretty(self) {
            let _ = fs::write(file, text); // sem permissão ou sem espaço: o app funciona igual
        }
    }
}

fn file() -> PathBuf {
    app_data_dir().join("settings.json")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::folders::TempDir;

    #[test]
    fn reads_what_version_2_saved() {
        let temp = TempDir::create(&std::env::temp_dir(), "teste-config-").unwrap();
        let file = temp.path().join("settings.json");
        assert_eq!(Settings::load_from(&file), Settings::default()); // ainda não existe

        fs::write(&file, r#"{ "folder": "D:\\Vídeos", "mode": "Áudio", "campo_antigo": 1 }"#).unwrap();
        let mut settings = Settings::load_from(&file);
        assert_eq!((settings.folder.to_str(), settings.mode), (Some("D:\\Vídeos"), Mode::Audio));
        assert_eq!(settings.video_quality, "1080p"); // faltava no arquivo

        settings.last_update_check = "2026-12-30".into();
        settings.window = WindowSize { width: 900.0, height: Some(800.0), maximized: true };
        settings.save_to(&file);
        assert_eq!(Settings::load_from(&file), settings);
        assert!(fs::read_to_string(&file).unwrap().contains(r#""mode": "Áudio""#)); // como na 2.0.0

        fs::write(&file, "{ quebrado").unwrap();
        assert_eq!(Settings::load_from(&file), Settings::default());
    }
}
