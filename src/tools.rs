//! Ferramentas externas: encontra, baixa e atualiza o yt-dlp, o ffmpeg e o Deno.
//!
//! - yt-dlp: faz o download em si
//! - ffmpeg/ffprobe: juntam vídeo e áudio e convertem formatos
//! - Deno: roda o JavaScript do player do YouTube, que libera o endereço do vídeo
//!
//! Tudo fica numa pasta do próprio app (veja app_data_dir), então o usuário não precisa
//! instalar nem organizar nada.

use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::mpsc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use std::{env, thread};

use ureq::config::IpFamily;

const EXE: &str = env::consts::EXE_SUFFIX; // ".exe" no Windows, "" nos outros
const IS_ARM: bool = cfg!(target_arch = "aarch64");

const YTDLP_URL: &str = "https://github.com/yt-dlp/yt-dlp/releases/latest/download/";
const DENO_URL: &str = "https://github.com/denoland/deno/releases/latest/download/";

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
    let base = if cfg!(windows) {
        env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(|| home_dir().join("AppData/Local"))
    } else if cfg!(target_os = "macos") {
        home_dir().join("Library/Application Support")
    } else {
        env::var_os("XDG_DATA_HOME").map(PathBuf::from).unwrap_or_else(|| home_dir().join(".local/share"))
    };
    base.join("YT-dlp-GUI")
}

fn bin_dir() -> PathBuf {
    app_data_dir().join("bin")
}

/// Um nome curto que não se repete, para as pastas temporárias.
fn unique_name() -> String {
    let nanos = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_nanos() as u64;
    format!("{:08x}", (nanos / 100) as u32 ^ std::process::id().rotate_left(16))
}

/// Uma pasta que se apaga sozinha.
///
/// No Python isso é o `with` / `try...finally`. Em Rust, o `Drop` (lá embaixo) roda quando
/// a variável sai de cena, seja por sucesso, erro ou cancelamento. Não dá para esquecer.
pub struct TempDir(PathBuf);

impl TempDir {
    pub fn create(parent: &Path, prefix: &str) -> io::Result<Self> {
        fs::create_dir_all(parent)?;
        let path = parent.join(format!("{prefix}{}", unique_name()));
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
            use std::os::windows::ffi::OsStrExt;
            use windows_sys::Win32::Storage::FileSystem::{FILE_ATTRIBUTE_HIDDEN, SetFileAttributesW};
            let wide: Vec<u16> = self.0.as_os_str().encode_wide().chain([0]).collect();
            // `unsafe`: chamada direta ao Windows, que o Rust não tem como conferir
            unsafe { SetFileAttributesW(wide.as_ptr(), FILE_ATTRIBUTE_HIDDEN) };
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

/// Uma pasta temporária dentro da pasta do app, apagada no fim.
///
/// A cada execução, o yt-dlp se descompacta (~30 MB) na pasta temporária e apaga tudo ao sair.
/// Mas, se for encerrado à força (cancelar), não dá tempo, e a sobra ficaria lá para sempre.
/// Por isso, toda execução dele usa uma pasta destas (veja use_temp).
pub fn private_temp() -> io::Result<TempDir> {
    let parent = app_data_dir().join("temp");
    remove_old_folders(&parent, "");
    TempDir::create(&parent, "")
}

/// Faz o yt-dlp e o Deno usarem a pasta temporária dada.
pub fn use_temp(command: &mut Command, temp: &TempDir) {
    command
        .env("TMP", temp.path()) // TMP e TEMP valem no Windows
        .env("TEMP", temp.path())
        .env("TMPDIR", temp.path()) // no Mac e no Linux
        .env("DENO_DIR", temp.path().join("deno")); // cache do Deno
}

// ---------------------------------------------------------------------------
// Processos
// ---------------------------------------------------------------------------
/// Prepara um comando para rodar sem abrir a janela preta do console no Windows.
pub fn quiet_command(program: impl AsRef<std::ffi::OsStr>) -> Command {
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

/// Encerra um programa e tudo o que ele tiver aberto (ex.: o yt-dlp, o ffmpeg e o Deno).
pub fn kill_tree(pid: u32) {
    let mut command = if cfg!(windows) {
        let mut command = quiet_command("taskkill");
        command.args(["/T", "/F", "/PID", &pid.to_string()]);
        command
    } else {
        let mut command = quiet_command("kill");
        command.args(["-TERM", "--", &format!("-{pid}")]); // o "-" pega o grupo inteiro
        command
    };
    let _ = command.stdout(Stdio::null()).stderr(Stdio::null()).status();
}

/// Roda um comando até o fim e devolve o que ele escreveu, ou None se passar do tempo.
pub fn run_with_timeout(mut command: Command, timeout: Duration) -> io::Result<Option<Output>> {
    let child = command.stdout(Stdio::piped()).stderr(Stdio::piped()).spawn()?;
    let pid = child.id();
    let (sender, receiver) = mpsc::channel();
    thread::spawn(move || sender.send(child.wait_with_output()));
    match receiver.recv_timeout(timeout) {
        Ok(output) => output.map(Some),
        Err(_) => {
            kill_tree(pid);
            let _ = receiver.recv_timeout(Duration::from_secs(10)); // espera fechar de fato
            Ok(None)
        }
    }
}

// ---------------------------------------------------------------------------
// Rede
// ---------------------------------------------------------------------------
/// Abre um endereço da internet para leitura. Desiste se ficar 30 segundos sem resposta.
///
/// Tenta primeiro pelo IPv4: em algumas operadoras, o IPv6 é muito mais lento (em 12/2026, o
/// ffmpeg levou 9 minutos pelo IPv6 e 10 segundos pelo IPv4, na mesma casa). O IPv6 fica para
/// quando o IPv4 não funciona, porque há redes que só têm ele.
pub fn http_get(url: &str) -> Result<ureq::Body, ureq::Error> {
    match http_get_by(url, IpFamily::Ipv4Only) {
        // O site respondeu com um erro (ex.: 404): tentar por outro caminho não muda nada
        Err(error) if !matches!(error, ureq::Error::StatusCode(_)) => http_get_by(url, IpFamily::Any),
        result => result,
    }
}

fn http_get_by(url: &str, family: IpFamily) -> Result<ureq::Body, ureq::Error> {
    const LIMIT: Option<Duration> = Some(Duration::from_secs(30));
    let response = ureq::get(url)
        .config()
        .ip_family(family)
        .user_agent("YT-dlp-GUI")
        .timeout_connect(LIMIT)
        .timeout_recv_response(LIMIT)
        .timeout_per_read(LIMIT) // vale para cada pedaço, não para o download inteiro
        .build()
        .call()?;
    Ok(response.into_body())
}

/// Baixa para um arquivo, contando quantos bytes já vieram e o total (None se não souber).
fn download_file(url: &str, dest: &Path, on_progress: impl Fn(u64, Option<u64>)) -> Result<(), String> {
    let body = http_get(url).map_err(|e| e.to_string())?;
    let total = body.content_length();
    let mut reader = body.into_reader();
    let mut file = File::create(dest).map_err(|e| e.to_string())?;
    let mut buffer = vec![0; 256 * 1024];
    let mut done = 0;
    loop {
        let count = reader.read(&mut buffer).map_err(|e| e.to_string())?;
        if count == 0 {
            break;
        }
        file.write_all(&buffer[..count]).map_err(|e| e.to_string())?;
        done += count as u64;
        on_progress(done, total);
    }
    match total {
        Some(total) if done != total => Err("O download foi interrompido.".into()),
        _ => Ok(()),
    }
}

// ---------------------------------------------------------------------------
// Extração
// ---------------------------------------------------------------------------
/// Tira só os executáveis que queremos de dentro do .zip ou .tar.xz, ignorando as pastas.
fn extract(archive: &Path, dest: &Path, wanted: &[String]) -> Result<(), String> {
    let file = File::open(archive).map_err(|e| e.to_string())?;
    if archive.extension().is_some_and(|extension| extension == "zip") {
        extract_zip(file, dest, wanted)
    } else {
        extract_tar_xz(file, dest, wanted)
    }
}

/// O nome do arquivo, se for um dos que queremos.
fn wanted_name<'a>(path: &Path, wanted: &'a [String]) -> Option<&'a String> {
    let name = path.file_name()?.to_str()?;
    wanted.iter().find(|item| *item == name)
}

fn extract_zip(file: File, dest: &Path, wanted: &[String]) -> Result<(), String> {
    let mut zip = zip::ZipArchive::new(file).map_err(|e| e.to_string())?;
    for index in 0..zip.len() {
        let mut item = zip.by_index(index).map_err(|e| e.to_string())?;
        if !item.is_file() {
            continue;
        }
        let path = item.name().map_err(|e| e.to_string())?.into_owned();
        if let Some(name) = wanted_name(Path::new(&path), wanted) {
            let mut out = File::create(dest.join(name)).map_err(|e| e.to_string())?;
            io::copy(&mut item, &mut out).map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

#[cfg(any(target_os = "linux", test))]
fn extract_tar_xz(file: File, dest: &Path, wanted: &[String]) -> Result<(), String> {
    let xz = lzma_rust2::XzReader::new(io::BufReader::new(file), true);
    let mut tar = tar::Archive::new(xz);
    for item in tar.entries().map_err(|e| e.to_string())? {
        let mut item = item.map_err(|e| e.to_string())?;
        if !item.header().entry_type().is_file() {
            continue;
        }
        let path = item.path().map_err(|e| e.to_string())?.into_owned();
        if let Some(name) = wanted_name(&path, wanted) {
            let mut out = File::create(dest.join(name)).map_err(|e| e.to_string())?;
            io::copy(&mut item, &mut out).map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

#[cfg(not(any(target_os = "linux", test)))]
fn extract_tar_xz(_file: File, _dest: &Path, _wanted: &[String]) -> Result<(), String> {
    Err("Só o Linux usa .tar.xz.".into())
}

// ---------------------------------------------------------------------------
// Instalação
// ---------------------------------------------------------------------------
/// Leva o arquivo pronto para a pasta das ferramentas, com permissão para rodar.
fn put_in_place(source: &Path, dest: &Path) -> Result<(), String> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(source, fs::Permissions::from_mode(0o755)).map_err(|e| e.to_string())?;
    }
    fs::create_dir_all(bin_dir()).map_err(|e| e.to_string())?;
    fs::rename(source, dest).map_err(|e| e.to_string())
}

fn ytdlp_path() -> PathBuf {
    bin_dir().join(format!("yt-dlp{EXE}"))
}

fn deno_path() -> PathBuf {
    bin_dir().join(format!("deno{EXE}"))
}

fn install_ytdlp(report: Reporter) -> Result<(), String> {
    let asset = if cfg!(windows) {
        "yt-dlp.exe"
    } else if cfg!(target_os = "macos") {
        "yt-dlp_macos"
    } else if IS_ARM {
        "yt-dlp_linux_aarch64"
    } else {
        "yt-dlp_linux"
    };
    report("Baixando o yt-dlp…", Some(0.0));
    let temp = private_temp().map_err(|e| e.to_string())?;
    let file = temp.path().join("yt-dlp");
    download_file(&format!("{YTDLP_URL}{asset}"), &file, |done, total| {
        report("Baixando o yt-dlp…", total.map(|total| done as f64 / total as f64));
    })?;
    put_in_place(&file, &ytdlp_path())
}

fn install_deno(report: Reporter) -> Result<(), String> {
    let arch = if IS_ARM { "aarch64" } else { "x86_64" };
    let asset = if cfg!(windows) {
        "deno-x86_64-pc-windows-msvc.zip".to_string()
    } else if cfg!(target_os = "macos") {
        format!("deno-{arch}-apple-darwin.zip")
    } else {
        format!("deno-{arch}-unknown-linux-gnu.zip")
    };
    install_from_archives("Deno", &[format!("{DENO_URL}{asset}")], &[format!("deno{EXE}")], report)
}

fn install_ffmpeg(report: Reporter) -> Result<(), String> {
    let archives = if cfg!(windows) {
        vec!["https://www.gyan.dev/ffmpeg/builds/ffmpeg-release-essentials.zip".to_string()]
    } else if cfg!(target_os = "macos") {
        let arch = if IS_ARM { "arm64" } else { "amd64" };
        let base = format!("https://ffmpeg.martin-riedl.de/redirect/latest/macos/{arch}/release");
        vec![format!("{base}/ffmpeg.zip"), format!("{base}/ffprobe.zip")]
    } else {
        let arch = if IS_ARM { "linuxarm64" } else { "linux64" };
        let base = "https://github.com/yt-dlp/FFmpeg-Builds/releases/download/latest";
        vec![format!("{base}/ffmpeg-master-latest-{arch}-gpl.tar.xz")]
    };
    install_from_archives("ffmpeg", &archives, &[format!("ffmpeg{EXE}"), format!("ffprobe{EXE}")], report)
}

/// Baixa os arquivos compactados, tira deles os executáveis `wanted` e põe na pasta do app.
///
/// Extrai primeiro numa pasta temporária: se algo falhar no meio, não fica um executável pela
/// metade na pasta final.
fn install_from_archives(name: &str, urls: &[String], wanted: &[String], report: Reporter) -> Result<(), String> {
    let temp = private_temp().map_err(|e| e.to_string())?;
    let extracted = temp.path().join("extraidos");
    fs::create_dir(&extracted).map_err(|e| e.to_string())?;

    for (index, url) in urls.iter().enumerate() {
        let archive = temp.path().join(url.rsplit('/').next().unwrap_or("arquivo"));
        report(&format!("Baixando o {name}…"), None);
        download_file(url, &archive, |done, total| {
            let mb = |bytes: u64| bytes / 1_000_000;
            match total {
                Some(total) => report(
                    &format!("Baixando o {name}… {} de {} MB", mb(done), mb(total)),
                    Some((index as f64 + done as f64 / total as f64) / urls.len() as f64),
                ),
                None => report(&format!("Baixando o {name}… {} MB", mb(done)), None),
            }
        })?;
        report(&format!("Extraindo o {name}…"), None);
        extract(&archive, &extracted, wanted)?;
    }

    if let Some(missing) = wanted.iter().find(|file| !extracted.join(file).exists()) {
        return Err(format!("Não encontrei {missing} no arquivo baixado."));
    }
    for file in wanted {
        put_in_place(&extracted.join(file), &bin_dir().join(file))?;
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
pub fn ensure_tools(report: Reporter) -> Result<Tools, String> {
    if !ytdlp_path().exists() {
        install_ytdlp(report)?;
    }
    if !deno_path().exists() {
        install_deno(report)?;
    }
    if find_ffmpeg().is_none() {
        install_ffmpeg(report)?;
    }
    let ffmpeg_dir = find_ffmpeg().ok_or("Não encontrei o ffmpeg depois de baixar.")?;
    Ok(Tools { ytdlp: ytdlp_path(), ffmpeg_dir, deno: deno_path() })
}

/// Roda `yt-dlp -U`. Devolve true se deu certo (mesmo que já estivesse atualizado).
pub fn update_ytdlp(ytdlp: &Path) -> bool {
    let Ok(temp) = private_temp() else { return false };
    let mut command = quiet_command(ytdlp);
    command.arg("-U");
    use_temp(&mut command, &temp);
    let output = run_with_timeout(command, Duration::from_secs(120));
    matches!(output, Ok(Some(output)) if output.status.success())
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
        let files = [("pasta/bin/ffmpeg", "um"), ("pasta/ffprobe", "dois"), ("pasta/ffplay", "não"), ("../fora", "não")];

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
    fn gives_up_when_it_takes_too_long() {
        let mut slow = quiet_command(if cfg!(windows) { "ping" } else { "sleep" });
        slow.args(if cfg!(windows) { &["-n", "30", "127.0.0.1"][..] } else { &["30"] });
        let start = std::time::Instant::now();
        assert!(run_with_timeout(slow, Duration::from_millis(300)).unwrap().is_none());
        assert!(start.elapsed() < Duration::from_secs(10));
    }

    /// Baixa tudo de verdade (~250 MB) e confere se cada ferramenta roda. Só roda quando pedido:
    /// YTDLP_GUI_DIR=<pasta de teste> cargo test installs_everything -- --ignored --nocapture
    #[test]
    #[ignore = "baixa ~250 MB"]
    fn installs_everything() {
        assert!(env::var_os("YTDLP_GUI_DIR").is_some(), "defina YTDLP_GUI_DIR, para não mexer na pasta de verdade");
        let report: Reporter = &|text, fraction| {
            if fraction.is_none() {
                println!("{text}");
            }
        };
        install_ytdlp(report).unwrap();
        install_deno(report).unwrap();
        install_ffmpeg(report).unwrap();
        let tools = ensure_tools(report).unwrap();
        assert_eq!(tools.ffmpeg_dir, bin_dir()); // a pasta do app vem antes da do sistema

        let ffmpeg = tools.ffmpeg_dir.join(format!("ffmpeg{EXE}"));
        let ffprobe = tools.ffmpeg_dir.join(format!("ffprobe{EXE}"));
        for (program, option) in [(&tools.ytdlp, "--version"), (&tools.deno, "--version"), (&ffmpeg, "-version"), (&ffprobe, "-version")] {
            let mut command = quiet_command(program);
            command.arg(option);
            let output = run_with_timeout(command, Duration::from_secs(60)).unwrap().expect("demorou demais");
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
