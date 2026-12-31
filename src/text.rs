//! Os textos que aparecem na tela: tempo, velocidade, pastas e erros explicados.

use std::path::{MAIN_SEPARATOR_STR as SEPARATOR, Path};

use crate::downloader::Progress;
use crate::folders::home_dir;

const PRIVATE: &str = "Este vídeo é privado.";
const UNAVAILABLE: &str = "Este vídeo não está disponível.";

pub fn shorten(text: &str, limit: usize) -> String {
    // Em Rust, cortar um texto por posição conta bytes, e "é" ocupa 2. Por isso o chars()
    if text.chars().count() <= limit {
        return text.to_string();
    }
    text.chars().take(limit - 1).chain(['…']).collect()
}

pub fn time(seconds: f64) -> String {
    let total = seconds as u64;
    let (h, m, s) = (total / 3600, total % 3600 / 60, total % 60);
    if h > 0 { format!("{h}:{m:02}:{s:02}") } else { format!("{m}:{s:02}") }
}

fn speed(bytes_per_second: f64) -> String {
    const KB: f64 = 1024.0;
    match bytes_per_second {
        speed if speed < KB => format!("{speed:.0} B/s"),
        speed if speed < KB * KB => format!("{:.0} KB/s", speed / KB),
        speed => format!("{:.1} MB/s", speed / KB / KB),
    }
}

/// "Título  ·  5.2 MB/s  ·  0:12 restantes"
pub fn progress(p: &Progress) -> String {
    let eta = p.eta.filter(|eta| *eta >= 1.0 && p.fraction.is_some_and(|fraction| fraction < 1.0));
    let parts = [
        Some(shorten(&p.title, 48)).filter(|title| !title.is_empty()),
        p.speed.map(speed),
        eta.map(|eta| format!("{} restantes", time(eta))),
    ];
    parts.into_iter().flatten().collect::<Vec<_>>().join("  ·  ")
}

/// Traduz os erros mais comuns do yt-dlp para algo que qualquer pessoa entenda.
pub fn friendly_error(message: &str) -> String {
    const KNOWN: &[(&[&str], &str)] = &[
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
        (
            &["getaddrinfo", "timed out", "urlopen error", "connection", "network is unreachable"],
            "Não consegui me conectar. Verifique sua internet.",
        ),
        (&["no space left"], "Não há espaço suficiente no disco."),
        (&["permission denied"], "Sem permissão para salvar na pasta escolhida."),
    ];
    let lower = message.to_lowercase();
    match KNOWN.iter().find(|(clues, _)| clues.iter().any(|clue| lower.contains(clue))) {
        Some((_, text)) => text.to_string(),
        None => format!("O yt-dlp respondeu: {}", shorten(message.trim(), 220)),
    }
}

/// Explica os vídeos da playlist que não vieram (vazio se vieram todos).
pub fn failures(failures: &[String]) -> String {
    // São vídeos que o YouTube não entrega para ninguém?
    let all_unavailable = failures.iter().all(|reason| reason == PRIVATE || reason == UNAVAILABLE);
    match (failures, all_unavailable) {
        ([], _) => String::new(),
        ([_], true) => "\n1 vídeo está indisponível no YouTube (removido, privado ou bloqueado) e foi pulado.".into(),
        (_, true) => format!(
            "\n{} vídeos estão indisponíveis no YouTube (removidos, privados ou bloqueados) e foram pulados.",
            failures.len()
        ),
        ([reason], _) => format!("\n1 vídeo não pôde ser baixado: {reason}"),
        ([.., last], _) => format!("\n{} vídeos não puderam ser baixados. Exemplo: {last}", failures.len()),
    }
}

/// O caminho de uma pasta, com ~ no lugar da pasta do usuário.
pub fn folder(path: &Path) -> String {
    match path.strip_prefix(home_dir()) {
        Ok(rest) => Path::new("~").join(rest).display().to_string(),
        Err(_) => path.display().to_string(),
    }
}

/// O caminho para o campo "Salvar em". Se for longo demais, tira pastas do meio, uma a uma, até
/// caber: o final, que é a pasta escolhida, precisa aparecer.
pub fn compact_folder(path: &Path) -> String {
    let full = folder(path);
    let fits = |text: &String| text.chars().count() <= 50;
    if fits(&full) {
        return full;
    }
    let parts: Vec<&str> = full.split(SEPARATOR).collect();
    let shorter = (2..parts.len()).map(|from| [&[parts[0], "…"], &parts[from..]].concat().join(SEPARATOR)).find(fits);
    shorter.unwrap_or(full)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn describes_progress() {
        let mut p = Progress {
            title: "Vídeo".into(),
            speed: Some(2.5e6),
            eta: Some(65.0),
            fraction: Some(0.5),
            ..Default::default()
        };
        assert_eq!(progress(&p), "Vídeo  ·  2.4 MB/s  ·  1:05 restantes");
        p.fraction = Some(1.0);
        p.speed = None;
        assert_eq!(progress(&p), "Vídeo");
        assert_eq!((time(3725.0), shorten("ação", 3)), ("1:02:05".into(), "aç…".into()));
    }

    #[test]
    fn explains_failures() {
        let gone = friendly_error("[youtube] x: Video unavailable. This video has been removed");
        let private = friendly_error("[youtube] x: Private video. Sign in");
        let other = friendly_error("Sign in to confirm your age");
        assert_eq!(failures(&[]), "");
        assert!(failures(std::slice::from_ref(&gone)).starts_with("\n1 vídeo está indisponível"));
        assert!(failures(&[gone.clone(), private]).starts_with("\n2 vídeos estão indisponíveis"));
        assert!(failures(&[gone, other.clone()]).ends_with(&format!("Exemplo: {other}")));
    }

    #[test]
    fn shortens_long_folders_in_the_middle() {
        let compact = |parts: &[&str]| compact_folder(&parts.iter().collect::<PathBuf>());
        let long = "pasta com um nome comprido";
        let huge = "x".repeat(80);
        assert_eq!(compact(&["a", "b"]), ["a", "b"].join(SEPARATOR));
        assert_eq!(compact(&["a", long, long, "Vídeos"]), ["a", "…", long, "Vídeos"].join(SEPARATOR));
        assert_eq!(compact(&["a", &huge]), ["a", &huge].join(SEPARATOR)); // não dá para cortar
    }
}
