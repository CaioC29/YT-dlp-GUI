//! Aviso de nova versão: consulta as Releases do GitHub e compara com a versão do app.
//!
//! O app só avisa e abre a página de download; ele não se atualiza sozinho.

use serde::Deserialize;

use crate::tools::http_get;

const RELEASES_API: &str = "https://api.github.com/repos/CaioC29/YT-dlp-GUI/releases?per_page=30";
const RELEASE_PAGE: &str = "https://github.com/CaioC29/YT-dlp-GUI/releases/tag/";

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
}

/// Transforma "2.0.0-beta.1" em algo que dá para comparar com < e >.
///
/// A ordem fica: 2.0.0-beta.1 < 2.0.0-beta.2 < 2.0.0-rc.1 < 2.0.0 < 2.0.1. O Rust compara
/// item por item, e o `true` das versões finais vem depois do `false` das de teste.
fn version_key(version: &str) -> Option<([u32; 3], bool, String, u32)> {
    let version = version.strip_prefix('v').unwrap_or(version);
    let (numbers, stage) = match version.split_once('-') {
        Some((numbers, stage)) => (numbers, Some(stage)),
        None => (version, None),
    };
    let numbers: Vec<u32> = numbers.split('.').map(|n| n.parse().ok()).collect::<Option<_>>()?;
    let numbers = numbers.try_into().ok()?; // precisam ser exatamente três
    match stage {
        None => Some((numbers, true, String::new(), 0)),
        Some(stage) => {
            let (name, number) = stage.split_once('.')?;
            Some((numbers, false, name.to_string(), number.parse().ok()?))
        }
    }
}

/// A tag mais nova que a versão atual, ou None se o app já está atualizado.
///
/// Só quem usa uma versão beta é avisado de outras betas.
fn newest_version(current: &str, releases: Vec<Release>) -> Option<String> {
    let current_key = version_key(current)?;
    let uses_beta = current.contains('-');
    releases
        .into_iter()
        .filter(|release| !release.draft)
        .filter(|release| uses_beta || !(release.prerelease || release.tag_name.contains('-')))
        .filter_map(|release| Some((version_key(&release.tag_name)?, release.tag_name)))
        .filter(|(key, _)| *key > current_key)
        .max()
        .map(|(_, tag)| tag)
}

/// Consulta o GitHub e devolve (versão nova, página de download). Sem internet ou com qualquer
/// erro, fica quieto (None).
pub fn check_for_update(current: &str) -> Option<(String, String)> {
    let bytes = http_get(RELEASES_API).ok()?.read_to_vec().ok()?;
    let tag = newest_version(current, serde_json::from_slice(&bytes).ok()?)?;
    let page = format!("{RELEASE_PAGE}{tag}");
    Some((tag.trim_start_matches('v').to_string(), page))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn newest(current: &str, tags: &[&str]) -> Option<String> {
        let releases = tags
            .iter()
            .map(|tag| Release { tag_name: tag.to_string(), draft: false, prerelease: tag.contains('-') })
            .collect();
        newest_version(current, releases)
    }

    #[test]
    fn orders_versions() {
        let order = ["2.0.0-beta.1", "2.0.0-beta.2", "2.0.0-beta.10", "2.0.0-rc.1", "2.0.0", "2.0.1", "2.10.0", "3.0.0"];
        for pair in order.windows(2) {
            assert!(version_key(pair[0]) < version_key(pair[1]), "{pair:?}");
        }
        for wrong in ["", "2.0", "2.0.0.0", "abc", "2.0.0-beta", "2.0.x"] {
            assert!(version_key(wrong).is_none(), "{wrong}");
        }
    }

    #[test]
    fn warns_only_who_should_know() {
        let tags = ["v2.0.0", "v3.0.0-beta.2", "v3.0.0-beta.1", "teste"];
        assert_eq!(newest("2.0.0", &tags), None); // quem usa a final não é avisado de betas
        assert_eq!(newest("3.0.0-beta.1", &tags).as_deref(), Some("v3.0.0-beta.2"));
        assert_eq!(newest("3.0.0-beta.2", &["v3.0.0-beta.2", "v3.0.0"]).as_deref(), Some("v3.0.0"));
        assert_eq!(newest("2.0.0", &["v3.0.0", "v2.0.1"]).as_deref(), Some("v3.0.0"));
        assert_eq!(newest("3.0.0", &["v3.0.0", "v2.0.0"]), None);
    }
}
