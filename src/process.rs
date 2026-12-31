//! Programas externos: abrir sem a janela preta, esperar com limite de tempo e cancelar.

use std::ffi::OsStr;
use std::process::{Command, Output, Stdio};
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;
use std::{io, thread};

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

#[cfg(test)]
mod tests {
    use super::*;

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
}
