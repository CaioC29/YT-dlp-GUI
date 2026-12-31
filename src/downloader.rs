//! O download: monta o comando do yt-dlp, acompanha o progresso e cancela.

use std::fs;
use std::io::{BufRead, BufReader, ErrorKind, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::folders::{TempDir, remove_old_folders};
use crate::process::Canceller;
use crate::tools::{Tools, ytdlp_command};
use crate::{Result, link, text};

// ---------------------------------------------------------------------------
// Opções
// ---------------------------------------------------------------------------
/// Os formatos do app. Com uma lista fechada, o compilador cobra o que fazer com cada um: um formato
/// novo só compila depois de entrar no comando (add_format_args).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Format {
    Mp4,
    Mov,
    Webm,
    Mp3,
    M4a,
    Wav,
    Opus,
}

impl Format {
    /// O nome no menu e no settings.json.
    pub fn name(self) -> &'static str {
        match self {
            Format::Mp4 => "MP4",
            Format::Mov => "MOV",
            Format::Webm => "WEBM",
            Format::Mp3 => "MP3",
            Format::M4a => "M4A",
            Format::Wav => "WAV",
            Format::Opus => "OPUS",
        }
    }
}

/// O `rename` é o nome no settings.json.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum Mode {
    #[default]
    #[serde(rename = "Vídeo")]
    Video,
    #[serde(rename = "Áudio")]
    Audio,
}

/// O texto do menu e o limite: a altura do vídeo ou os kbps do áudio (None = sem limite).
type Quality = (&'static str, Option<u32>);

impl Mode {
    pub fn formats(self) -> &'static [Format] {
        match self {
            Mode::Video => &[Format::Mp4, Format::Mov, Format::Webm],
            Mode::Audio => &[Format::Mp3, Format::M4a, Format::Wav, Format::Opus],
        }
    }

    pub fn qualities(self) -> &'static [Quality] {
        match self {
            Mode::Video => &[
                ("Melhor disponível", None),
                ("2160p (4K)", Some(2160)),
                ("1440p", Some(1440)),
                ("1080p", Some(1080)),
                ("720p", Some(720)),
                ("480p", Some(480)),
                ("360p", Some(360)),
            ],
            Mode::Audio => &[
                ("Melhor disponível", None),
                ("320 kbps", Some(320)),
                ("192 kbps", Some(192)),
                ("128 kbps", Some(128)),
            ],
        }
    }
}

pub struct Request {
    pub url: String,
    pub format: Format,
    pub quality: Option<u32>,
    pub folder: PathBuf,
    pub playlist: bool,
}

/// Esta escolha pode baixar um MP4 acima de 1080p?
///
/// Até 1080p o YouTube oferece H.264, que abre em qualquer player. Acima disso, costuma ter só
/// VP9 e AV1, que o QuickTime (Mac) não mostra: toca só o áudio. O MOV não entra aqui porque já
/// dá preferência ao H.264 (veja add_format_args).
pub fn may_exceed_1080p(format: Format, quality: Option<u32>) -> bool {
    format == Format::Mp4 && quality.is_none_or(|height| height > 1080)
}

// ---------------------------------------------------------------------------
// Comando
// ---------------------------------------------------------------------------
/// As opções comuns à prévia e ao download.
pub fn add_common_args(command: &mut Command, tools: &Tools) {
    command
        .arg("--js-runtimes")
        .arg(format!("deno:{}", tools.deno.display()))
        .arg("--ffmpeg-location")
        .arg(&tools.ffmpeg_dir)
        .args(["--color", "never"])
        // Só IPv4: em 12/2026, o YouTube passou a recusar o IPv6 de algumas operadoras com
        // "Sign in to confirm you're not a bot", enquanto o IPv4 da mesma casa funcionava.
        // Só afeta o yt-dlp; o resto do computador continua usando IPv6
        .arg("-4")
        // Sem isso, no Windows o yt-dlp.exe escreve as mensagens (como os erros) na codificação
        // antiga (cp1252), e os acentos chegam quebrados no app
        .args(["--encoding", "utf-8"]);
}

fn add_format_args(command: &mut Command, r: &Request) {
    let res = r.quality.map_or("res".into(), |height| format!("res:{height}"));
    // O YouTube limita a velocidade de cada conexão. A versão m3u8 do mesmo vídeo vem em pedaços,
    // que dá para baixar em paralelo (veja o -N em add_args): fica 2 a 3x mais rápido. O
    // acodec:aac vem antes para isso não mudar a escolha do áudio
    let fast = if link::is_youtube(&r.url) { "acodec:aac,proto:m3u8," } else { "" };
    let (sort, container) = match r.format {
        // Maior qualidade dentro do limite, preferindo H.264 + M4A (abre em qualquer lugar)
        Format::Mp4 => (format!("{res},fps,vcodec:h264,{fast}ext:mp4:m4a"), "mp4"),
        // MOV é usado para edição: prioriza H.264 + AAC, que todo editor abre
        Format::Mov => (format!("vcodec:h264,{res},fps,{fast}acodec:aac"), "mov"),
        Format::Webm => (format!("{res},fps,ext:webm:webm"), "webm/mkv"),
        Format::Mp3 | Format::M4a | Format::Wav | Format::Opus => return add_audio_args(command, r),
    };
    command.args(["-S", &sort, "--merge-output-format", container]);
    if r.format != Format::Webm {
        command.args(["--remux-video", container]);
    }
    command.arg("--embed-metadata");
}

fn add_audio_args(command: &mut Command, r: &Request) {
    let quality = r.quality.map_or("0".into(), |kbps| format!("{kbps}K")); // 0 = a melhor
    command
        .args(["-f", "ba/b", "-x", "--audio-format", &r.format.name().to_lowercase()])
        .args(["--audio-quality", &quality]);
    if r.format != Format::Wav {
        command.args(["--embed-thumbnail", "--embed-metadata"]); // WAV não guarda capa
    }
}

fn add_args(command: &mut Command, tools: &Tools, r: &Request, temp: &Path) {
    add_common_args(command, tools);
    add_format_args(command, r);
    let (playlist, output) = if r.playlist {
        ("--yes-playlist", "%(playlist_title|Playlist)s/%(playlist_index)03d - %(title)s.%(ext)s")
    } else {
        ("--no-playlist", "%(title)s.%(ext)s")
    };
    command
        .arg(playlist)
        // O yt-dlp só enxerga a pasta temporária; quem leva o arquivo pronto para a pasta
        // escolhida é o app (move_to_folder). Se ele trabalhasse na pasta escolhida, apagaria
        // outros arquivos do mesmo vídeo (ex.: o MP4, ao baixar o MOV)
        .arg("-P")
        .arg(temp)
        .args(["-o", output])
        // Baixa 4 pedaços ao mesmo tempo (só vale para vídeos que vêm em pedaços)
        .args(["-N", "4"])
        // Saída pensada para o app ler: uma linha por atualização, em JSON. O "j" no fim de cada
        // campo pede JSON, que escreve acentos só com ASCII (\u00ed): assim nada se perde, seja
        // qual for a codificação do sistema. O progresso tem dois objetos (o do download e o do
        // vídeo), separados por um Tab
        .args(["--newline", "--progress", "--no-simulate"])
        .args([
            "--progress-template",
            "download:@@P %(progress.{status,downloaded_bytes,total_bytes,total_bytes_estimate,speed,eta})j\t%(info.{playlist_index,n_entries,title})j",
        ])
        .args(["--progress-template", "postprocess:@@S %(progress.{status,postprocessor})j"])
        .args(["--print", "after_move:@@F %(filepath)j"])
        .args(["--", &link::normalize(&r.url)]);
}

// ---------------------------------------------------------------------------
// Download
// ---------------------------------------------------------------------------
/// O que o download conta para a tela enquanto acontece.
pub enum Event {
    Progress(Progress),
    Stage(&'static str),
}

/// Como o download terminou.
///
/// O compilador confere se a tela trata todos os casos: se um dia entrar um novo, o app não
/// compila até ser tratado.
pub enum Outcome {
    /// Numa playlist, alguns vídeos podem falhar (`failures` diz o motivo) e o resto dar certo.
    Saved {
        files: Vec<PathBuf>,
        failures: Vec<String>,
    },
    Cancelled,
    Failed(String),
}

#[derive(Default)]
pub struct Progress {
    pub fraction: Option<f64>,
    pub speed: Option<f64>, // bytes por segundo
    pub eta: Option<f64>,   // segundos
    pub index: Option<u64>, // posição na playlist
    pub count: Option<u64>, // total da playlist
    pub title: String,
}

/// Uma linha da saída do yt-dlp que interessa ao app (veja o --progress-template, no add_args).
enum Line {
    Event(Event),
    File(PathBuf), // um arquivo ficou pronto
}

fn parse_line(line: &str) -> Option<Line> {
    let (kind, text) = line.trim_end().split_once(' ')?;
    match kind {
        "@@P" => parse_progress(text).map(|progress| Line::Event(Event::Progress(progress))),
        "@@S" => {
            let stage: Value = serde_json::from_str(text).ok()?;
            let name = stage["postprocessor"].as_str().unwrap_or_default();
            (stage["status"] == "started").then(|| Line::Event(Event::Stage(stage_name(name))))
        }
        "@@F" => serde_json::from_str(text).ok().map(Line::File),
        _ => None,
    }
}

/// Lê uma linha @@P: '{dados do download}<Tab>{dados do vídeo}'.
fn parse_progress(text: &str) -> Option<Progress> {
    let (download, video) = text.split_once('\t')?;
    let download: Value = serde_json::from_str(download).ok()?;
    let video: Value = serde_json::from_str(video).ok()?;
    let number = |key: &str| download[key].as_f64();
    let total = number("total_bytes").or_else(|| number("total_bytes_estimate")).filter(|total| *total > 0.0);
    Some(Progress {
        fraction: if download["status"] == "finished" {
            Some(1.0)
        } else {
            number("downloaded_bytes").zip(total).map(|(done, total)| (done / total).min(1.0))
        },
        speed: number("speed"),
        eta: number("eta"),
        index: video["playlist_index"].as_u64(),
        count: video["n_entries"].as_u64(),
        title: video["title"].as_str().unwrap_or_default().into(),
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

/// Começo do nome da pasta oculta, dentro da pasta escolhida, onde ficam os arquivos incompletos.
/// Ela fica ali para estar no mesmo disco: mover o arquivo pronto é instantâneo, até em HD externo.
const TEMP_PREFIX: &str = ".yt-dlp-gui-";

/// Faz o download inteiro. Demora, então deve rodar em outra thread.
pub fn download(tools: &Tools, r: &Request, canceller: &Canceller, on_event: impl Fn(Event)) -> Outcome {
    run(tools, r, canceller, on_event).unwrap_or_else(|error| Outcome::Failed(error.to_string()))
}

fn run(tools: &Tools, r: &Request, canceller: &Canceller, on_event: impl Fn(Event)) -> Result<Outcome> {
    // As duas pastas temporárias se apagam sozinhas no fim desta função (veja TempDir)
    remove_old_folders(&r.folder, TEMP_PREFIX);
    let temp = TempDir::create(&r.folder, TEMP_PREFIX).map_err(|error| match error.kind() {
        ErrorKind::PermissionDenied => "Sem permissão para salvar na pasta escolhida.",
        _ => "Não consegui usar a pasta escolhida. Ela ainda existe?",
    })?;
    temp.hide();
    let (mut command, _private) = ytdlp_command(&tools.ytdlp)?;
    add_args(&mut command, tools, r, temp.path());
    let mut child = command
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| format!("Não consegui iniciar o yt-dlp: {error}"))?;
    canceller.started(child.id());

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
        match parse_line(&String::from_utf8_lossy(&line)) {
            Some(Line::Event(event)) => on_event(event),
            Some(Line::File(source)) => match move_to_folder(&source, temp.path(), &r.folder) {
                Ok(path) => files.push(path),
                Err(_) => failures.push("Não consegui salvar o arquivo na pasta escolhida.".to_string()),
            },
            None => {}
        }
    }

    let status = child.wait();
    canceller.finished();
    let errors = errors.join().unwrap_or_default();
    failures.extend(errors.lines().filter_map(|line| line.strip_prefix("ERROR:")).map(text::friendly_error));

    // Se o arquivo ficou pronto antes de o cancelamento chegar, vale como concluído (numa
    // playlist não: os vídeos que faltavam não foram baixados)
    let finished = status.is_ok_and(|status| status.success()) || (!files.is_empty() && !r.playlist);
    if canceller.is_cancelled() && !finished {
        return Ok(Outcome::Cancelled);
    }
    if files.is_empty() {
        return Err(failures.pop().unwrap_or_else(|| "O download falhou.".into()).into());
    }
    Ok(Outcome::Saved { files, failures })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn command(url: &str, format: Format, quality: Option<u32>, playlist: bool) -> String {
        let tools = Tools { ytdlp: "Y".into(), ffmpeg_dir: "F".into(), deno: "D".into() };
        let r = Request { url: url.into(), format, quality, folder: "P".into(), playlist };
        let mut command = Command::new("Y");
        add_args(&mut command, &tools, &r, Path::new("T"));
        let args: Vec<_> = command.get_args().map(|arg| arg.to_string_lossy()).collect();
        format!(" {} ", args.join(" "))
    }

    /// Cada opção daqui resolveu um problema de verdade: veja os motivos no CLAUDE.md.
    #[test]
    fn command_keeps_what_we_learned() {
        let video = command("youtu.be/abc", Format::Mp4, Some(1080), false);
        for part in
            ["-4", "-N 4", "--encoding utf-8", "--js-runtimes deno:D", "--ffmpeg-location F", "-P T", "--no-playlist"]
        {
            assert!(video.contains(&format!(" {part} ")), "{part}: {video}");
        }
        assert!(video.contains(" -S res:1080,fps,vcodec:h264,acodec:aac,proto:m3u8,ext:mp4:m4a "), "{video}");
        assert!(video.ends_with(" -- https://youtu.be/abc "), "{video}");

        // Fora do YouTube, não procura a versão em pedaços
        assert!(
            command("https://vimeo.com/1", Format::Mp4, None, false).contains(" -S res,fps,vcodec:h264,ext:mp4:m4a ")
        );
        assert!(
            command("youtu.be/abc", Format::Mov, Some(720), false)
                .contains(" -S vcodec:h264,res:720,fps,acodec:aac,proto:m3u8,acodec:aac ")
        );
        assert!(
            command("youtu.be/abc", Format::Webm, Some(1440), false)
                .contains(" -S res:1440,fps,ext:webm:webm --merge-output-format webm/mkv ")
        );

        let mp3 = command("youtu.be/abc", Format::Mp3, Some(320), true);
        assert!(
            mp3.contains(
                " -x --audio-format mp3 --audio-quality 320K --embed-thumbnail --embed-metadata --yes-playlist "
            ),
            "{mp3}"
        );
        assert!(mp3.contains(" -o %(playlist_title|Playlist)s/%(playlist_index)03d - %(title)s.%(ext)s "), "{mp3}");
        assert!(!command("youtu.be/abc", Format::Wav, None, false).contains("--embed-thumbnail"));
    }

    #[test]
    fn reads_progress() {
        let p = parse_progress("{\"status\":\"downloading\",\"downloaded_bytes\":50,\"total_bytes_estimate\":200.0,\"speed\":null}\t{\"title\":\"V\\u00eddeo\"}").unwrap();
        assert_eq!((p.fraction, p.speed, p.title.as_str()), (Some(0.25), None, "Vídeo"));
        assert!(parse_progress("lixo").is_none());
    }

    #[test]
    fn understands_each_line_of_the_output() {
        let stage = parse_line("@@S {\"status\":\"started\",\"postprocessor\":\"Merger\"}\r");
        assert!(matches!(stage, Some(Line::Event(Event::Stage("Juntando vídeo e áudio…")))));
        assert!(parse_line("@@S {\"status\":\"finished\",\"postprocessor\":\"Merger\"}").is_none());
        let file = parse_line("@@F \"/pasta/V\\u00eddeo.mp4\"");
        assert!(matches!(file, Some(Line::File(path)) if path == Path::new("/pasta/Vídeo.mp4")));
        let progress = parse_line("@@P {\"status\":\"finished\"}\t{}");
        assert!(matches!(progress, Some(Line::Event(Event::Progress(p))) if p.fraction == Some(1.0)));
        assert!(parse_line("[download] Destination: a.mp4").is_none());
    }

    #[test]
    fn warns_about_quicktime() {
        let warned = Mode::Video.qualities().iter().filter(|(_, height)| may_exceed_1080p(Format::Mp4, *height));
        let warned: Vec<_> = warned.map(|(name, _)| *name).collect();
        assert_eq!(warned, ["Melhor disponível", "2160p (4K)", "1440p"]);
        assert!(!may_exceed_1080p(Format::Mov, Some(2160)) && !may_exceed_1080p(Format::Webm, None));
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
        assert_eq!(
            (path, fs::read_to_string(folder.join("Vídeo.mp4")).unwrap().as_str()),
            (folder.join("Vídeo.mp4"), "novo")
        );
        assert_eq!(fs::read_to_string(folder.join("Vídeo.mov")).unwrap(), "outro");

        let item = hidden.join("Lista").join("001 - a.mp3");
        fs::write(&item, "x").unwrap();
        assert_eq!(move_to_folder(&item, &hidden, &folder).unwrap(), folder.join("Lista").join("001 - a.mp3"));
    }
}
