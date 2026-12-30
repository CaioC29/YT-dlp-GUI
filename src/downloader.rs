//! Conversa com o yt-dlp: prévia, comando, progresso e cancelamento.

use std::fs;
use std::io::{BufRead, BufReader, ErrorKind, Read};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use serde::Deserialize;
use serde_json::Value;

use crate::tools::{
    TempDir, Tools, http_get, kill_tree, private_temp, quiet_command, remove_old_folders, run_with_timeout, use_temp,
};

// As opções que aparecem na tela, na ordem dos menus
pub const VIDEO_FORMATS: [&str; 3] = ["MP4", "MOV", "WEBM"];
pub const VIDEO_QUALITIES: [&str; 7] = ["Melhor disponível", "2160p (4K)", "1440p", "1080p", "720p", "480p", "360p"];
pub const AUDIO_FORMATS: [&str; 4] = ["MP3", "M4A", "WAV", "OPUS"];
pub const AUDIO_QUALITIES: [&str; 4] = ["Melhor disponível", "320 kbps", "192 kbps", "128 kbps"];

/// "1080p" vira 1080; "Melhor disponível" vira None.
fn height_of(quality: &str) -> Option<u32> {
    quality.split_once('p')?.0.parse().ok()
}

/// Esta escolha pode baixar um MP4 acima de 1080p?
///
/// Até 1080p o YouTube oferece H.264, que abre em qualquer player. Acima disso, costuma ter só
/// VP9 e AV1, que o QuickTime (Mac) não mostra: toca só o áudio. O MOV não entra aqui porque já
/// dá preferência ao H.264 (veja format_args).
pub fn may_exceed_1080p(format: &str, quality: &str) -> bool {
    format == "MP4" && height_of(quality).is_none_or(|height| height > 1080)
}

pub struct Request {
    pub url: String,
    pub audio: bool,
    pub format: String,  // "MP4", "MP3"...
    pub quality: String, // o texto que aparece no menu
    pub folder: PathBuf,
    pub playlist: bool,
}

/// O que o download conta para a tela.
///
/// O compilador confere se a tela trata todos os casos: se um dia entrar um evento novo, o app
/// não compila até ser tratado.
pub enum Event {
    Progress(Progress),
    Stage(&'static str),
    Finished(Outcome),
}

pub enum Outcome {
    /// Numa playlist, alguns vídeos podem falhar (`failures` diz o motivo) e o resto dar certo.
    Saved { files: Vec<PathBuf>, failures: Vec<String> },
    Cancelled,
    Failed(String),
}

pub struct Progress {
    pub fraction: Option<f64>,
    pub speed: Option<f64>, // bytes por segundo
    pub eta: Option<f64>,   // segundos
    pub index: Option<u64>, // posição na playlist
    pub count: Option<u64>, // total da playlist
    pub title: String,
}

pub struct Preview {
    pub title: String,
    pub subtitle: String,
    pub tag: String,
    pub thumbnail_url: Option<String>,
    pub is_playlist: bool,     // o link é só de uma playlist
    pub offers_playlist: bool, // o link é de um vídeo que faz parte de uma playlist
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

/// O endereço tem este parâmetro preenchido? (ex.: o "list" em youtube.com/watch?v=x&list=y)
fn has_parameter(url: &str, name: &str) -> bool {
    let query = url.split_once('?').map_or("", |(_, query)| query);
    let query = query.split('#').next().unwrap_or("");
    query.split('&').filter_map(|part| part.split_once('=')).any(|(key, value)| key == name && !value.is_empty())
}

/// Link de playlist sem um vídeo específico (ex.: youtube.com/playlist?list=...).
pub fn is_playlist_only(url: &str) -> bool {
    has_parameter(url, "list") && !has_parameter(url, "v")
}

fn is_youtube(url: &str) -> bool {
    let host = host_of(url);
    host == "youtu.be" || host == "youtube.com" || host.ends_with(".youtube.com")
}

const PRIVATE: &str = "Este vídeo é privado.";
const UNAVAILABLE: &str = "Este vídeo não está disponível.";

/// O erro é de um vídeo que o YouTube não entrega para ninguém? (removido, privado...)
pub fn is_unavailable(message: &str) -> bool {
    message == PRIVATE || message == UNAVAILABLE
}

/// Traduz os erros mais comuns do yt-dlp para algo que qualquer pessoa entenda.
fn friendly_error(message: &str) -> String {
    let checks: &[(&[&str], &str)] = &[
        (&["unsupported url"], "Este link não é suportado."),
        (&["is not a valid url"], "Isso não parece ser um link válido."),
        (&["private video"], PRIVATE),
        (&["confirm your age", "age-restricted"], "Este vídeo tem restrição de idade e exige login."),
        (&["sign in to confirm", "not a bot"], "O YouTube pediu uma verificação anti-robô. Tente de novo mais tarde."),
        (&["members-only", "join this channel"], "Este vídeo é exclusivo para membros do canal."),
        (&["premieres in", "live event will begin"], "Esta transmissão ainda não começou."),
        (&["requested format is not available"], "Este formato ou qualidade não está disponível para este vídeo."),
        (&["video unavailable", "video is unavailable", "is not available", "has been removed"], UNAVAILABLE),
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
        // Só IPv4: em 12/2026, o YouTube passou a recusar o IPv6 de algumas operadoras com
        // "Sign in to confirm you're not a bot", enquanto o IPv4 da mesma casa funcionava.
        // Só afeta o yt-dlp; o resto do computador continua usando IPv6
        "-4".into(),
        // Sem isso, no Windows o yt-dlp.exe escreve as mensagens (como os erros) na codificação
        // antiga (cp1252), e os acentos chegam quebrados no app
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
    let res = match height_of(&r.quality) {
        Some(height) => format!("res:{height}"),
        None => "res".to_string(),
    };
    // O YouTube limita a velocidade de cada conexão. A versão m3u8 do mesmo vídeo vem em pedaços,
    // que dá para baixar em paralelo (veja o -N em build_args): fica 2 a 3x mais rápido. O
    // acodec:aac vem antes para isso não mudar a escolha do áudio
    let fast = if is_youtube(&r.url) { "acodec:aac,proto:m3u8," } else { "" };
    let (sort, merge, remux) = match format.as_str() {
        // MOV é usado para edição: prioriza H.264 + AAC, que todo editor abre
        "mov" => (format!("vcodec:h264,{res},fps,{fast}acodec:aac"), "mov", true),
        "webm" => (format!("{res},fps,ext:webm:webm"), "webm/mkv", false),
        // MP4: maior qualidade dentro do limite, preferindo H.264 + M4A (abre em qualquer lugar)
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
    let output = if r.playlist {
        "%(playlist_title|Playlist)s/%(playlist_index)03d - %(title)s.%(ext)s"
    } else {
        "%(title)s.%(ext)s"
    };
    args.extend(
        [
            if r.playlist { "--yes-playlist" } else { "--no-playlist" },
            // O yt-dlp só enxerga a pasta temporária; quem leva o arquivo pronto para a pasta
            // escolhida é o app (move_to_folder). Se ele trabalhasse na pasta escolhida,
            // apagaria outros arquivos do mesmo vídeo (ex.: o MP4, ao baixar o MOV)
            "-P", &temp,
            "-o", output,
            // Baixa 4 pedaços ao mesmo tempo (só vale para vídeos que vêm em pedaços)
            "-N", "4",
            // Saída pensada para o app ler: uma linha por atualização, em JSON. O "j" no fim de
            // cada campo pede JSON, que escreve acentos só com ASCII (\u00ed): assim nada se
            // perde, seja qual for a codificação do sistema. O progresso tem dois objetos (o do
            // download e o do vídeo), separados por um Tab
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
    // player_skip=js: a prévia só precisa de título, capa e duração, então pulamos o "desafio" de
    // JavaScript do YouTube, o que deixa a prévia alguns segundos mais rápida
    command
        .args(base_args(tools))
        .args(["-J", "--flat-playlist", "--no-playlist", "--no-warnings"])
        .args(["--extractor-args", "youtube:player_skip=js", "--", &normalize_url(url)]);
    use_temp(&mut command, &temp);

    let output = run_with_timeout(command, Duration::from_secs(90))
        .map_err(|e| format!("Não consegui iniciar o yt-dlp: {e}"))?
        .ok_or("Demorou demais para ler o link.")?;
    if !output.status.success() {
        let text = String::from_utf8_lossy(&output.stderr);
        let error = text.lines().rev().find_map(|line| line.strip_prefix("ERROR:"));
        return Err(friendly_error(error.unwrap_or("Erro desconhecido.")));
    }
    let info: Value = serde_json::from_slice(&output.stdout).map_err(|e| e.to_string())?;
    let text = |key: &str| info[key].as_str().filter(|t| !t.is_empty()).map(String::from);

    let channel = text("uploader").or_else(|| text("channel"));
    if info["_type"] == "playlist" {
        let count = info["playlist_count"].as_u64().or_else(|| Some(info["entries"].as_array()?.len() as u64));
        return Ok(Preview {
            title: text("title").unwrap_or_else(|| "Playlist".into()),
            subtitle: channel.unwrap_or_default(),
            tag: match count {
                Some(count) if count > 0 => format!("Playlist · {count} vídeos"),
                _ => "Playlist".into(),
            },
            thumbnail_url: thumbnail_of(&info),
            is_playlist: true,
            offers_playlist: false,
        });
    }

    let in_playlist = has_parameter(url, "list");
    let duration = info["duration"].as_f64().filter(|seconds| *seconds > 0.0).map(format_time);
    let subtitle: Vec<String> = [channel, duration].into_iter().flatten().collect();
    let tag = match (info["is_live"] == true, in_playlist) {
        (true, _) => "Ao vivo",
        (_, true) => "Vídeo de uma playlist",
        _ => "Vídeo",
    };
    Ok(Preview {
        title: text("title").unwrap_or_else(|| "Sem título".into()),
        subtitle: subtitle.join("  ·  "),
        tag: tag.into(),
        thumbnail_url: thumbnail_of(&info),
        is_playlist: false,
        offers_playlist: in_playlist,
    })
}

/// O endereço da miniatura. Numa playlist sem capa, usa a do primeiro vídeo que tiver.
fn thumbnail_of(info: &Value) -> Option<String> {
    if let Some(url) = info["thumbnail"].as_str() {
        return Some(url.to_string());
    }
    let size = |item: &Value| (item["width"].as_i64().unwrap_or(0), item["preference"].as_i64().unwrap_or(0));
    let largest = info["thumbnails"].as_array().and_then(|items| {
        items.iter().filter(|item| item["url"].is_string()).max_by_key(|item| size(item))
    });
    match largest {
        Some(item) => item["url"].as_str().map(String::from),
        None => info["entries"].as_array()?.iter().find_map(thumbnail_of),
    }
}

pub fn fetch_image(url: &str) -> Option<image::DynamicImage> {
    let bytes = http_get(url).ok()?.read_to_vec().ok()?;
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
    Some(Progress {
        fraction,
        speed: p.speed,
        eta: p.eta,
        index: video["playlist_index"].as_u64(),
        count: video["n_entries"].as_u64(),
        title: video["title"].as_str().unwrap_or("").into(),
    })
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
fn move_to_folder(source: &Path, temp: &Path, folder: &Path) -> std::io::Result<PathBuf> {
    let name = source.file_name().ok_or(ErrorKind::InvalidInput)?;
    // Numa playlist, o caminho inclui a subpasta com o nome dela
    let mut target = folder.join(source.strip_prefix(temp).unwrap_or(Path::new(name)));
    let folder = target.parent().unwrap_or(folder).to_path_buf();
    fs::create_dir_all(&folder)?;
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
        if let Some(pid) = *self.pid.lock().unwrap() {
            kill_tree(pid);
        }
    }
}

/// Começo do nome da pasta oculta, dentro da pasta escolhida, onde ficam os arquivos incompletos.
/// Ela fica ali para estar no mesmo disco: mover o arquivo pronto é instantâneo, até em HD externo.
const TEMP_PREFIX: &str = ".yt-dlp-gui-";

/// Faz o download inteiro. Demora, então deve rodar em outra thread.
pub fn download(tools: &Tools, r: &Request, canceller: &Canceller, on_event: impl Fn(Event)) {
    let outcome = run(tools, r, canceller, &on_event).unwrap_or_else(Outcome::Failed);
    on_event(Event::Finished(outcome));
}

fn run(tools: &Tools, r: &Request, canceller: &Canceller, on_event: &impl Fn(Event)) -> Result<Outcome, String> {
    // As duas pastas se apagam sozinhas no fim desta função (veja TempDir)
    remove_old_folders(&r.folder, TEMP_PREFIX);
    let temp = TempDir::create(&r.folder, TEMP_PREFIX).map_err(|error| match error.kind() {
        ErrorKind::PermissionDenied => "Sem permissão para salvar na pasta escolhida.",
        _ => "Não consegui usar a pasta escolhida. Ela ainda existe?",
    })?;
    temp.hide();
    let private = private_temp().map_err(|e| e.to_string())?;

    let mut command = quiet_command(&tools.ytdlp);
    command
        .args(build_args(tools, r, temp.path()))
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

    let mut files = Vec::new();
    let mut failures = Vec::new();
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
            let Ok(source) = serde_json::from_str::<PathBuf>(text) else { continue };
            match move_to_folder(&source, temp.path(), &r.folder) {
                Ok(path) => files.push(path),
                Err(_) => failures.push("Não consegui salvar o arquivo na pasta escolhida.".to_string()),
            }
        }
    }

    let status = child.wait();
    *canceller.pid.lock().unwrap() = None;
    let errors = errors.join().unwrap_or_default();
    failures.extend(errors.lines().filter_map(|line| line.strip_prefix("ERROR:")).map(friendly_error));

    // Se o arquivo ficou pronto antes de o cancelamento chegar, vale como concluído (numa
    // playlist não: os vídeos que faltavam não foram baixados)
    let finished = status.is_ok_and(|status| status.success()) || (!files.is_empty() && !r.playlist);
    if canceller.is_cancelled() && !finished {
        return Ok(Outcome::Cancelled);
    }
    if files.is_empty() {
        return Err(failures.pop().unwrap_or_else(|| "O download falhou.".into()));
    }
    Ok(Outcome::Saved { files, failures })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn command(url: &str, audio: bool, format: &str, quality: &str, playlist: bool) -> String {
        let tools = Tools { ytdlp: "Y".into(), ffmpeg_dir: "F".into(), deno: "D".into() };
        let (url, format, quality) = (url.into(), format.into(), quality.into());
        let r = Request { url, audio, format, quality, folder: "P".into(), playlist };
        format!(" {} ", build_args(&tools, &r, Path::new("T")).join(" "))
    }

    /// Cada opção daqui resolveu um problema de verdade: veja os motivos no CLAUDE.md.
    #[test]
    fn command_keeps_what_we_learned() {
        let video = command("youtu.be/abc", false, "MP4", "1080p", false);
        for part in ["-4", "-N 4", "--encoding utf-8", "--js-runtimes deno:D", "--ffmpeg-location F", "-P T", "--no-playlist"] {
            assert!(video.contains(&format!(" {part} ")), "{part}: {video}");
        }
        assert!(video.contains(" -S res:1080,fps,vcodec:h264,acodec:aac,proto:m3u8,ext:mp4:m4a "), "{video}");
        assert!(video.ends_with(" -- https://youtu.be/abc "), "{video}");

        // Fora do YouTube, não procura a versão em pedaços
        assert!(command("https://vimeo.com/1", false, "MP4", "Melhor disponível", false).contains(" -S res,fps,vcodec:h264,ext:mp4:m4a "));
        assert!(command("youtu.be/abc", false, "MOV", "720p", false).contains(" -S vcodec:h264,res:720,fps,acodec:aac,proto:m3u8,acodec:aac "));
        assert!(command("youtu.be/abc", false, "WEBM", "1440p", false).contains(" -S res:1440,fps,ext:webm:webm --merge-output-format webm/mkv "));

        let mp3 = command("youtu.be/abc", true, "MP3", "320 kbps", true);
        assert!(mp3.contains(" -x --audio-format mp3 --audio-quality 320K --embed-thumbnail --embed-metadata --yes-playlist "), "{mp3}");
        assert!(mp3.contains(" -o %(playlist_title|Playlist)s/%(playlist_index)03d - %(title)s.%(ext)s "), "{mp3}");
        assert!(!command("youtu.be/abc", true, "WAV", "Melhor disponível", false).contains("--embed-thumbnail"));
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
        assert!(!is_playlist_only("https://youtube.com/watch?v=x&list=") && !is_playlist_only("https://youtube.com/"));
        assert_eq!(shorten("ação", 3), "aç…");
    }

    #[test]
    fn warns_about_quicktime() {
        let warned: Vec<_> = VIDEO_QUALITIES.into_iter().filter(|quality| may_exceed_1080p("MP4", quality)).collect();
        assert_eq!(warned, ["Melhor disponível", "2160p (4K)", "1440p"]);
        assert!(!may_exceed_1080p("MOV", "2160p (4K)") && !may_exceed_1080p("WEBM", "Melhor disponível"));
    }

    #[test]
    fn recognizes_unavailable_videos() {
        assert!(is_unavailable(&friendly_error("[youtube] x: Video unavailable. This video has been removed")));
        assert!(is_unavailable(&friendly_error("[youtube] x: Private video. Sign in")));
        assert!(!is_unavailable(&friendly_error("unable to download: HTTP Error 404")));
    }

    #[test]
    fn finds_the_playlist_thumbnail() {
        let own = json!({"thumbnails": [{"url": "p", "width": 10}, {"url": "g", "width": 90}, {"width": 999}], "entries": []});
        assert_eq!(thumbnail_of(&own).as_deref(), Some("g"));
        let from_video = json!({"thumbnails": [], "entries": [{"title": "a"}, {"thumbnail": "v"}]});
        assert_eq!(thumbnail_of(&from_video).as_deref(), Some("v"));
        assert_eq!(thumbnail_of(&json!({})), None);
    }

    #[test]
    fn moves_files_without_touching_others() {
        let temp = TempDir::create(&std::env::temp_dir(), "teste-mover-").unwrap();
        let (hidden, folder) = (temp.path().join("oculta"), temp.path().join("escolhida"));
        fs::create_dir_all(hidden.join("Lista")).unwrap();
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("Vídeo.mp4"), "antigo").unwrap();
        fs::write(folder.join("Vídeo.mov"), "outro").unwrap();

        fs::write(hidden.join("Vídeo.mp4"), "novo").unwrap();
        let path = move_to_folder(&hidden.join("Vídeo.mp4"), &hidden, &folder).unwrap();
        assert_eq!((path, fs::read_to_string(folder.join("Vídeo.mp4")).unwrap().as_str()), (folder.join("Vídeo.mp4"), "novo"));
        assert_eq!(fs::read_to_string(folder.join("Vídeo.mov")).unwrap(), "outro");

        let item = hidden.join("Lista").join("001 - a.mp3");
        fs::write(&item, "x").unwrap();
        assert_eq!(move_to_folder(&item, &hidden, &folder).unwrap(), folder.join("Lista").join("001 - a.mp3"));
    }
}
