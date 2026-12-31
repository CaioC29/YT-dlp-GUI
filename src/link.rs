//! Perguntas sobre o link que a pessoa colou.

/// Completa o "https://" que faltar.
pub fn normalize(link: &str) -> String {
    let link = link.trim();
    if link.is_empty() || link.contains("://") { link.to_string() } else { format!("https://{link}") }
}

/// O site do link (ex.: "www.youtube.com").
fn host(link: &str) -> String {
    let link = normalize(link);
    let rest = link.split_once("://").map_or("", |(_, rest)| rest);
    rest.split(['/', '?', '#']).next().unwrap_or("").to_lowercase()
}

/// Parece um link da internet? (e não uma frase, um arquivo do computador...)
pub fn looks_valid(text: &str) -> bool {
    let site = host(text);
    let site = site.split(':').next().unwrap_or(""); // sem a porta (ex.: site.com:8080)
    let is_web = normalize(text).to_lowercase().starts_with("http");
    let has_parts = site.contains('.') && site.split('.').all(|part| !part.is_empty());
    is_web
        && has_parts
        && site.chars().all(|c| c.is_alphanumeric() || c == '.' || c == '-')
        && !text.trim().contains(' ')
}

pub fn is_youtube(link: &str) -> bool {
    let host = host(link);
    host == "youtu.be" || host == "youtube.com" || host.ends_with(".youtube.com")
}

/// O link é de uma playlist? (pode ser também de um vídeo que está nela)
pub fn has_playlist(link: &str) -> bool {
    has_parameter(link, "list")
}

/// Link de playlist sem um vídeo específico (ex.: youtube.com/playlist?list=...).
pub fn is_playlist_only(link: &str) -> bool {
    has_playlist(link) && !has_parameter(link, "v")
}

/// O link tem este parâmetro preenchido? (ex.: o "list" em youtube.com/watch?v=x&list=y)
fn has_parameter(link: &str, name: &str) -> bool {
    let query = link.split_once('?').map_or("", |(_, query)| query);
    let query = query.split('#').next().unwrap_or("");
    query.split('&').filter_map(|part| part.split_once('=')).any(|(key, value)| key == name && !value.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn understands_links() {
        assert!(looks_valid("youtube.com/watch?v=x") && !looks_valid("oi tudo bem") && !looks_valid(""));
        assert!(
            looks_valid(" https://vídeo.com.br:8080/a?b=c ") && !looks_valid("fim. começo") && !looks_valid("a...")
        );
        for file in [
            r"C:\Users\Eu\app.exe",
            r"\\servidor\video.mp4",
            "file:///C:/video.mp4",
            "~/Vídeos/a.mp4",
            "/home/eu/a.mp4",
        ] {
            assert!(!looks_valid(file), "{file}"); // caminhos copiados não são links
        }
        assert!(
            is_youtube("youtu.be/x")
                && is_youtube("https://m.youtube.com/x")
                && !is_youtube("https://notyoutube.com/x")
        );
        assert!(
            is_playlist_only("https://youtube.com/playlist?list=P")
                && !is_playlist_only("https://youtube.com/watch?v=x&list=P")
        );
        assert!(!is_playlist_only("https://youtube.com/watch?v=x&list=") && !is_playlist_only("https://youtube.com/"));
    }
}
