//! As pastas: a do usuário, a do app e as temporárias, que se apagam sozinhas.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use std::{env, fs, io, thread};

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
    let (variable, default) = match env::consts::OS {
        "windows" => ("LOCALAPPDATA", "AppData/Local"),
        "macos" => ("", "Library/Application Support"), // no Mac, a pasta é sempre a mesma
        _ => ("XDG_DATA_HOME", ".local/share"),
    };
    let base = env::var_os(variable).map_or_else(|| home_dir().join(default), PathBuf::from);
    base.join("YT-dlp-GUI")
}

/// Uma pasta temporária que se apaga sozinha.
///
/// Em Rust, o `Drop` (lá embaixo) roda quando a variável sai de cena, seja por sucesso, erro ou
/// cancelamento. Não dá para esquecer.
pub struct TempDir(PathBuf);

impl TempDir {
    pub fn create(parent: &Path, prefix: &str) -> io::Result<Self> {
        fs::create_dir_all(parent)?;
        // O relógio e o número do processo dão um nome curto que não se repete. O contador separa
        // duas pastas criadas no mesmo instante
        static COUNTER: AtomicU32 = AtomicU32::new(0);
        let nanos = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_nanos();
        let count = COUNTER.fetch_add(1, Ordering::Relaxed);
        let id = ((nanos / 100) as u32 ^ std::process::id().rotate_left(16)).wrapping_add(count);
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
pub fn private_temp() -> io::Result<TempDir> {
    let parent = app_data_dir().join("temp");
    remove_old_folders(&parent, "");
    TempDir::create(&parent, "")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs::File;

    #[test]
    fn removes_only_old_folders_of_ours() {
        let temp = TempDir::create(&env::temp_dir(), "teste-pastas-").unwrap();
        let two_days_ago = SystemTime::now() - Duration::from_secs(48 * 3600);
        for name in [".app-velha", ".app-nova", "do-usuario"] {
            fs::create_dir(temp.path().join(name)).unwrap();
        }
        for name in [".app-velha", "do-usuario"] {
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
    fn temporary_folders_never_share_a_name() {
        let parent = TempDir::create(&env::temp_dir(), "teste-nomes-").unwrap();
        let create = || (0..50).map(|_| TempDir::create(parent.path(), "").unwrap()).collect::<Vec<_>>();
        thread::scope(|scope| {
            let threads: Vec<_> = (0..4).map(|_| scope.spawn(create)).collect();
            threads.into_iter().for_each(|thread| drop(thread.join().unwrap()));
        });
    }
}
