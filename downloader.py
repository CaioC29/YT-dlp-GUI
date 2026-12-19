"""Conversa com o yt-dlp: lê as informações do link (prévia) e faz o download."""

import ctypes
import json
import os
import signal
import subprocess
import threading
import time
import urllib.parse
import uuid
from dataclasses import dataclass, field
from io import BytesIO
from pathlib import Path
from typing import Callable

from PIL import Image

from tools import (IS_WINDOWS, Tools, http_get, private_temp, process_options, remove_folder,
                   remove_old_folders)

# Opções que aparecem na tela -> valor usado no yt-dlp
VIDEO_FORMATS = ["MP4", "MOV", "WEBM"]
AUDIO_FORMATS = ["MP3", "M4A", "WAV", "OPUS"]
VIDEO_QUALITIES = {
    "Melhor disponível": None, "2160p (4K)": 2160, "1440p": 1440,
    "1080p": 1080, "720p": 720, "480p": 480, "360p": 360,
}
AUDIO_QUALITIES = {"Melhor disponível": "0", "320 kbps": "320K", "192 kbps": "192K", "128 kbps": "128K"}



def may_exceed_1080p(fmt: str, quality: str) -> bool:
    """Esta escolha pode baixar um MP4 acima de 1080p?

    Até 1080p o YouTube oferece H.264, que abre em qualquer player. Acima disso, costuma
    ter só VP9 e AV1, que o QuickTime (Mac) não mostra: toca só o áudio. O MOV não entra
    aqui porque já dá preferência ao H.264 (veja _format_args).
    """
    height = VIDEO_QUALITIES.get(quality)  # None = melhor disponível
    return fmt == "MP4" and (height is None or height > 1080)


# Etapas que acontecem depois do download (nomes internos do yt-dlp)
STAGES = {
    "Merger": "Juntando vídeo e áudio…",
    "ExtractAudio": "Convertendo o áudio…",
    "FFmpegExtractAudio": "Convertendo o áudio…",
    "VideoRemuxer": "Convertendo o vídeo…",
    "FFmpegVideoRemuxer": "Convertendo o vídeo…",
    "EmbedThumbnail": "Adicionando a capa…",
    "FFmpegEmbedThumbnail": "Adicionando a capa…",
    "Metadata": "Salvando as informações…",
    "FFmpegMetadata": "Salvando as informações…",
}


@dataclass
class Request:
    url: str
    audio: bool
    fmt: str            # "MP4", "MP3"...
    quality: str        # uma chave de VIDEO_QUALITIES ou AUDIO_QUALITIES
    folder: Path
    playlist: bool


@dataclass
class Preview:
    title: str
    subtitle: str
    tag: str
    thumbnail_url: str | None
    is_playlist: bool       # o link é só de uma playlist
    offers_playlist: bool   # o link é de um vídeo que faz parte de uma playlist


@dataclass
class Progress:
    fraction: float | None
    speed: float | None     # bytes por segundo
    eta: float | None       # segundos
    index: int | None       # posição na playlist
    count: int | None       # total da playlist
    title: str


@dataclass
class Result:
    ok: bool
    cancelled: bool = False
    error: str | None = None
    failures: list[str] = field(default_factory=list)  # motivo de cada item que falhou (numa playlist)
    files: list[Path] = field(default_factory=list)


class PreviewError(Exception):
    pass


# ---------------------------------------------------------------------------
# Links
# ---------------------------------------------------------------------------
def normalize_url(text: str) -> str:
    text = text.strip()
    if text and "://" not in text:
        text = "https://" + text
    return text


def looks_like_url(text: str) -> bool:
    text = text.strip()
    if not text or " " in text:
        return False
    host = urllib.parse.urlparse(normalize_url(text)).netloc
    return "." in host


def _query(url: str) -> dict:
    return urllib.parse.parse_qs(urllib.parse.urlparse(url).query)


def _is_youtube(url: str) -> bool:
    host = (urllib.parse.urlparse(normalize_url(url)).hostname or "").lower()
    return host == "youtu.be" or host == "youtube.com" or host.endswith(".youtube.com")


def is_playlist_only(url: str) -> bool:
    """Link de playlist sem um vídeo específico (ex.: youtube.com/playlist?list=...)."""
    q = _query(url)
    return "list" in q and "v" not in q


# ---------------------------------------------------------------------------
# Erros
# ---------------------------------------------------------------------------
def friendly_error(message: str) -> str:
    """Traduz os erros mais comuns do yt-dlp para algo que qualquer pessoa entenda."""
    m = message.lower()
    checks = [
        (("unsupported url",), "Este link não é suportado."),
        (("is not a valid url",), "Isso não parece ser um link válido."),
        (("private video",), "Este vídeo é privado."),
        (("confirm your age", "age-restricted"), "Este vídeo tem restrição de idade e exige login."),
        (("sign in to confirm", "not a bot"), "O YouTube pediu uma verificação anti-robô. Tente de novo mais tarde."),
        (("members-only", "join this channel"), "Este vídeo é exclusivo para membros do canal."),
        (("premieres in", "live event will begin"), "Esta transmissão ainda não começou."),
        (("requested format is not available",), "Este formato ou qualidade não está disponível para este vídeo."),
        (("video unavailable", "video is unavailable", "is not available", "has been removed"), "Este vídeo não está disponível."),
        (("http error 404",), "Não encontrei nada neste link."),
        (("getaddrinfo", "timed out", "urlopen error", "connection", "network is unreachable"),
         "Não consegui me conectar. Verifique sua internet."),
        (("no space left",), "Não há espaço suficiente no disco."),
        (("permission denied",), "Sem permissão para salvar na pasta escolhida."),
    ]
    for needles, text in checks:
        if any(n in m for n in needles):
            return text
    message = message.strip()
    return message if len(message) < 220 else message[:220] + "…"


def is_unavailable(message: str) -> bool:
    """O erro é de um vídeo que o YouTube não entrega para ninguém? (removido, privado...)"""
    return message in ("Este vídeo não está disponível.", "Este vídeo é privado.")


def _last_error(output: str) -> str:
    errors = [line[6:].strip() for line in output.splitlines() if line.startswith("ERROR:")]
    return errors[-1] if errors else output.strip().splitlines()[-1] if output.strip() else "Erro desconhecido."


# ---------------------------------------------------------------------------
# Comando
# ---------------------------------------------------------------------------
def _base_command(tools: Tools) -> list[str]:
    return [
        str(tools.ytdlp),
        "--js-runtimes", f"deno:{tools.deno}",
        "--ffmpeg-location", str(tools.ffmpeg_dir),
        "--color", "never",
        # Só IPv4: em 12/2026, o YouTube passou a recusar o IPv6 de algumas operadoras com
        # "Sign in to confirm you're not a bot", enquanto o IPv4 da mesma casa funcionava.
        # Só afeta o yt-dlp; o resto do computador continua usando IPv6
        "-4",
        # Sem isso, no Windows o yt-dlp.exe escreve as mensagens (como os erros) na
        # codificação antiga (cp1252) e os acentos chegam quebrados no app
        "--encoding", "utf-8",
    ]


def _format_args(r: Request) -> list[str]:
    if r.audio:
        args = ["-f", "ba/b", "-x", "--audio-format", r.fmt.lower(),
                "--audio-quality", AUDIO_QUALITIES.get(r.quality, "0")]
        if r.fmt != "WAV":  # WAV não guarda capa
            args += ["--embed-thumbnail", "--embed-metadata"]
        return args

    height = VIDEO_QUALITIES.get(r.quality)
    res = f"res:{height}" if height else "res"
    # O YouTube limita a velocidade de cada conexão. A versão m3u8 do mesmo vídeo vem em
    # pedaços, que dá para baixar em paralelo (veja o -N em build_command): fica 2 a 3x
    # mais rápido. O acodec:aac vem antes para isso não mudar a escolha do áudio.
    fast = "acodec:aac,proto:m3u8," if _is_youtube(r.url) else ""
    if r.fmt == "MOV":
        # MOV é usado para edição: prioriza H.264 + AAC, que todo editor abre
        return ["-S", f"vcodec:h264,{res},fps,{fast}acodec:aac", "--merge-output-format", "mov",
                "--remux-video", "mov", "--embed-metadata"]
    if r.fmt == "WEBM":
        return ["-S", f"{res},fps,ext:webm:webm", "--merge-output-format", "webm/mkv", "--embed-metadata"]
    # MP4: maior qualidade dentro do limite, preferindo H.264 + M4A (abre em qualquer lugar)
    return ["-S", f"{res},fps,vcodec:h264,{fast}ext:mp4:m4a", "--merge-output-format", "mp4",
            "--remux-video", "mp4", "--embed-metadata"]


def build_command(tools: Tools, r: Request, temp: Path) -> list[str]:
    if r.playlist:
        output = "%(playlist_title|Playlist)s/%(playlist_index)03d - %(title)s.%(ext)s"
    else:
        output = "%(title)s.%(ext)s"
    return [
        *_base_command(tools),
        *_format_args(r),
        "--yes-playlist" if r.playlist else "--no-playlist",
        # O yt-dlp só enxerga a pasta temporária; quem leva o arquivo pronto para a pasta
        # escolhida é o app (_move_to_folder). Se ele trabalhasse na pasta escolhida,
        # apagaria outros arquivos do mesmo vídeo (ex.: o MP4, ao baixar o MOV)
        "-P", str(temp),
        "-o", output,
        # Baixa 4 pedaços ao mesmo tempo (só vale para vídeos que vêm em pedaços)
        "-N", "4",
        # Saída pensada para o app ler: uma linha por atualização, em JSON.
        # O "j" no fim de cada campo pede JSON, que escreve acentos como í (só ASCII):
        # assim nada se perde, seja qual for a codificação do sistema. O progresso tem dois
        # objetos (o do download e o do vídeo), separados por um Tab.
        "--newline", "--progress", "--no-simulate",
        "--progress-template",
        "download:@@P %(progress.{status,downloaded_bytes,total_bytes,total_bytes_estimate,speed,eta})j"
        "\t%(info.{playlist_index,n_entries,title})j",
        "--progress-template", "postprocess:@@S %(progress.{status,postprocessor})j",
        "--print", "after_move:@@F %(filepath)j",
        "--", normalize_url(r.url),
    ]


# ---------------------------------------------------------------------------
# Prévia
# ---------------------------------------------------------------------------
def _format_duration(seconds) -> str:
    if not seconds:
        return ""
    seconds = int(seconds)
    h, rest = divmod(seconds, 3600)
    m, s = divmod(rest, 60)
    return f"{h}:{m:02d}:{s:02d}" if h else f"{m}:{s:02d}"


def _thumbnail_of(info: dict) -> str | None:
    if info.get("thumbnail"):
        return info["thumbnail"]
    thumbs = [t for t in info.get("thumbnails") or [] if t.get("url")]
    if thumbs:
        return max(thumbs, key=lambda t: (t.get("width") or 0, t.get("preference") or 0))["url"]
    for entry in info.get("entries") or []:
        url = _thumbnail_of(entry)
        if url:
            return url
    return None


def fetch_preview(tools: Tools, url: str) -> Preview:
    url = normalize_url(url)
    # player_skip=js: a prévia só precisa de título, capa e duração, então pulamos o "desafio"
    # de JavaScript do YouTube, o que deixa a prévia alguns segundos mais rápida
    command = [*_base_command(tools), "-J", "--flat-playlist", "--no-playlist", "--no-warnings",
               "--extractor-args", "youtube:player_skip=js", "--", url]
    try:
        with private_temp() as env:
            result = subprocess.run(command, capture_output=True, text=True, encoding="utf-8", errors="replace",
                                    timeout=90, stdin=subprocess.DEVNULL, env=env, **process_options())
    except subprocess.TimeoutExpired:
        raise PreviewError("Demorou demais para ler o link.")
    if result.returncode != 0:
        raise PreviewError(friendly_error(_last_error(result.stderr)))
    info = json.loads(result.stdout)

    channel = info.get("uploader") or info.get("channel") or ""
    if info.get("_type") == "playlist":
        count = info.get("playlist_count") or len(info.get("entries") or [])
        return Preview(
            title=info.get("title") or "Playlist", subtitle=channel,
            tag=f"Playlist · {count} vídeos" if count else "Playlist",
            thumbnail_url=_thumbnail_of(info), is_playlist=True, offers_playlist=False,
        )

    in_playlist = "list" in _query(url)
    tag = "Ao vivo" if info.get("is_live") else "Vídeo de uma playlist" if in_playlist else "Vídeo"
    subtitle = "  ·  ".join(p for p in (channel, _format_duration(info.get("duration"))) if p)
    return Preview(
        title=info.get("title") or "Sem título", subtitle=subtitle, tag=tag,
        thumbnail_url=_thumbnail_of(info), is_playlist=False, offers_playlist=in_playlist,
    )


def fetch_image(url: str) -> Image.Image | None:
    try:
        with http_get(url, timeout=15) as response:
            return Image.open(BytesIO(response.read())).convert("RGB")
    except Exception:
        return None


# ---------------------------------------------------------------------------
# Download
# ---------------------------------------------------------------------------
def _parse_progress(text: str) -> Progress:
    """Lê uma linha @@P: '{dados do download}<Tab>{dados do vídeo}' (campos ausentes não vêm)."""
    download_text, _, video_text = text.partition("\t")
    p, video = json.loads(download_text), json.loads(video_text)
    done = p.get("downloaded_bytes")
    total = p.get("total_bytes") or p.get("total_bytes_estimate")
    fraction = min(done / total, 1.0) if done is not None and total else None
    if p.get("status") == "finished":
        fraction = 1.0
    return Progress(
        fraction=fraction, speed=p.get("speed"), eta=p.get("eta"),
        index=video.get("playlist_index"), count=video.get("n_entries"),
        title=video.get("title") or "",
    )


# ---------------------------------------------------------------------------
# Pasta temporária
# ---------------------------------------------------------------------------
TEMP_PREFIX = ".yt-dlp-gui-"


def _create_temp_dir(folder: Path) -> Path:
    """Cria uma pasta oculta, dentro da pasta escolhida, para os arquivos incompletos.

    Ela fica ali (e não na pasta do app) para estar no mesmo disco: assim, mover o arquivo
    pronto é instantâneo, mesmo quando a pasta escolhida está num HD externo.
    """
    folder.mkdir(parents=True, exist_ok=True)
    remove_old_folders(folder, TEMP_PREFIX + "*")
    # (o tempfile.mkdtemp não serve: no Windows, sem permissão na pasta, ele tenta sem parar)
    temp = folder / f"{TEMP_PREFIX}{uuid.uuid4().hex[:8]}"
    temp.mkdir()
    if IS_WINDOWS:  # no Mac e no Linux, o ponto no começo do nome já esconde a pasta
        ctypes.windll.kernel32.SetFileAttributesW(str(temp), 2)  # 2 = oculto
    return temp


def _move_to_folder(source: Path, temp: Path, folder: Path) -> Path:
    """Leva um arquivo pronto da pasta temporária para a escolhida, substituindo o antigo."""
    try:
        relative = source.relative_to(temp)  # numa playlist, inclui a subpasta
    except ValueError:
        relative = Path(source.name)
    target = folder / relative
    target.parent.mkdir(parents=True, exist_ok=True)
    try:
        return source.replace(target)
    except PermissionError:
        # O arquivo antigo está aberto em outro programa: salva como "Título (1).mp4"
        number = 1
        while target.exists():
            target = folder / relative.with_name(f"{relative.stem} ({number}){relative.suffix}")
            number += 1
        return source.replace(target)


class Download:
    """Roda o yt-dlp em segundo plano e avisa a tela pelo `on_event(tipo, dados)`.

    Tipos: "progress" (Progress), "stage" (texto), "file" (Path) e "finished" (Result).
    O on_event é chamado a partir de outra thread.
    """

    def __init__(self, tools: Tools, request: Request, on_event: Callable[[str, object], None]):
        self.tools = tools
        self.request = request
        self.on_event = on_event
        self._process: subprocess.Popen | None = None
        self._cancelled = False
        self._thread = threading.Thread(target=self._run, daemon=True)

    def start(self) -> None:
        self._thread.start()

    def cancel(self) -> None:
        self._cancelled = True
        self._kill()

    def wait(self, timeout: float) -> None:
        """Espera o download terminar (usado ao fechar o app, para dar tempo de limpar)."""
        if self._thread.is_alive():
            self._thread.join(timeout)

    def _kill(self) -> None:
        process = self._process
        if not process or process.poll() is not None:
            return
        # Mata o yt-dlp e o ffmpeg que ele tiver aberto
        if IS_WINDOWS:
            subprocess.run(["taskkill", "/T", "/F", "/PID", str(process.pid)], capture_output=True,
                           creationflags=subprocess.CREATE_NO_WINDOW)
        else:
            try:
                os.killpg(process.pid, signal.SIGTERM)
            except ProcessLookupError:
                pass

    def _read_line(self, line: str, temp: Path, files: list[Path], errors: list[str]) -> None:
        """Interpreta uma linha do yt-dlp (veja os @@ em build_command)."""
        if line.startswith("@@P "):
            self.on_event("progress", _parse_progress(line[4:]))
        elif line.startswith("@@S "):
            stage = json.loads(line[4:])
            if stage.get("status") == "started":
                self.on_event("stage", STAGES.get(stage.get("postprocessor"), "Finalizando…"))
        elif line.startswith("@@F "):
            try:
                path = _move_to_folder(Path(json.loads(line[4:])), temp, self.request.folder)
            except OSError:
                errors.append("Não consegui salvar o arquivo na pasta escolhida.")
                return
            files.append(path)
            self.on_event("file", path)
        elif line.startswith("ERROR:"):
            errors.append(line[6:].strip())

    def _run(self) -> None:
        try:
            temp = _create_temp_dir(self.request.folder)
        except PermissionError:
            self.on_event("finished", Result(ok=False, error="Sem permissão para salvar na pasta escolhida."))
            return
        except OSError:  # ex.: a pasta fica num HD externo que foi desconectado
            self.on_event("finished", Result(ok=False, error="Não consegui usar a pasta escolhida. Ela ainda existe?"))
            return
        try:
            with private_temp() as env:
                result = self._download(temp, env)
        finally:
            remove_folder(temp)  # terminou, falhou ou foi cancelado: não deixa sobras
        self.on_event("finished", result)

    def _download(self, temp: Path, env: dict) -> Result:
        files: list[Path] = []
        errors: list[str] = []
        try:
            self._process = subprocess.Popen(
                build_command(self.tools, self.request, temp),
                stdout=subprocess.PIPE, stderr=subprocess.STDOUT, stdin=subprocess.DEVNULL,
                text=True, encoding="utf-8", errors="replace", bufsize=1, env=env, **process_options(),
            )
        except OSError as error:
            return Result(ok=False, error=f"Não consegui iniciar o yt-dlp: {error}")
        if self._cancelled:
            self._kill()

        for line in self._process.stdout:
            line = line.rstrip()
            try:
                self._read_line(line, temp, files, errors)
            except (ValueError, TypeError, AttributeError):
                pass  # linha fora do formato esperado: ignora

        code = self._process.wait()
        # Se o arquivo ficou pronto antes de o cancelamento chegar, vale como concluído
        # (numa playlist não: os vídeos que faltavam não foram baixados)
        finished_anyway = code == 0 or (files and not self.request.playlist)
        if self._cancelled and not finished_anyway:
            return Result(ok=False, cancelled=True, files=files)
        if files:
            # Numa playlist, alguns vídeos podem falhar e o resto dar certo
            return Result(ok=True, failures=[friendly_error(e) for e in errors], files=files)
        return Result(ok=False, error=friendly_error(errors[-1]) if errors else "O download falhou.")
