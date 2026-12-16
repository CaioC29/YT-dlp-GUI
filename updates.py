"""Aviso de nova versão: consulta as Releases do GitHub e compara com a versão do app.

O app só avisa e abre a página de download; ele não se atualiza sozinho.
"""

import json
import re

from tools import http_get

REPO = "CaioC29/YT-dlp-GUI"
RELEASES_API = f"https://api.github.com/repos/{REPO}/releases?per_page=30"
RELEASE_PAGE = f"https://github.com/{REPO}/releases/tag/"


def _version_key(version: str) -> tuple | None:
    """Transforma '2.0.0-beta.1' em algo que dá para comparar com < e >.

    A ordem fica: 2.0.0-beta.1 < 2.0.0-beta.2 < 2.0.0-rc.1 < 2.0.0 < 2.0.1
    """
    match = re.fullmatch(r"v?(\d+)\.(\d+)\.(\d+)(?:-([a-z]+)\.(\d+))?", version)
    if not match:
        return None
    major, minor, patch, stage, number = match.groups()
    is_final = stage is None
    return int(major), int(minor), int(patch), is_final, stage or "", int(number or 0)


def newest_version(current: str, releases: list[dict]) -> str | None:
    """A tag mais nova que a versão atual, ou None se o app já está atualizado.

    Só quem usa uma versão beta é avisado de outras betas.
    """
    current_key = _version_key(current)
    if current_key is None:
        return None
    uses_beta = "-" in current
    newest, newest_key = None, current_key
    for release in releases:
        tag = release.get("tag_name") or ""
        key = _version_key(tag)
        if key is None or release.get("draft"):
            continue
        is_beta = release.get("prerelease") or "-" in tag
        if is_beta and not uses_beta:
            continue
        if key > newest_key:
            newest, newest_key = tag, key
    return newest


def check_for_update(current: str) -> str | None:
    """Consulta o GitHub. Sem internet ou com qualquer erro, fica quieto (None)."""
    try:
        with http_get(RELEASES_API, timeout=10) as response:
            return newest_version(current, json.load(response))
    except Exception:
        return None
