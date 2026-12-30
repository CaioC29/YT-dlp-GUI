//! Conversa com o yt-dlp: prévia, comando, progresso e cancelamento (equivale ao downloader.py).
//!
//! Ficou de fora do protótipo: baixar playlists.

use std::fs;
use std::io::{BufRead, BufReader, ErrorKind, Read};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;

use serde::Deserialize;
use serde_json::Value;

use crate::tools::{TempDir, Tools, private_temp, quiet_command, use_temp};

#[derive(Clone)]
pub struct Request {
    pub url: String,
    pub audio: bool,
    pub format: String,  // "MP4", "MP3"...
    pub quality: String, // o texto que aparece no menu
    pub folder: PathBuf,
}

/// O que o download conta para a tela.
///
/// No Python são pares ("progress", dados). Aqui o compilador confere se a tela trata
/// todos os casos: se um dia entrar um evento novo, o app não compila até ser tratado.
pub enum Event {
    Progress(Progress),
    Stage(&'static str),
    Finished(Outcome),
}

pub enum Outcome {
    Saved(PathBuf),
    Cancelled,
    Failed(String),
}

pub struct Progress {
    pub fraction: Option<f64>,
    pub speed: Option<f64>, // bytes por segundo
    pub eta: Option<f64>,   // segundos
    pub title: String,
}

pub struct Preview {
    pub title: String,
    pub subtitle: String,
    pub tag: String,
    pub thumbnail_url: Option<String>,
}

// ---------------------------------------------------------------------------
// Links e erros
// ---------------------------------------------------------------------------
pub fn normalize_url(text: &str) -> String {
    let text = text.trim();
    if text.is_empty() || text.contains("://") { text.to_string() } else { format!("https://{text}") }
}

fn host_of(url: &str) -> String {
    let url = normalize_url(url);
    let rest = url.split_once("://").map_or("", |(_, rest)| rest);
    rest.split(['/', '?', '#']).next().unwrap_or("").to_lowercase()
}

pub fn looks_like_url(text: &str) -> bool {
    let text = text.trim();
    !text.contains(' ') && host_of(text).contains('.')
}

pub fn is_playlist_only(url: &str) -> bool {
    let query = url.split_once('?').map_or("", |(_, query)| query);
    let has = |name: &str| query.split('&').any(|part| part.starts_with(name));
    has("list=") && !has("v=")
}

fn is_youtube(url: &str) -> bool {
    let host = host_of(url);
    host == "youtu.be" || host == "youtube.com" || host.ends_with(".youtube.com")
}

/// Traduz os erros mais comuns do yt-dlp para algo que qualquer pessoa entenda.
fn friendly_error(message: &str) -> String {
    let checks: &[(&[&str], &str)] = &[
        (&["unsupported url"], "Este link não é suportado."),
        (&["is not a valid url"], "Isso não parece ser um link válido."),
        (&["private video"], "Este vídeo é privado."),
        (&["confirm your age", "age-restricted"], "Este vídeo tem restrição de idade e exige login."),
        (&["sign in to confirm", "not a bot"], "O YouTube pediu uma verificação anti-robô. Tente de novo mais tarde."),
        (&["members-only", "join this channel"], "Este vídeo é exclusivo para membros do canal."),
        (&["premieres in", "live event will begin"], "Esta transmissão ainda não começou."),
        (&["requested format is not available"], "Este formato ou qualidade não está disponível para este vídeo."),
        (&["video unavailable", "video is unavailable", "is not available", "has been removed"], "Este vídeo não está disponível."),
        (&["http error 404"], "Não encontrei nada neste link."),
        (&["getaddrinfo", "timed out", "urlopen error", "connection", "network is unreachable"], "Não consegui me conectar. Verifique sua internet."),
        (&["no space left"], "Não há espaço suficiente no disco."),
        (&["permission denied"], "Sem permissão para salvar na pasta escolhida."),
    ];
    let lower = message.to_lowercase();
    for (needles, text) in checks {
        if needles.iter().any(|needle| lower.contains(needle)) {
            return text.to_string();
        }
    }
    shorten(message.trim(), 220)
}

pub fn shorten(text: &str, limit: usize) -> String {
    // Em Rust, cortar um texto por posição conta bytes, e "é" ocupa 2. Por isso o chars()
    if text.chars().count() <= limit {
        return text.to_string();
    }
    text.chars().take(limit - 1).chain(['…']).collect()
}

// ---------------------------------------------------------------------------
// Comando
// ---------------------------------------------------------------------------
fn base_args(tools: &Tools) -> Vec<String> {
    vec![
        "--js-runtimes".into(),
        format!("deno:{}", tools.deno.display()),
        "--ffmpeg-location".into(),
        tools.ffmpeg_dir.display().to_string(),
        "--color".into(),
        "never".into(),
        "-4".into(), // só IPv4: veja o motivo em _base_command, no downloader.py
        "--encoding".into(),
        "utf-8".into(),
    ]
}

fn format_args(r: &Request) -> Vec<String> {
    let format = r.format.to_lowercase();
    if r.audio {
        let quality = match r.quality.as_str() {
            "320 kbps" => "320K",
            "192 kbps" => "192K",
            "128 kbps" => "128K",
            _ => "0",
        };
        let mut args = vec!["-f", "ba/b", "-x", "--audio-format", &format, "--audio-quality", quality];
        if format != "wav" {
            args.extend(["--embed-thumbnail", "--embed-metadata"]); // WAV não guarda capa
        }
        return args.into_iter().map(String::from).collect();
    }

    // "1080p" -> "res:1080"; "Melhor disponível" -> "res"
    let res = match r.quality.split_once('p').and_then(|(number, _)| number.parse::<u32>().ok()) {
        Some(height) => format!("res:{height}"),
        None => "res".to_string(),
    };
    let fast = if is_youtube(&r.url) { "acodec:aac,proto:m3u8," } else { "" };
    let (sort, merge, remux) = match format.as_str() {
        "mov" => (format!("vcodec:h264,{res},fps,{fast}acodec:aac"), "mov", true),
        "webm" => (format!("{res},fps,ext:webm:webm"), "webm/mkv", false),
        _ => (format!("{res},fps,vcodec:h264,{fast}ext:mp4:m4a"), "mp4", true),
    };
    let mut args = vec!["-S".to_string(), sort, "--merge-output-format".into(), merge.into()];
    if remux {
        args.extend(["--remux-video".into(), merge.into()]);
    }
    args.push("--embed-metadata".into());
    args
}

pub fn build_args(tools: &Tools, r: &Request, temp: &Path) -> Vec<String> {
    let mut args = base_args(tools);
    args.extend(format_args(r));
    let temp = temp.display().to_string();
    let url = normalize_url(&r.url);
    args.extend(
        [
            "--no-playlist",
            "-P", &temp,
            "-o", "%(title)s.%(ext)s",
            "-N", "4",
            "--newline", "--progress", "--no-simulate",
            "--progress-template",
            "download:@@P %(progress.{status,downloaded_bytes,total_bytes,total_bytes_estimate,speed,eta})j\t%(info.{playlist_index,n_entries,title})j",
            "--progress-template", "postprocess:@@S %(progress.{status,postprocessor})j",
            "--print", "after_move:@@F %(filepath)j",
            "--", &url,
        ]
        .map(String::from),
    );
    args
}

// ---------------------------------------------------------------------------
// Prévia
// ---------------------------------------------------------------------------
pub fn format_time(seconds: f64) -> String {
    let total = seconds as u64;
    let (h, m, s) = (total / 3600, total % 3600 / 60, total % 60);
    if h > 0 { format!("{h}:{m:02}:{s:02}") } else { format!("{m}:{s:02}") }
}

pub fn fetch_preview(tools: &Tools, url: &str) -> Result<Preview, String> {
    let temp = private_temp().map_err(|e| e.to_string())?;
    let mut command = quiet_command(&tools.ytdlp);
    command
        .args(base_args(tools))
        .args(["-J", "--flat-playlist", "--no-playlist", "--no-warnings"])
        .args(["--extractor-args", "youtube:player_skip=js", "--", &normalize_url(url)])
        .stdin(Stdio::null());
    use_temp(&mut command, &temp);

    let output = command.output().map_err(|e| format!("Não consegui iniciar o yt-dlp: {e}"))?;
    if !output.status.success() {
        let text = String::from_utf8_lossy(&output.stderr);
        let error = text.lines().rev().find_map(|line| line.strip_prefix("ERROR:"));
        return Err(friendly_error(error.unwrap_or("Erro desconhecido.")));
    }
    let info: Value = serde_json::from_slice(&output.stdout).map_err(|e| e.to_string())?;
    let text = |key: &str| info[key].as_str().filter(|t| !t.is_empty()).map(String::from);

    let channel = text("uploader").or_else(|| text("channel"));
    let duration = info["duration"].as_f64().map(format_time);
    let subtitle: Vec<String> = [channel, duration].into_iter().flatten().collect();
    let tag = if info["_type"] == "playlist" { "Playlist (fora do protótipo)" } else { "Vídeo" };
    Ok(Preview {
        title: text("title").unwrap_or_else(|| "Sem título".into()),
        subtitle: subtitle.join("  ·  "),
        tag: tag.into(),
        thumbnail_url: text("thumbnail"),
    })
}

pub fn fetch_image(url: &str) -> Option<image::DynamicImage> {
    let bytes = ureq::get(url).call().ok()?.body_mut().read_to_vec().ok()?;
    image::load_from_memory(&bytes).ok()
}

// ---------------------------------------------------------------------------
// Download
// ---------------------------------------------------------------------------
#[derive(Deserialize)]
struct ProgressLine {
    status: Option<String>,
    downloaded_bytes: Option<f64>,
    total_bytes: Option<f64>,
    total_bytes_estimate: Option<f64>,
    speed: Option<f64>,
    eta: Option<f64>,
}

/// Lê uma linha @@P: '{dados do download}<Tab>{dados do vídeo}'.
fn parse_progress(text: &str) -> Option<Progress> {
    let (download, video) = text.split_once('\t')?;
    let p: ProgressLine = serde_json::from_str(download).ok()?;
    let video: Value = serde_json::from_str(video).ok()?;
    let total = p.total_bytes.or(p.total_bytes_estimate).filter(|total| *total > 0.0);
    let fraction = match (p.status.as_deref(), p.downloaded_bytes, total) {
        (Some("finished"), _, _) => Some(1.0),
        (_, Some(done), Some(total)) => Some((done / total).min(1.0)),
        _ => None,
    };
    Some(Progress { fraction, speed: p.speed, eta: p.eta, title: video["title"].as_str().unwrap_or("").into() })
}

fn stage_name(postprocessor: &str) -> &'static str {
    match postprocessor.trim_start_matches("FFmpeg") {
        "Merger" => "Juntando vídeo e áudio…",
        "ExtractAudio" => "Convertendo o áudio…",
        "VideoRemuxer" => "Convertendo o vídeo…",
        "EmbedThumbnail" => "Adicionando a capa…",
        "Metadata" => "Salvando as informações…",
        _ => "Finalizando…",
    }
}

/// Leva o arquivo pronto da pasta temporária para a escolhida, substituindo o antigo.
fn move_to_folder(source: &Path, folder: &Path) -> std::io::Result<PathBuf> {
    let name = source.file_name().ok_or(ErrorKind::InvalidInput)?;
    let mut target = folder.join(name);
    if fs::rename(source, &target).is_ok() {
        return Ok(target);
    }
    // O arquivo antigo está aberto em outro programa: salva como "Título (1).mp4"
    let stem = source.file_stem().unwrap_or_default().to_string_lossy();
    let extension = source.extension().unwrap_or_default().to_string_lossy();
    let mut number = 1;
    while target.exists() {
        target = folder.join(format!("{stem} ({number}).{extension}"));
        number += 1;
    }
    fs::rename(source, &target)?;
    Ok(target)
}

/// Permite cancelar um download a partir da tela. Os clones controlam o mesmo download.
#[derive(Clone, Default)]
pub struct Canceller {
    cancelled: Arc<AtomicBool>,
    pid: Arc<Mutex<Option<u32>>>,
}

impl Canceller {
    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::SeqCst);
        self.kill();
    }

    fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::SeqCst)
    }

    /// Encerra o yt-dlp e o que ele tiver aberto (ffmpeg, Deno).
    fn kill(&self) {
        let Some(pid) = *self.pid.lock().unwrap() else { return };
        let pid = pid.to_string();
        let mut command = if cfg!(windows) {
            let mut command = quiet_command("taskkill");
            command.args(["/T", "/F", "/PID", &pid]);
            command
        } else {
            let mut command = quiet_command("kill");
            command.args(["-TERM", "--", &format!("-{pid}")]);
            command
        };
        let _ = command.stdout(Stdio::null()).stderr(Stdio::null()).status();
    }
}

/// Faz o download inteiro. Demora, então deve rodar em outra thread.
pub fn download(tools: &Tools, r: &Request, canceller: &Canceller, on_event: impl Fn(Event)) {
    let outcome = run(tools, r, canceller, &on_event).unwrap_or_else(Outcome::Failed);
    on_event(Event::Finished(outcome));
}

fn run(tools: &Tools, r: &Request, canceller: &Canceller, on_event: &impl Fn(Event)) -> Result<Outcome, String> {
    // As duas pastas se apagam sozinhas no fim desta função (veja TempDir)
    let temp = TempDir::create(&r.folder, ".yt-dlp-gui-").map_err(|error| match error.kind() {
        ErrorKind::PermissionDenied => "Sem permissão para salvar na pasta escolhida.",
        _ => "Não consegui usar a pasta escolhida. Ela ainda existe?",
    })?;
    temp.hide();
    let private = private_temp().map_err(|e| e.to_string())?;

    let mut command = quiet_command(&tools.ytdlp);
    command
        .args(build_args(tools, r, temp.path()))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    use_temp(&mut command, &private);
    let mut child = command.spawn().map_err(|e| format!("Não consegui iniciar o yt-dlp: {e}"))?;
    *canceller.pid.lock().unwrap() = Some(child.id());
    if canceller.is_cancelled() {
        canceller.kill(); // cancelou antes de o yt-dlp abrir
    }

    // Os erros chegam por outro canal (stderr), lido em paralelo para nenhum dos dois travar
    let mut stderr = child.stderr.take().expect("stderr foi pedido acima");
    let errors = thread::spawn(move || {
        let mut bytes = Vec::new();
        let _ = stderr.read_to_end(&mut bytes);
        String::from_utf8_lossy(&bytes).into_owned()
    });

    let mut saved = None;
    let stdout = child.stdout.take().expect("stdout foi pedido acima");
    for line in BufReader::new(stdout).split(b'\n') {
        let Ok(line) = line else { break };
        let line = String::from_utf8_lossy(&line);
        let line = line.trim_end();
        if let Some(text) = line.strip_prefix("@@P ") {
            if let Some(progress) = parse_progress(text) {
                on_event(Event::Progress(progress));
            }
        } else if let Some(text) = line.strip_prefix("@@S ") {
            let stage: Value = serde_json::from_str(text).unwrap_or_default();
            if stage["status"] == "started" {
                on_event(Event::Stage(stage_name(stage["postprocessor"].as_str().unwrap_or(""))));
            }
        } else if let Some(text) = line.strip_prefix("@@F ") {
            let source: PathBuf = serde_json::from_str(text).map_err(|e| e.to_string())?;
            saved = Some(
                move_to_folder(&source, &r.folder)
                    .map_err(|_| "Não consegui salvar o arquivo na pasta escolhida.")?,
            );
        }
    }

    let _ = child.wait();
    *canceller.pid.lock().unwrap() = None;
    let errors = errors.join().unwrap_or_default();

    // Se o arquivo ficou pronto antes de o cancelamento chegar, vale como concluído
    if let Some(path) = saved {
        return Ok(Outcome::Saved(path));
    }
    if canceller.is_cancelled() {
        return Ok(Outcome::Cancelled);
    }
    let last = errors.lines().rev().find_map(|line| line.strip_prefix("ERROR:"));
    Err(last.map_or("O download falhou.".into(), friendly_error))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Imprime os comandos para comparar com os do downloader.py.
    #[test]
    fn print_commands() {
        let tools = Tools { ytdlp: "Y".into(), ffmpeg_dir: "F".into(), deno: "D".into() };
        for (audio, format, quality) in [
            (false, "MP4", "1080p"), (false, "MP4", "2160p (4K)"), (false, "MP4", "Melhor disponível"),
            (false, "MOV", "720p"), (false, "WEBM", "1440p"),
            (true, "MP3", "320 kbps"), (true, "WAV", "Melhor disponível"),
        ] {
            for url in ["youtu.be/abc", "https://vimeo.com/1"] {
                let r = Request { url: url.into(), audio, format: format.into(), quality: quality.into(), folder: "P".into() };
                println!("CMD {}", serde_json::to_string(&build_args(&tools, &r, Path::new("T"))).unwrap());
            }
        }
    }

    #[test]
    fn reads_progress() {
        let p = parse_progress("{\"status\":\"downloading\",\"downloaded_bytes\":50,\"total_bytes_estimate\":200.0,\"speed\":null}\t{\"title\":\"V\\u00eddeo\"}").unwrap();
        assert_eq!((p.fraction, p.speed, p.title.as_str()), (Some(0.25), None, "Vídeo"));
        assert!(parse_progress("lixo").is_none());
    }

    #[test]
    fn links() {
        assert!(looks_like_url("youtube.com/watch?v=x") && !looks_like_url("oi tudo bem") && !looks_like_url(""));
        assert!(is_playlist_only("https://youtube.com/playlist?list=P") && !is_playlist_only("https://youtube.com/watch?v=x&list=P"));
        assert_eq!(shorten("ação", 3), "aç…");
    }
}
