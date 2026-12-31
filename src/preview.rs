//! A prévia do link: título, canal, duração e miniatura.

use std::time::Duration;

use image::DynamicImage;
use image::imageops::FilterType;
use serde_json::Value;
use slint::{Image, SharedPixelBuffer};

use crate::downloader::add_common_args;
use crate::net::http_get;
use crate::process::{Canceller, run_with_timeout};
use crate::tools::{Tools, ytdlp_command};
use crate::{Result, link, text};

#[derive(Clone, Copy, Default, PartialEq)]
pub enum LinkKind {
    #[default]
    Video,
    VideoInPlaylist, // a pessoa pode escolher entre o vídeo e a playlist inteira
    Playlist,
}

#[derive(Default)]
pub struct Preview {
    pub kind: LinkKind,
    pub title: String,
    pub subtitle: String,
    pub tag: String,
    pub image: Option<DynamicImage>, // no tamanho original
}

/// Pergunta ao yt-dlp o que há no link. Demora alguns segundos, então deve rodar em outra thread.
pub fn fetch(tools: &Tools, url: &str, canceller: &Canceller) -> Result<Preview> {
    let (mut command, _temp) = ytdlp_command(&tools.ytdlp)?;
    add_common_args(&mut command, tools);
    // player_skip=js: a prévia só precisa de título, capa e duração, então pulamos o "desafio" de
    // JavaScript do YouTube, o que deixa a prévia alguns segundos mais rápida
    command.args(["-J", "--flat-playlist", "--no-playlist", "--no-warnings"]).args([
        "--extractor-args",
        "youtube:player_skip=js",
        "--",
        &link::normalize(url),
    ]);

    let output = run_with_timeout(command, Duration::from_secs(90), canceller)
        .map_err(|error| format!("Não consegui iniciar o yt-dlp: {error}"))?
        .ok_or("Demorou demais para ler o link.")?;
    if !output.status.success() {
        let errors = String::from_utf8_lossy(&output.stderr);
        let last = errors.lines().rev().find_map(|line| line.strip_prefix("ERROR:"));
        return Err(text::friendly_error(last.unwrap_or("Erro desconhecido.")).into());
    }
    let info = serde_json::from_slice(&output.stdout)?;
    let image = thumbnail_url(&info).and_then(|url| {
        let bytes = http_get(url).ok()?.body_mut().read_to_vec().ok()?;
        image::load_from_memory(&bytes).ok()
    });
    Ok(Preview { image, ..describe(&info, link::has_playlist(url)) })
}

fn describe(info: &Value, in_playlist: bool) -> Preview {
    let text = |key: &str| info[key].as_str().filter(|text| !text.is_empty()).map(String::from);
    let channel = text("uploader").or_else(|| text("channel"));

    if info["_type"] == "playlist" {
        let count = info["playlist_count"].as_u64().or_else(|| Some(info["entries"].as_array()?.len() as u64));
        return Preview {
            kind: LinkKind::Playlist,
            title: text("title").unwrap_or_else(|| "Playlist".into()),
            subtitle: channel.unwrap_or_default(),
            tag: match count {
                Some(count) if count > 0 => format!("Playlist · {count} vídeos"),
                _ => "Playlist".into(),
            },
            image: None,
        };
    }

    let duration = info["duration"].as_f64().filter(|seconds| *seconds > 0.0).map(text::time);
    let tag = match (info["is_live"] == true, in_playlist) {
        (true, _) => "Ao vivo",
        (_, true) => "Vídeo de uma playlist",
        _ => "Vídeo",
    };
    Preview {
        kind: if in_playlist { LinkKind::VideoInPlaylist } else { LinkKind::Video },
        title: text("title").unwrap_or_else(|| "Sem título".into()),
        subtitle: [channel, duration].into_iter().flatten().collect::<Vec<_>>().join("  ·  "),
        tag: tag.into(),
        image: None,
    }
}

/// O endereço da miniatura. Numa playlist sem capa, usa a do primeiro vídeo que tiver.
fn thumbnail_url(info: &Value) -> Option<&str> {
    let list = |key: &str| info[key].as_array().into_iter().flatten();
    let largest = || {
        let images = list("thumbnails").filter(|image| image["url"].is_string());
        images.max_by_key(|image| (image["width"].as_i64(), image["preference"].as_i64()))?["url"].as_str()
    };
    info["thumbnail"].as_str().or_else(largest).or_else(|| list("entries").find_map(thumbnail_url))
}

/// Largura e altura da miniatura, em pontos da tela.
pub fn thumbnail_size(scale: f32) -> [u32; 2] {
    [128.0, 72.0].map(|size: f32| (size * scale).round() as u32)
}

/// Prepara a miniatura no tamanho exato em que ela aparece na tela, para ficar nítida, e
/// arredonda os cantos.
pub fn thumbnail(image: &DynamicImage, scale: f32) -> Image {
    let [width, height] = thumbnail_size(scale);
    let mut image = image.resize_to_fill(width, height, FilterType::Lanczos3).to_rgba8();
    let (width, height, radius) = (width as f32, height as f32, 10.0 * scale);
    for (x, y, pixel) in image.enumerate_pixels_mut() {
        let (x, y) = (x as f32 + 0.5, y as f32 + 0.5);
        // Distância até o centro da curva do canto mais próximo (0 fora dos cantos)
        let dx = (radius - x).max(x - (width - radius)).max(0.0);
        let dy = (radius - y).max(y - (height - radius)).max(0.0);
        pixel[3] = ((radius + 0.5 - dx.hypot(dy)).clamp(0.0, 1.0) * 255.0) as u8;
    }
    Image::from_rgba8(SharedPixelBuffer::clone_from_slice(image.as_raw(), image.width(), image.height()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn describes_videos_and_playlists() {
        let video = json!({"title": "Oi", "uploader": "", "channel": "Canal", "duration": 65});
        let preview = describe(&video, true);
        assert!(preview.kind == LinkKind::VideoInPlaylist);
        assert_eq!((preview.title.as_str(), preview.subtitle.as_str()), ("Oi", "Canal  ·  1:05"));

        let playlist = describe(&json!({"_type": "playlist", "title": "Lista", "entries": [{}, {}]}), true);
        assert!(playlist.kind == LinkKind::Playlist);
        assert_eq!(playlist.tag, "Playlist · 2 vídeos");
    }

    #[test]
    fn finds_the_playlist_thumbnail() {
        let own = json!({"thumbnails": [{"url": "p", "width": 10}, {"url": "g", "width": 90}, {"width": 999}], "entries": []});
        assert_eq!(thumbnail_url(&own), Some("g"));
        let from_video = json!({"thumbnails": [], "entries": [{"title": "a"}, {"thumbnail": "v"}]});
        assert_eq!(thumbnail_url(&from_video), Some("v"));
        assert_eq!(thumbnail_url(&json!({})), None);
    }
}
