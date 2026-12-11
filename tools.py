"""Ferramentas externas: encontra, baixa e atualiza o yt-dlp, o ffmpeg e o QuickJS.

- yt-dlp: faz o download em si
- ffmpeg/ffprobe: juntam vídeo e áudio e convertem formatos
- QuickJS: interpretador de JavaScript que o yt-dlp usa para resolver os
  "desafios" do YouTube (bem mais leve que o Deno, que é o padrão do yt-dlp)

Tudo fica numa pasta do próprio app (veja app_data_dir), então o usuário
não precisa instalar nem organizar nada.
"""

import os
import platform
import shutil
import ssl
import stat
import subprocess
import sys
import tarfile
import tempfile
import urllib.request
import zipfile
from dataclasses import dataclass
from pathlib import Path, PurePosixPath
from typing import Callable

import certifi

APP_ID = "YT-dlp-GUI"
IS_WINDOWS = sys.platform == "win32"
IS_MAC = sys.platform == "darwin"
EXE = ".exe" if IS_WINDOWS else ""

# Usa os certificados do certifi: no macOS o Python empacotado não enxerga os do sistema
SSL_CONTEXT = ssl.create_default_context(cafile=certifi.where())

# Recebe (texto, fração de 0 a 1 ou None quando não dá para saber)
Reporter = Callable[[str, float | None], None]

YTDLP_URL = "https://github.com/yt-dlp/yt-dlp/releases/latest/download/"
QUICKJS_URL = "https://github.com/quickjs-ng/quickjs/releases/latest/download/"


@dataclass
class Tools:
    ytdlp: Path
    ffmpeg_dir: Path
    quickjs: Path


def app_data_dir() -> Path:
    """Pasta onde o app guarda as ferramentas e as configurações."""
    if IS_WINDOWS:
        base = Path(os.environ.get("LOCALAPPDATA") or Path.home() / "AppData" / "Local")
    elif IS_MAC:
        base = Path.home() / "Library" / "Application Support"
    else:
        base = Path(os.environ.get("XDG_DATA_HOME") or Path.home() / ".local" / "share")
    path = base / APP_ID
    path.mkdir(parents=True, exist_ok=True)
    return path


def bin_dir() -> Path:
    path = app_data_dir() / "bin"
    path.mkdir(parents=True, exist_ok=True)
    return path


def ytdlp_path() -> Path:
    return bin_dir() / f"yt-dlp{EXE}"


def quickjs_path() -> Path:
    return bin_dir() / f"qjs{EXE}"


def _is_arm() -> bool:
    return platform.machine().lower() in ("arm64", "aarch64")


def _ytdlp_asset() -> str:
    """Nome do arquivo do yt-dlp certo para este sistema."""
    if IS_WINDOWS:
        return "yt-dlp.exe"
    if IS_MAC:
        return "yt-dlp_macos"
    return "yt-dlp_linux_aarch64" if _is_arm() else "yt-dlp_linux"


def _quickjs_asset() -> str:
    if IS_WINDOWS:
        return "qjs-windows-x86_64.exe"
    if IS_MAC:
        return "qjs-darwin-arm64" if _is_arm() else "qjs-darwin-x86_64"
    return "qjs-linux-aarch64" if _is_arm() else "qjs-linux-x86_64"


def _ffmpeg_archives() -> list[str]:
    """Arquivos compactados que contêm o ffmpeg e o ffprobe para este sistema."""
    if IS_WINDOWS:
        return ["https://www.gyan.dev/ffmpeg/builds/ffmpeg-release-essentials.zip"]
    if IS_MAC:
        arch = "arm64" if _is_arm() else "amd64"
        base = f"https://ffmpeg.martin-riedl.de/redirect/latest/macos/{arch}/release/"
        return [base + "ffmpeg.zip", base + "ffprobe.zip"]
    arch = "linuxarm64" if _is_arm() else "linux64"
    return [f"https://github.com/yt-dlp/FFmpeg-Builds/releases/download/latest/ffmpeg-master-latest-{arch}-gpl.tar.xz"]


# ---------------------------------------------------------------------------
# Rede
# ---------------------------------------------------------------------------
def http_get(url: str, timeout: float = 30):
    request = urllib.request.Request(url, headers={"User-Agent": APP_ID})
    return urllib.request.urlopen(request, context=SSL_CONTEXT, timeout=timeout)


def download_file(url: str, dest: Path, on_progress: Callable[[int, int], None] | None = None) -> None:
    """Baixa para um arquivo .part e só troca pelo final quando termina."""
    partial = dest.with_name(dest.name + ".part")
    with http_get(url) as response, open(partial, "wb") as out:
        total = int(response.headers.get("Content-Length") or 0)
        done = 0
        while chunk := response.read(256 * 1024):
            out.write(chunk)
            done += len(chunk)
            if on_progress:
                on_progress(done, total)
    partial.replace(dest)


# ---------------------------------------------------------------------------
# Processos
# ---------------------------------------------------------------------------
def process_options() -> dict:
    """Opções para rodar o yt-dlp: sem abrir janela preta e com texto em UTF-8."""
    env = dict(os.environ, PYTHONUTF8="1", PYTHONIOENCODING="utf-8")
    options = {"env": env}
    if IS_WINDOWS:
        options["creationflags"] = subprocess.CREATE_NO_WINDOW
    else:
        options["start_new_session"] = True  # permite cancelar o yt-dlp e o ffmpeg juntos
    return options


def _make_executable(path: Path) -> None:
    if not IS_WINDOWS:
        path.chmod(path.stat().st_mode | stat.S_IXUSR | stat.S_IXGRP | stat.S_IXOTH)


# ---------------------------------------------------------------------------
# ffmpeg
# ---------------------------------------------------------------------------
def find_ffmpeg() -> Path | None:
    """Pasta com ffmpeg e ffprobe: a do app ou uma já instalada no sistema."""
    own = bin_dir()
    if (own / f"ffmpeg{EXE}").exists() and (own / f"ffprobe{EXE}").exists():
        return own

    # Apps abertos pelo Finder não herdam o PATH do terminal, então olhamos os lugares comuns
    extra_dirs = [] if IS_WINDOWS else ["/opt/homebrew/bin", "/usr/local/bin", "/usr/bin"]
    for search_path in [None, *extra_dirs]:
        ffmpeg = shutil.which("ffmpeg", path=search_path)
        ffprobe = shutil.which("ffprobe", path=search_path)
        if ffmpeg and ffprobe and Path(ffmpeg).parent == Path(ffprobe).parent:
            return Path(ffmpeg).parent
    return None


def _extract(archive: Path, dest: Path, wanted: set[str]) -> None:
    """Tira só os executáveis que queremos de dentro do .zip ou .tar.xz."""
    if archive.name.endswith(".zip"):
        with zipfile.ZipFile(archive) as zf:
            for info in zf.infolist():
                name = PurePosixPath(info.filename).name
                if name in wanted and not info.is_dir():
                    with zf.open(info) as src, open(dest / name, "wb") as out:
                        shutil.copyfileobj(src, out)
    else:
        with tarfile.open(archive, "r:xz") as tf:
            for member in tf.getmembers():
                name = PurePosixPath(member.name).name
                if name in wanted and member.isfile():
                    with tf.extractfile(member) as src, open(dest / name, "wb") as out:
                        shutil.copyfileobj(src, out)


def install_ffmpeg(dest: Path, report: Reporter) -> None:
    wanted = {f"ffmpeg{EXE}", f"ffprobe{EXE}"}
    archives = _ffmpeg_archives()
    with tempfile.TemporaryDirectory(dir=app_data_dir()) as tmp:
        for i, url in enumerate(archives):
            archive = Path(tmp) / PurePosixPath(url).name

            def progress(done: int, total: int, i=i) -> None:
                mb = done / 1_000_000
                text = f"Baixando o ffmpeg… {mb:.0f} de {total / 1_000_000:.0f} MB" if total else f"Baixando o ffmpeg… {mb:.0f} MB"
                report(text, (i + done / total) / len(archives) if total else None)

            download_file(url, archive, progress)
            report("Extraindo o ffmpeg…", None)
            _extract(archive, dest, wanted)

    missing = [name for name in wanted if not (dest / name).exists()]
    if missing:
        raise RuntimeError(f"Não encontrei {', '.join(missing)} no arquivo baixado.")
    for name in wanted:
        _make_executable(dest / name)


# ---------------------------------------------------------------------------
# Preparação geral
# ---------------------------------------------------------------------------
def _install_single(name: str, url: str, dest: Path, report: Reporter) -> None:
    def progress(done: int, total: int) -> None:
        report(f"Baixando o {name}…", done / total if total else None)

    report(f"Baixando o {name}…", 0)
    download_file(url, dest, progress)
    _make_executable(dest)


def ensure_tools(report: Reporter) -> Tools:
    """Garante que todas as ferramentas existem, baixando o que faltar."""
    if not ytdlp_path().exists():
        _install_single("yt-dlp", YTDLP_URL + _ytdlp_asset(), ytdlp_path(), report)
    if not quickjs_path().exists():
        _install_single("QuickJS", QUICKJS_URL + _quickjs_asset(), quickjs_path(), report)

    ffmpeg_dir = find_ffmpeg()
    if ffmpeg_dir is None:
        install_ffmpeg(bin_dir(), report)
        ffmpeg_dir = bin_dir()
    return Tools(ytdlp=ytdlp_path(), ffmpeg_dir=ffmpeg_dir, quickjs=quickjs_path())


def update_ytdlp(ytdlp: Path) -> bool:
    """Roda `yt-dlp -U`. Retorna True se deu certo (mesmo que já estivesse atualizado)."""
    try:
        result = subprocess.run([str(ytdlp), "-U"], capture_output=True, timeout=120, **process_options())
        return result.returncode == 0
    except (OSError, subprocess.TimeoutExpired):
        return False
