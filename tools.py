"""Ferramentas externas: encontra, baixa e atualiza o yt-dlp, o ffmpeg e o Deno.

- yt-dlp: faz o download em si
- ffmpeg/ffprobe: juntam vídeo e áudio e convertem formatos
- Deno: roda o JavaScript do player do YouTube para resolver o "desafio" que
  libera o endereço do vídeo. É o recomendado pelo yt-dlp. O QuickJS (2 MB)
  foi testado antes, mas levava ~8 s por vídeo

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
import time
import urllib.request
import uuid
import zipfile
from contextlib import contextmanager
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
DENO_URL = "https://github.com/denoland/deno/releases/latest/download/"


@dataclass
class Tools:
    ytdlp: Path
    ffmpeg_dir: Path
    deno: Path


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


def deno_path() -> Path:
    return bin_dir() / f"deno{EXE}"


def _is_arm() -> bool:
    return platform.machine().lower() in ("arm64", "aarch64")


def _ytdlp_asset() -> str:
    """Nome do arquivo do yt-dlp certo para este sistema."""
    if IS_WINDOWS:
        return "yt-dlp.exe"
    if IS_MAC:
        return "yt-dlp_macos"
    return "yt-dlp_linux_aarch64" if _is_arm() else "yt-dlp_linux"


def _deno_asset() -> str:
    """Nome do .zip do Deno certo para este sistema."""
    arch = "aarch64" if _is_arm() else "x86_64"
    if IS_WINDOWS:
        return "deno-x86_64-pc-windows-msvc.zip"
    if IS_MAC:
        return f"deno-{arch}-apple-darwin.zip"
    return f"deno-{arch}-unknown-linux-gnu.zip"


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
def restore_library_path() -> None:
    """No Linux empacotado, devolve o LD_LIBRARY_PATH original do sistema.

    O PyInstaller aponta essa variável para as bibliotecas de dentro do app. Sem desfazer
    isso, os programas que o app abre (ffmpeg, navegador, gerenciador de arquivos)
    carregariam essas bibliotecas no lugar das do sistema e poderiam falhar.
    """
    if not sys.platform.startswith("linux") or not getattr(sys, "frozen", False):
        return
    original = os.environ.get("LD_LIBRARY_PATH_ORIG")
    if original:
        os.environ["LD_LIBRARY_PATH"] = original
    else:
        os.environ.pop("LD_LIBRARY_PATH", None)


def process_options() -> dict:
    """Opções para rodar o yt-dlp sem abrir janela preta.

    (O texto em UTF-8 é garantido pelo `--encoding utf-8` no comando do yt-dlp.)
    """
    options = {}
    if IS_WINDOWS:
        options["creationflags"] = subprocess.CREATE_NO_WINDOW
    else:
        options["start_new_session"] = True  # permite cancelar o yt-dlp e o ffmpeg juntos
    return options


def remove_folder(folder: Path) -> None:
    for attempt in range(6):  # no Windows, um arquivo pode ficar preso por um instante
        shutil.rmtree(folder, ignore_errors=True)
        if not folder.exists():
            return
        time.sleep(0.5)


def remove_old_folders(parent: Path, pattern: str) -> None:
    """Apaga sobras de quando o app ou o computador foi desligado no meio de algo."""
    for old in parent.glob(pattern):
        try:
            if time.time() - old.stat().st_mtime > 24 * 3600:
                shutil.rmtree(old, ignore_errors=True)
        except OSError:
            pass


@contextmanager
def private_temp():
    """Dá ao yt-dlp uma pasta temporária só dele, apagada no fim. Use em `env=`.

    A cada execução, o yt-dlp se descompacta (~30 MB) na pasta temporária do sistema e
    apaga tudo ao sair. Mas, se for encerrado à força (cancelar), não dá tempo, e a sobra
    ficaria lá para sempre.
    """
    base = app_data_dir() / "temp"
    base.mkdir(exist_ok=True)
    remove_old_folders(base, "*")
    folder = base / uuid.uuid4().hex[:8]
    folder.mkdir()
    try:
        # TMP e TEMP valem no Windows; TMPDIR, no Mac e no Linux. DENO_DIR é o cache do Deno
        yield {**os.environ, "TMP": str(folder), "TEMP": str(folder), "TMPDIR": str(folder),
               "DENO_DIR": str(folder / "deno")}
    finally:
        remove_folder(folder)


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


def _install_from_archives(name: str, archives: list[str], wanted: set[str], dest: Path, report: Reporter) -> None:
    """Baixa os arquivos compactados, tira deles os executáveis `wanted` e põe em `dest`.

    Extrai primeiro numa pasta temporária: se algo falhar no meio, não fica um
    executável pela metade na pasta final.
    """
    with tempfile.TemporaryDirectory(dir=app_data_dir()) as tmp:
        extracted = Path(tmp) / "extraidos"
        extracted.mkdir()
        for i, url in enumerate(archives):
            archive = Path(tmp) / PurePosixPath(url).name

            def progress(done: int, total: int, i=i) -> None:
                mb = done / 1_000_000
                text = f"Baixando o {name}… {mb:.0f} de {total / 1_000_000:.0f} MB" if total else f"Baixando o {name}… {mb:.0f} MB"
                report(text, (i + done / total) / len(archives) if total else None)

            download_file(url, archive, progress)
            report(f"Extraindo o {name}…", None)
            _extract(archive, extracted, wanted)

        missing = [file for file in wanted if not (extracted / file).exists()]
        if missing:
            raise RuntimeError(f"Não encontrei {', '.join(missing)} no arquivo baixado.")
        for file in wanted:
            _make_executable(extracted / file)
            (extracted / file).replace(dest / file)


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
    if not deno_path().exists():
        _install_from_archives("Deno", [DENO_URL + _deno_asset()], {deno_path().name}, bin_dir(), report)

    ffmpeg_dir = find_ffmpeg()
    if ffmpeg_dir is None:
        _install_from_archives("ffmpeg", _ffmpeg_archives(), {f"ffmpeg{EXE}", f"ffprobe{EXE}"}, bin_dir(), report)
        ffmpeg_dir = bin_dir()
    return Tools(ytdlp=ytdlp_path(), ffmpeg_dir=ffmpeg_dir, deno=deno_path())


def update_ytdlp(ytdlp: Path) -> bool:
    """Roda `yt-dlp -U`. Retorna True se deu certo (mesmo que já estivesse atualizado)."""
    try:
        with private_temp() as env:
            result = subprocess.run([str(ytdlp), "-U"], capture_output=True, timeout=120, env=env,
                                    **process_options())
        return result.returncode == 0
    except (OSError, subprocess.TimeoutExpired):
        return False
