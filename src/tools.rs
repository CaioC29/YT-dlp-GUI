//! Ferramentas externas: encontra, baixa e atualiza o yt-dlp, o ffmpeg e o Deno.
//!
//! - yt-dlp: faz o download em si
//! - ffmpeg/ffprobe: juntam vídeo e áudio e convertem formatos
//! - Deno: roda o JavaScript do player do YouTube, que libera o endereço do vídeo
//!
//! Tudo fica numa pasta do próprio app (veja app_data_dir), então o usuário não precisa
//! instalar nem organizar nada.

use std::error::Error;
use std::ffi::OsStr;
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use std::{env, thread};

use sha2::{Digest, Sha256};
use ureq::config::IpFamily;
use ureq::{Body, ResponseExt, http::Response};

const EXE: &str = env::consts::EXE_SUFFIX; // ".exe" no Windows, "" nos outros
const OS: &str = env::consts::OS; // "windows", "macos" ou "linux"
const ARCH: &str = env::consts::ARCH; // "x86_64" ou "aarch64" (ARM)
const IS_ARM: bool = cfg!(target_arch = "aarch64");

/// O resultado de algo que pode falhar. O erro pode ser de qualquer tipo, até um texto: o `?`
/// converte sozinho.
pub type Result<T, E = Box<dyn Error + Send + Sync>> = std::result::Result<T, E>;

#[derive(Clone)]
pub struct Tools {
    pub ytdlp: PathBuf,
    pub ffmpeg_dir: PathBuf,
    pub deno: PathBuf,
}

/// Quem mostra o andamento na tela. Recebe o texto e a fração, de 0 a 1 (None quando não dá
/// para saber).
type Reporter<'a> = &'a dyn Fn(&str, Option<f64>);

// ---------------------------------------------------------------------------
// Pastas
// ---------------------------------------------------------------------------
pub fn home_dir() -> PathBuf {
    env::home_dir().unwrap_or_else(|| PathBuf::from("."))
}

/// Pasta onde o app guarda as ferramentas e as configurações.
///
/// A variável YTDLP_GUI_DIR troca essa pasta: serve para testar a primeira abertura sem mexer
/// nas ferramentas de verdade.
pub fn app_data_dir() -> PathBuf {
    if let Some(dir) = env::var_os("YTDLP_GUI_DIR") {
        return PathBuf::from(dir);
    }
    let (variable, default) = match OS {
        "windows" => ("LOCALAPPDATA", "AppData/Local"),
        "macos" => ("", "Library/Application Support"), // no Mac, a pasta é sempre a mesma
        _ => ("XDG_DATA_HOME", ".local/share"),
    };
    let base = env::var_os(variable).map_or_else(|| home_dir().join(default), PathBuf::from);
    base.join("YT-dlp-GUI")
}

fn bin_dir() -> PathBuf {
    app_data_dir().join("bin")
}

/// Uma pasta temporária que se apaga sozinha.
///
/// Em Rust, o `Drop` (lá embaixo) roda quando a variável sai de cena, seja por sucesso, erro ou
/// cancelamento. Não dá para esquecer.
pub struct TempDir(PathBuf);

impl TempDir {
    pub fn create(parent: &Path, prefix: &str) -> io::Result<Self> {
        fs::create_dir_all(parent)?;
        // O relógio e o número do processo dão um nome curto que não se repete
        let nanos = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_nanos();
        let id = (nanos / 100) as u32 ^ std::process::id().rotate_left(16);
        let path = parent.join(format!("{prefix}{id:08x}"));
        fs::create_dir(&path)?;
        Ok(Self(path))
    }

    pub fn path(&self) -> &Path {
        &self.0
    }

    /// No Windows, marca a pasta como oculta. No Mac e no Linux, o ponto no nome já esconde.
    pub fn hide(&self) {
        #[cfg(windows)]
        {
            use windows::Win32::Storage::FileSystem::{FILE_ATTRIBUTE_HIDDEN, SetFileAttributesW};
            // `unsafe`: chamada direta ao Windows, que o Rust não tem como conferir
            let _ =
                unsafe { SetFileAttributesW(&windows::core::HSTRING::from(self.0.as_path()), FILE_ATTRIBUTE_HIDDEN) };
        }
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        for _ in 0..6 {
            // No Windows, um arquivo pode ficar preso por um instante
            if fs::remove_dir_all(&self.0).is_ok() || !self.0.exists() {
                return;
            }
            thread::sleep(Duration::from_millis(500));
        }
    }
}

/// Apaga sobras de quando o app ou o computador foi desligado no meio de algo: as pastas de
/// `parent` com esse começo de nome e mais de 24 horas.
pub fn remove_old_folders(parent: &Path, prefix: &str) {
    const DAY: Duration = Duration::from_secs(24 * 3600);
    let Ok(entries) = fs::read_dir(parent) else { return };
    for entry in entries.flatten() {
        let is_ours = entry.file_name().to_string_lossy().starts_with(prefix);
        // (o metadata() daqui não segue atalhos: só pastas de verdade são apagadas)
        let is_old = entry.metadata().is_ok_and(|info| {
            info.is_dir() && info.modified().is_ok_and(|time| time.elapsed().is_ok_and(|age| age > DAY))
        });
        if is_ours && is_old {
            let _ = fs::remove_dir_all(entry.path());
        }
    }
}

/// Uma pasta temporária dentro da pasta do app.
fn private_temp() -> io::Result<TempDir> {
    let parent = app_data_dir().join("temp");
    remove_old_folders(&parent, "");
    TempDir::create(&parent, "")
}

// ---------------------------------------------------------------------------
// Processos
// ---------------------------------------------------------------------------
/// Prepara um comando para rodar sem abrir a janela preta do console no Windows.
pub fn quiet_command(program: impl AsRef<OsStr>) -> Command {
    let mut command = Command::new(program);
    command.stdin(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0); // permite encerrar o yt-dlp e o ffmpeg juntos
    }
    command
}

/// Prepara um comando do yt-dlp com uma pasta temporária própria, que deve existir até ele terminar.
///
/// A cada execução, o yt-dlp se descompacta (~30 MB) na pasta temporária e apaga tudo ao sair.
/// Mas, se for encerrado à força (cancelar), não dá tempo, e a sobra ficaria lá para sempre.
pub fn ytdlp_command(ytdlp: &Path) -> io::Result<(Command, TempDir)> {
    let temp = private_temp()?;
    let mut command = quiet_command(ytdlp);
    command
        .env("TMP", temp.path()) // TMP e TEMP valem no Windows
        .env("TEMP", temp.path())
        .env("TMPDIR", temp.path()) // no Mac e no Linux
        .env("DENO_DIR", temp.path().join("deno")); // cache do Deno
    Ok((command, temp))
}

/// Encerra um programa e tudo o que ele tiver aberto (ex.: o yt-dlp, o ffmpeg e o Deno).
fn kill_tree(pid: u32) {
    let mut command = quiet_command(if cfg!(windows) { "taskkill" } else { "kill" });
    if cfg!(windows) {
        command.args(["/T", "/F", "/PID", &pid.to_string()]);
    } else {
        command.args(["-TERM", "--", &format!("-{pid}")]); // o "-" pega o grupo inteiro
    }
    let _ = command.stdout(Stdio::null()).stderr(Stdio::null()).status();
}

/// Permite cancelar, a partir da tela, um programa que roda em outra thread. Os clones controlam o
/// mesmo programa.
#[derive(Clone, Default)]
pub struct Canceller(Arc<Mutex<CancelState>>);

#[derive(Default)]
struct CancelState {
    cancelled: bool,
    pid: Option<u32>, // o número do processo, enquanto ele roda
}

impl Canceller {
    pub fn cancel(&self) {
        let mut state = self.0.lock().unwrap();
        state.cancelled = true;
        if let Some(pid) = state.pid {
            thread::spawn(move || kill_tree(pid)); // demora um pouco: não trava a tela
        }
    }

    pub fn is_cancelled(&self) -> bool {
        self.0.lock().unwrap().cancelled
    }

    pub fn started(&self, pid: u32) {
        self.0.lock().unwrap().pid = Some(pid);
        if self.is_cancelled() {
            kill_tree(pid); // cancelou antes de o programa abrir
        }
    }

    pub fn finished(&self) {
        self.0.lock().unwrap().pid = None;
    }
}

/// Roda um comando até o fim e devolve o que ele escreveu, ou None se passar do tempo.
pub fn run_with_timeout(mut command: Command, timeout: Duration, canceller: &Canceller) -> io::Result<Option<Output>> {
    let child = command.stdout(Stdio::piped()).stderr(Stdio::piped()).spawn()?;
    let pid = child.id();
    canceller.started(pid);
    let (sender, receiver) = mpsc::channel();
    thread::spawn(move || sender.send(child.wait_with_output()));
    let output = receiver.recv_timeout(timeout);
    if output.is_err() {
        kill_tree(pid);
        let _ = receiver.recv_timeout(Duration::from_secs(10)); // espera fechar de fato
    }
    canceller.finished();
    output.ok().transpose()
}

// ---------------------------------------------------------------------------
// Rede
// ---------------------------------------------------------------------------
/// Abre um endereço da internet para leitura. Desiste se ficar 30 segundos sem resposta.
///
/// Tenta primeiro pelo IPv4: em algumas operadoras, o IPv6 é muito mais lento (em 12/2026, o
/// ffmpeg levou 9 minutos pelo IPv6 e 10 segundos pelo IPv4, na mesma casa). O IPv6 fica para
/// quando o IPv4 não funciona, porque há redes que só têm ele.
pub fn http_get(url: &str) -> Result<Response<Body>, ureq::Error> {
    match http_get_by(url, IpFamily::Ipv4Only) {
        // O site respondeu com um erro (ex.: 404): tentar por outro caminho não muda nada
        Err(error) if !matches!(error, ureq::Error::StatusCode(_)) => http_get_by(url, IpFamily::Any),
        result => result,
    }
}

fn http_get_by(url: &str, family: IpFamily) -> Result<Response<Body>, ureq::Error> {
    const LIMIT: Option<Duration> = Some(Duration::from_secs(30));
    ureq::get(url)
        .config()
        .ip_family(family)
        .user_agent("YT-dlp-GUI")
        .timeout_connect(LIMIT)
        .timeout_recv_response(LIMIT)
        .timeout_per_read(LIMIT) // vale para cada pedaço, não para o download inteiro
        .build()
        .call()
}

struct Downloaded {
    url: String, // o endereço final, depois dos redirecionamentos
    sha256: String,
}

/// Baixa para um arquivo, contando quantos bytes já vieram e o total (None se não souber).
fn download_file(url: &str, dest: &Path, on_progress: impl Fn(u64, Option<u64>)) -> Result<Downloaded> {
    let response = http_get(url)?;
    let url = response.get_uri().to_string();
    let body = response.into_body();
    let total = body.content_length();
    let mut reader = body.into_reader();
    let mut file = File::create(dest)?;
    let mut buffer = vec![0; 256 * 1024];
    let mut done = 0;
    let mut hasher = Sha256::new();
    loop {
        let count = reader.read(&mut buffer)?;
        if count == 0 {
            break;
        }
        file.write_all(&buffer[..count])?;
        hasher.update(&buffer[..count]);
        done += count as u64;
        on_progress(done, total);
    }
    if total.is_some_and(|total| done != total) {
        return Err("O download foi interrompido.".into());
    }
    let sha256 = hasher.finalize().iter().map(|byte| format!("{byte:02x}")).collect();
    Ok(Downloaded { url, sha256 })
}

/// O código SHA-256 que o site publica para um arquivo. Se ele chegou diferente, o código muda.
fn published_sha256(checksums_url: &str, file: &str) -> Option<String> {
    let text = http_get(checksums_url).ok()?.body_mut().read_to_string().ok()?;
    find_sha256(&text, file)
}

/// Acha o código na lista do site. Se só houver um, é ele; senão, é o da linha com o nome do arquivo.
fn find_sha256(list: &str, file: &str) -> Option<String> {
    let codes = |text| {
        str::split_whitespace(text).filter(|word| word.len() == 64 && word.bytes().all(|b| b.is_ascii_hexdigit()))
    };
    let text = if codes(list).count() == 1 {
        list
    } else {
        list.lines().find(|line| line.split_whitespace().last() == Some(file))?
    };
    codes(text).next().map(str::to_lowercase)
}

// ---------------------------------------------------------------------------
// Instalação
// ---------------------------------------------------------------------------
/// Algo que o app baixa.
struct Component {
    name: &'static str,
    programs: &'static [&'static str], // os executáveis, sem o ".exe"
    urls: Vec<String>,
    checksums: Option<String>, // onde estão os códigos SHA-256 (None = no endereço final + ".sha256")
}

fn ytdlp() -> Component {
    let file = match (OS, IS_ARM) {
        ("windows", _) => "yt-dlp.exe",
        ("macos", _) => "yt-dlp_macos",
        (_, true) => "yt-dlp_linux_aarch64",
        _ => "yt-dlp_linux",
    };
    let base = "https://github.com/yt-dlp/yt-dlp/releases/latest/download";
    Component {
        name: "yt-dlp",
        programs: &["yt-dlp"],
        urls: vec![format!("{base}/{file}")],
        checksums: Some(format!("{base}/SHA2-256SUMS")),
    }
}

fn deno() -> Component {
    let system = match OS {
        "windows" => "x86_64-pc-windows-msvc".to_string(),
        "macos" => format!("{ARCH}-apple-darwin"),
        _ => format!("{ARCH}-unknown-linux-gnu"),
    };
    let url = format!("https://github.com/denoland/deno/releases/latest/download/deno-{system}.zip");
    let checksums = Some(format!("{url}.sha256sum"));
    Component { name: "Deno", programs: &["deno"], urls: vec![url], checksums }
}

fn ffmpeg() -> Component {
    let (urls, checksums) = match OS {
        "windows" => (vec!["https://www.gyan.dev/ffmpeg/builds/ffmpeg-release-essentials.zip".to_string()], None),
        "macos" => {
            let arch = if IS_ARM { "arm64" } else { "amd64" };
            let base = format!("https://ffmpeg.martin-riedl.de/redirect/latest/macos/{arch}/release");
            (vec![format!("{base}/ffmpeg.zip"), format!("{base}/ffprobe.zip")], None)
        }
        _ => {
            let arch = if IS_ARM { "linuxarm64" } else { "linux64" };
            let base = "https://github.com/yt-dlp/FFmpeg-Builds/releases/download/latest";
            let file = format!("{base}/ffmpeg-master-latest-{arch}-gpl.tar.xz");
            (vec![file], Some(format!("{base}/checksums.sha256")))
        }
    };
    Component { name: "ffmpeg", programs: &["ffmpeg", "ffprobe"], urls, checksums }
}

/// Onde fica um executável na pasta do app (ex.: "deno" -> ...\bin\deno.exe).
fn program_path(name: &str) -> PathBuf {
    bin_dir().join(format!("{name}{EXE}"))
}

/// Baixa um componente e põe os executáveis dele na pasta do app.
///
/// Prepara tudo numa pasta temporária: se algo falhar no meio, não fica um executável pela metade
/// na pasta final.
fn install(component: &Component, report: Reporter) -> Result<()> {
    let Component { name, programs, urls, checksums } = component;
    let programs: Vec<String> = programs.iter().map(|program| format!("{program}{EXE}")).collect();
    let temp = private_temp()?;
    let ready = temp.path().join("prontos");
    fs::create_dir(&ready)?;

    for (index, url) in urls.iter().enumerate() {
        let file_name = url.rsplit('/').next().unwrap_or("arquivo");
        let file = temp.path().join(file_name);
        report(&format!("Baixando o {name}…"), None);
        let downloaded = download_file(url, &file, |done, total| {
            let mb = |bytes: u64| bytes / 1_000_000;
            match total {
                Some(total) => report(
                    &format!("Baixando o {name}… {} de {} MB", mb(done), mb(total)),
                    Some((index as f64 + done as f64 / total as f64) / urls.len() as f64),
                ),
                None => report(&format!("Baixando o {name}… {} MB", mb(done)), None),
            }
        })?;
        // Se o site mudar a lista de lugar, segue sem conferir: é melhor do que o app parar de
        // funcionar. O teste installs_everything, no GitHub, avisa se isso acontecer
        let checksums = checksums.clone().unwrap_or_else(|| format!("{}.sha256", downloaded.url));
        match published_sha256(&checksums, file_name) {
            Some(published) if published != downloaded.sha256 => {
                return Err(format!("O {name} chegou diferente do original.").into());
            }
            Some(_) => {}
            None => eprintln!("Sem o código SHA-256 do {name}: {checksums}"),
        }
        report(&format!("Extraindo o {name}…"), None);
        extract(&file, &ready, &programs)?;
    }

    if let Some(missing) = programs.iter().find(|program| !ready.join(program).exists()) {
        return Err(format!("Não encontrei {missing} no arquivo baixado.").into());
    }
    fs::create_dir_all(bin_dir())?;
    for program in &programs {
        let source = ready.join(program);
        #[cfg(unix)] // no Mac e no Linux, um arquivo só roda se tiver permissão
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&source, fs::Permissions::from_mode(0o755))?;
        }
        fs::rename(source, bin_dir().join(program))?;
    }
    Ok(())
}

/// Tira do arquivo baixado só os executáveis que queremos, ignorando as pastas.
fn extract(file: &Path, dest: &Path, programs: &[String]) -> Result<()> {
    let save = |path: &Path, content: &mut dyn Read| -> io::Result<()> {
        if let Some(program) = programs.iter().find(|program| path.file_name() == Some(OsStr::new(program))) {
            io::copy(content, &mut File::create(dest.join(program))?)?;
        }
        Ok(())
    };
    match file.extension().and_then(OsStr::to_str) {
        Some("zip") => {
            let mut zip = zip::ZipArchive::new(File::open(file)?)?;
            for index in 0..zip.len() {
                let mut item = zip.by_index(index)?;
                if item.is_file() {
                    let path = PathBuf::from(&*item.name()?);
                    save(&path, &mut item)?;
                }
            }
        }
        #[cfg(any(target_os = "linux", test))] // só o ffmpeg do Linux vem assim
        Some("xz") => {
            let xz = lzma_rust2::XzReader::new(io::BufReader::new(File::open(file)?), true);
            for item in tar::Archive::new(xz).entries()? {
                let mut item = item?;
                if item.header().entry_type().is_file() {
                    let path = item.path()?.into_owned();
                    save(&path, &mut item)?;
                }
            }
        }
        _ => fs::rename(file, dest.join(&programs[0]))?, // o yt-dlp já vem pronto
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Preparação geral
// ---------------------------------------------------------------------------
/// Pasta com o ffmpeg e o ffprobe: a do app ou uma já instalada no sistema.
fn find_ffmpeg() -> Option<PathBuf> {
    let path = env::var_os("PATH").unwrap_or_default();
    // Apps abertos pelo Finder não herdam o PATH do terminal, então olhamos os lugares comuns
    let extra: &[&str] = if cfg!(windows) { &[] } else { &["/opt/homebrew/bin", "/usr/local/bin", "/usr/bin"] };
    std::iter::once(bin_dir())
        .chain(env::split_paths(&path))
        .chain(extra.iter().map(PathBuf::from))
        .find(|dir| dir.join(format!("ffmpeg{EXE}")).is_file() && dir.join(format!("ffprobe{EXE}")).is_file())
}

/// Garante que todas as ferramentas existem, baixando o que faltar.
pub fn ensure_tools(report: Reporter) -> Result<Tools> {
    let (yt_dlp, deno_exe) = (program_path("yt-dlp"), program_path("deno"));
    if !yt_dlp.exists() {
        install(&ytdlp(), report)?;
    }
    if !deno_exe.exists() {
        install(&deno(), report)?;
    }
    if find_ffmpeg().is_none() {
        install(&ffmpeg(), report)?;
    }
    let ffmpeg_dir = find_ffmpeg().ok_or("Não encontrei o ffmpeg depois de baixar.")?;
    Ok(Tools { ytdlp: yt_dlp, ffmpeg_dir, deno: deno_exe })
}

/// Roda `yt-dlp -U`. Devolve true se deu certo (mesmo que já estivesse atualizado).
pub fn update_ytdlp(ytdlp: &Path) -> bool {
    let Ok((mut command, _temp)) = ytdlp_command(ytdlp) else { return false };
    command.arg("-U");
    matches!(run_with_timeout(command, Duration::from_secs(120), &Canceller::default()), Ok(Some(output)) if output.status.success())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp() -> TempDir {
        TempDir::create(&env::temp_dir(), "teste-ferramentas-").unwrap()
    }

    #[test]
    fn extracts_only_what_we_want() {
        let temp = temp();
        let wanted = ["ffmpeg".to_string(), "ffprobe".to_string()];
        let files =
            [("pasta/bin/ffmpeg", "um"), ("pasta/ffprobe", "dois"), ("pasta/ffplay", "não"), ("../fora", "não")];

        let zip_file = temp.path().join("a.zip");
        let mut zip = zip::ZipWriter::new(File::create(&zip_file).unwrap());
        for (name, text) in files {
            zip.start_file(name, zip::write::SimpleFileOptions::default()).unwrap();
            zip.write_all(text.as_bytes()).unwrap();
        }
        zip.finish().unwrap();

        let tar_file = temp.path().join("a.tar.xz");
        let xz = lzma_rust2::XzWriter::new(File::create(&tar_file).unwrap(), Default::default()).unwrap();
        let mut tar = tar::Builder::new(xz);
        for (name, text) in &files[..3] {
            let mut header = tar::Header::new_gnu();
            header.set_size(text.len() as u64);
            tar.append_data(&mut header, name, text.as_bytes()).unwrap();
        }
        tar.into_inner().unwrap().finish().unwrap();

        for archive in [zip_file, tar_file] {
            let dest = archive.with_extension("saida");
            fs::create_dir(&dest).unwrap();
            extract(&archive, &dest, &wanted).unwrap();
            assert_eq!(fs::read_to_string(dest.join("ffmpeg")).unwrap(), "um");
            assert_eq!(fs::read_to_string(dest.join("ffprobe")).unwrap(), "dois");
            assert_eq!(fs::read_dir(&dest).unwrap().count(), 2);
        }
    }

    #[test]
    fn removes_only_old_folders_of_ours() {
        let temp = temp();
        let two_days_ago = SystemTime::now() - Duration::from_secs(48 * 3600);
        for name in [".app-velha", ".app-nova", "do-usuario"] {
            fs::create_dir(temp.path().join(name)).unwrap();
        }
        for name in [".app-velha", "do-usuario"] {
            #[allow(unused_mut)]
            let mut options = File::options();
            #[cfg(windows)]
            {
                use std::os::windows::fs::OpenOptionsExt;
                options.write(true).custom_flags(0x0200_0000); // necessário para abrir uma pasta
            }
            #[cfg(unix)]
            options.read(true);
            options.open(temp.path().join(name)).unwrap().set_modified(two_days_ago).unwrap();
        }
        remove_old_folders(temp.path(), ".app-");
        let exists = |name: &str| temp.path().join(name).exists();
        assert!(!exists(".app-velha") && exists(".app-nova") && exists("do-usuario"));
    }

    #[test]
    fn finds_the_published_code() {
        let (a, b) = ("a1".repeat(32), "b2".repeat(32));
        let list = format!("{a}  yt-dlp\n{b}  yt-dlp.exe\n");
        assert_eq!(find_sha256(&list, "yt-dlp.exe"), Some(b.clone()));
        assert_eq!(find_sha256(&list, "outro"), None);
        assert_eq!(find_sha256(&a, "qualquer"), Some(a)); // o arquivo só tem o código
        let windows = format!("Algorithm : SHA256\r\nHash      : {}\r\nPath      : C:\\deno.zip", b.to_uppercase());
        assert_eq!(find_sha256(&windows, "deno.zip"), Some(b));
        assert_eq!(find_sha256("<html>não achei</html>", "deno.zip"), None);
    }

    /// Um programa que demora 30 segundos.
    fn slow_command() -> Command {
        let mut slow = quiet_command(if cfg!(windows) { "ping" } else { "sleep" });
        slow.args(if cfg!(windows) { &["-n", "30", "127.0.0.1"][..] } else { &["30"] });
        slow
    }

    #[test]
    fn stops_when_cancelled() {
        let start = std::time::Instant::now();
        let canceller = Canceller::default();
        let clone = canceller.clone();
        thread::spawn(move || {
            thread::sleep(Duration::from_millis(300));
            clone.cancel();
        });
        for _ in 0..2 {
            // na segunda vez, já começa cancelado
            let output = run_with_timeout(slow_command(), Duration::from_secs(20), &canceller).unwrap();
            assert!(output.is_some_and(|output| !output.status.success()));
        }
        assert!(start.elapsed() < Duration::from_secs(15));
    }

    #[test]
    fn gives_up_when_it_takes_too_long() {
        let slow = slow_command();
        let start = std::time::Instant::now();
        assert!(run_with_timeout(slow, Duration::from_millis(300), &Canceller::default()).unwrap().is_none());
        assert!(start.elapsed() < Duration::from_secs(10));
    }

    /// Os sites continuam publicando os códigos SHA-256 onde o app procura?
    #[test]
    #[ignore = "usa a internet"]
    fn sites_publish_the_codes() {
        for Component { name, urls, checksums, .. } in [ytdlp(), deno(), ffmpeg()] {
            for url in urls {
                let final_url = || http_get(&url).unwrap().get_uri().to_string();
                let checksums = checksums.clone().unwrap_or_else(|| format!("{}.sha256", final_url()));
                let found = published_sha256(&checksums, url.rsplit('/').next().unwrap());
                assert!(found.is_some(), "sem o código SHA-256 do {name}: {checksums}");
            }
        }
    }

    /// Um arquivo qualquer com o código de outro: tem que ser recusado.
    #[test]
    #[ignore = "usa a internet"]
    fn refuses_a_changed_file() {
        assert!(env::var_os("YTDLP_GUI_DIR").is_some(), "defina YTDLP_GUI_DIR, para não mexer na pasta de verdade");
        let code = deno().checksums.unwrap();
        let fake = Component { name: "teste", programs: &["teste"], urls: vec![code.clone()], checksums: Some(code) };
        let error = install(&fake, &|_, _| {}).unwrap_err().to_string();
        assert_eq!(error, "O teste chegou diferente do original.");
        assert!(!program_path("teste").exists());
    }

    /// Baixa tudo de verdade (~250 MB) e confere se cada ferramenta roda. Só roda quando pedido:
    /// YTDLP_GUI_DIR=<pasta de teste> cargo test -- --ignored --nocapture
    #[test]
    #[ignore = "baixa ~250 MB"]
    fn installs_everything() {
        assert!(env::var_os("YTDLP_GUI_DIR").is_some(), "defina YTDLP_GUI_DIR, para não mexer na pasta de verdade");
        let report: Reporter = &|text, fraction| {
            if fraction.is_none() {
                println!("{text}");
            }
        };
        for component in [ytdlp(), deno(), ffmpeg()] {
            install(&component, report).unwrap();
        }
        let tools = ensure_tools(report).unwrap();
        assert_eq!(tools.ffmpeg_dir, bin_dir()); // a pasta do app vem antes da do sistema

        let ffmpeg = tools.ffmpeg_dir.join(format!("ffmpeg{EXE}"));
        let ffprobe = tools.ffmpeg_dir.join(format!("ffprobe{EXE}"));
        for (program, option) in
            [(&tools.ytdlp, "--version"), (&tools.deno, "--version"), (&ffmpeg, "-version"), (&ffprobe, "-version")]
        {
            let mut command = quiet_command(program);
            command.arg(option);
            let output = run_with_timeout(command, Duration::from_secs(60), &Canceller::default())
                .unwrap()
                .expect("demorou demais");
            assert!(output.status.success(), "{} não rodou", program.display());
            println!("{}", String::from_utf8_lossy(&output.stdout).lines().next().unwrap_or(""));
        }
        let updated = update_ytdlp(&tools.ytdlp);
        println!("atualização do yt-dlp: {updated}");
        // No GitHub Actions, a API do GitHub às vezes recusa a consulta por excesso de uso
        assert!(updated || env::var_os("CI").is_some());
        assert_eq!(fs::read_dir(app_data_dir().join("temp")).unwrap().count(), 0, "sobrou lixo");
    }
}
