//! Aviso de nova versão: consulta as Releases do GitHub e compara com a versão do app.
//!
//! O app só avisa e abre a página de download; ele não se atualiza sozinho.

use semver::Version;
use serde::Deserialize;

use crate::tools::http_get;

const RELEASES_API: &str = "https://api.github.com/repos/CaioC29/YT-dlp-GUI/releases?per_page=30";
const RELEASE_PAGE: &str = "https://github.com/CaioC29/YT-dlp-GUI/releases/tag/";

#[derive(Deserialize)]
struct Release {
    tag_name: String,
}

/// A versão mais nova que a atual, ou None se o app já está atualizado.
///
/// O `semver` sabe a ordem: 3.0.0-beta.2 < 3.0.0-beta.10 < 3.0.0. Só quem usa uma versão beta é
/// avisado de outras betas.
fn newest_version(current: &str, tags: impl Iterator<Item = String>) -> Option<Version> {
    let current = Version::parse(current).ok()?;
    tags.filter_map(|tag| Version::parse(tag.strip_prefix('v')?).ok())
        .filter(|version| *version > current && (version.pre.is_empty() || !current.pre.is_empty()))
        .max()
}

/// Consulta o GitHub e devolve (versão nova, página de download). Sem internet ou com qualquer
/// erro, fica quieto (None).
pub fn check_for_update(current: &str) -> Option<(String, String)> {
    let bytes = http_get(RELEASES_API).ok()?.body_mut().read_to_vec().ok()?;
    let releases: Vec<Release> = serde_json::from_slice(&bytes).ok()?;
    let version = newest_version(current, releases.into_iter().map(|release| release.tag_name))?;
    Some((version.to_string(), format!("{RELEASE_PAGE}v{version}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn warns_only_who_should_know() {
        let newest = |current: &str, tags: &[&str]| {
            newest_version(current, tags.iter().map(|tag| tag.to_string())).map(|version| version.to_string())
        };
        let tags = ["v2.0.0", "v3.0.0-beta.10", "v3.0.0-beta.2", "teste"];
        assert_eq!(newest("2.0.0", &tags), None); // quem usa a final não é avisado de betas
        assert_eq!(newest("3.0.0-beta.2", &tags).as_deref(), Some("3.0.0-beta.10"));
        assert_eq!(newest("3.0.0-beta.10", &["v3.0.0-beta.10", "v3.0.0"]).as_deref(), Some("3.0.0"));
        assert_eq!(newest("2.0.0", &["v3.0.0", "v2.0.1"]).as_deref(), Some("3.0.0"));
        assert_eq!(newest("3.0.0", &["v3.0.0", "v2.0.0"]), None);
    }
}
