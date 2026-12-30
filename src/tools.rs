//! Ferramentas externas: o yt-dlp, o ffmpeg e o Deno.
//!
//! Por enquanto, só encontra o que a versão em Python já baixou. Baixar, extrair e atualizar
//! entram na etapa 2 (docs/migracao-rust.md).

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use std::{env, fs, thread};

const EXE: &str = env::consts::EXE_SUFFIX; // ".exe" no Windows, "" nos outros

#[derive(Clone)]
pub struct Tools {
    pub ytdlp: PathBuf,
    pub ffmpeg_dir: PathBuf,
    pub deno: PathBuf,
}

pub fn home_dir() -> PathBuf {
    env::home_dir().unwrap_or_else(|| PathBuf::from("."))
}

/// A mesma pasta da versão em Python, para aproveitar as ferramentas e as configurações.
pub fn app_data_dir() -> PathBuf {
    let base = if cfg!(windows) {
        env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(|| home_dir().join("AppData/Local"))
    } else if cfg!(target_os = "macos") {
        home_dir().join("Library/Application Support")
    } else {
        env::var_os("XDG_DATA_HOME").map(PathBuf::from).unwrap_or_else(|| home_dir().join(".local/share"))
    };
    base.join("YT-dlp-GUI")
}

/// Devolve None se faltar alguma ferramenta.
pub fn find_tools() -> Option<Tools> {
    let bin = app_data_dir().join("bin");
    let ytdlp = bin.join(format!("yt-dlp{EXE}"));
    let deno = bin.join(format!("deno{EXE}"));

    // O ffmpeg pode estar na pasta do app ou já instalado no sistema (PATH)
    let path = env::var_os("PATH").unwrap_or_default();
    let ffmpeg_dir = std::iter::once(bin)
        .chain(env::split_paths(&path))
        .find(|dir| dir.join(format!("ffmpeg{EXE}")).exists() && dir.join(format!("ffprobe{EXE}")).exists())?;

    (ytdlp.exists() && deno.exists()).then_some(Tools { ytdlp, ffmpeg_dir, deno })
}

/// Prepara um comando para rodar sem abrir a janela preta do console no Windows.
pub fn quiet_command(program: impl AsRef<std::ffi::OsStr>) -> Command {
    #[allow(unused_mut)] // só é alterado no Windows
    let mut command = Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0); // permite cancelar o yt-dlp e o ffmpeg juntos
    }
    command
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
    pub fn create(parent: &Path, prefix: &str) -> std::io::Result<Self> {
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

/// Pasta temporária só do yt-dlp (ele se descompacta nela). Veja private_temp() no tools.py.
pub fn private_temp() -> std::io::Result<TempDir> {
    TempDir::create(&app_data_dir().join("temp"), "")
}

/// Faz o yt-dlp e o Deno usarem a pasta temporária dada.
pub fn use_temp(command: &mut Command, temp: &TempDir) {
    command
        .env("TMP", temp.path())
        .env("TEMP", temp.path())
        .env("TMPDIR", temp.path())
        .env("DENO_DIR", temp.path().join("deno"));
}
