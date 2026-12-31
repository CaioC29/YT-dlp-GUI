//! Ferramentas externas: encontra, baixa e atualiza o yt-dlp, o ffmpeg e o Deno.
//!
//! - yt-dlp: faz o download em si
//! - ffmpeg/ffprobe: juntam vídeo e áudio e convertem formatos
//! - Deno: roda o JavaScript do player do YouTube, que libera o endereço do vídeo
//!
//! Tudo fica numa pasta do próprio app (veja app_data_dir, no folders.rs), então o usuário não precisa
//! instalar nem organizar nada.

use std::env;
use std::ffi::OsStr;
use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use crate::Result;
use crate::folders::{TempDir, app_data_dir, private_temp};
use crate::net::{download_file, published_sha256};
use crate::process::{Canceller, quiet_command, run_with_timeout};

const EXE: &str = env::consts::EXE_SUFFIX; // ".exe" no Windows, "" nos outros
const OS: &str = env::consts::OS; // "windows", "macos" ou "linux"
const ARCH: &str = env::consts::ARCH; // "x86_64" ou "aarch64" (ARM)
const IS_ARM: bool = cfg!(target_arch = "aarch64");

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
// Instalação
// ---------------------------------------------------------------------------
fn bin_dir() -> PathBuf {
    app_data_dir().join("bin")
}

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
        match published_sha256(&checksums, file_name)? {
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
// Uso
// ---------------------------------------------------------------------------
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
    use crate::net::http_get;
    use std::io::Write;
    use ureq::ResponseExt;

    #[test]
    fn extracts_only_what_we_want() {
        let temp = TempDir::create(&env::temp_dir(), "teste-ferramentas-").unwrap();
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

    /// Os sites continuam publicando os códigos SHA-256 onde o app procura?
    #[test]
    #[ignore = "usa a internet"]
    fn sites_publish_the_codes() {
        for Component { name, urls, checksums, .. } in [ytdlp(), deno(), ffmpeg()] {
            for url in urls {
                let final_url = || http_get(&url).unwrap().get_uri().to_string();
                let checksums = checksums.clone().unwrap_or_else(|| format!("{}.sha256", final_url()));
                let found = published_sha256(&checksums, url.rsplit('/').next().unwrap()).unwrap();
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
