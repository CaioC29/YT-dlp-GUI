"""YT-dlp GUI — a janela do app.

A tela nunca espera o yt-dlp: tudo que demora roda em outra thread e manda
"eventos" por uma fila (self.events), que a tela lê a cada 100 ms.
"""

import ctypes
import os
import queue
import subprocess
import sys
import threading
import tkinter
import webbrowser
from datetime import date
from pathlib import Path
from tkinter import filedialog, messagebox

import customtkinter as ctk
from PIL import Image, ImageDraw, ImageOps

import settings
from downloader import (
    AUDIO_FORMATS, AUDIO_QUALITIES, VIDEO_FORMATS, VIDEO_QUALITIES,
    Download, Preview, PreviewError, Progress, Request, Result,
    fetch_image, fetch_preview, is_playlist_only, is_unavailable, looks_like_url, may_exceed_1080p,
)
from tools import APP_ID, Tools, ensure_tools, restore_library_path, update_ytdlp
from updates import RELEASE_PAGE, check_for_update

APP_NAME = "YT-dlp GUI"
APP_VERSION = "2.0.0-beta.4"  # precisa bater com a tag da Release e com o CHANGELOG.md

# ---------------------------------------------------------------------------
# Cores: mude aqui para trocar o visual do app inteiro
# ---------------------------------------------------------------------------
BG = "#0e0f14"            # fundo da janela
CARD = "#171922"          # fundo dos cartões
FIELD = "#21242f"         # campos, menus e botões secundários
FIELD_HOVER = "#2b2f3c"
BORDER = "#2f3342"
TEXT = "#f2f3f8"
MUTED = "#8b90a6"         # textos secundários
ACCENT = "#5865f2"        # cor de destaque (botão Baixar, seleção, progresso)
ACCENT_HOVER = "#4752c4"  # o destaque com o mouse em cima (um pouco mais escuro)
ACCENT_TEXT = "#a3aaff"   # o destaque mais claro, para textos pequenos (lê melhor no fundo escuro)
SUCCESS = "#3ddc97"
ERROR = "#ff8a8a"

THUMB_SIZE = (128, 72)    # tamanho da miniatura na tela


def asset(name: str) -> Path:
    """Arquivo da pasta assets (no app empacotado, o PyInstaller a coloca em sys._MEIPASS)."""
    base = Path(getattr(sys, "_MEIPASS", Path(__file__).resolve().parent))
    return base / "assets" / name


def font_family() -> str:
    """Fonte padrão de cada sistema (se não existir, o Tk usa outra parecida)."""
    if sys.platform == "win32":
        return "Segoe UI"
    if sys.platform == "darwin":
        return "Helvetica Neue"
    return "DejaVu Sans"


def open_folder(path: Path) -> None:
    """Abre a pasta no Explorer / Finder / gerenciador de arquivos."""
    path.mkdir(parents=True, exist_ok=True)
    if sys.platform == "win32":
        os.startfile(path)
    elif sys.platform == "darwin":
        subprocess.Popen(["open", str(path)])
    else:
        subprocess.Popen(["xdg-open", str(path)])


def reveal_file(path: Path) -> None:
    """Abre a pasta já com o arquivo selecionado (quando o sistema permite)."""
    if not path.exists():
        open_folder(path.parent)
    elif sys.platform == "win32":
        subprocess.Popen(["explorer", "/select,", str(path)])
    elif sys.platform == "darwin":
        subprocess.Popen(["open", "-R", str(path)])
    else:
        open_folder(path.parent)


def short_path(path: Path) -> str:
    """Troca a pasta do usuário por ~ para o caminho caber na tela."""
    try:
        return str(Path("~") / path.relative_to(Path.home()))
    except ValueError:
        return str(path)


def shorten(text: str, limit: int) -> str:
    return text if len(text) <= limit else text[: limit - 1] + "…"


def human_speed(bytes_per_second: float | None) -> str:
    if not bytes_per_second:
        return ""
    value = bytes_per_second
    for unit in ("B/s", "KB/s", "MB/s"):
        if value < 1024:
            return f"{value:.0f} {unit}" if unit != "MB/s" else f"{value:.1f} {unit}"
        value /= 1024
    return f"{value:.1f} GB/s"


def human_time(seconds: float | None) -> str:
    if seconds is None:
        return ""
    seconds = int(seconds)
    h, rest = divmod(seconds, 3600)
    m, s = divmod(rest, 60)
    return f"{h}:{m:02d}:{s:02d}" if h else f"{m}:{s:02d}"


# ---------------------------------------------------------------------------
# Miniaturas
# ---------------------------------------------------------------------------
def _round_corners(img: Image.Image, radius: int = 20) -> Image.Image:
    mask = Image.new("L", img.size, 0)
    ImageDraw.Draw(mask).rounded_rectangle((0, 0, img.width - 1, img.height - 1), radius=radius, fill=255)
    img = img.convert("RGBA")
    img.putalpha(mask)
    return img


def thumbnail_from(img: Image.Image) -> Image.Image:
    """Recorta para 16:9 (tira as faixas pretas das miniaturas 4:3) e arredonda os cantos."""
    return _round_corners(ImageOps.fit(img, (THUMB_SIZE[0] * 2, THUMB_SIZE[1] * 2), Image.LANCZOS))


def solid_thumbnail(color: str) -> Image.Image:
    return _round_corners(Image.new("RGB", (THUMB_SIZE[0] * 2, THUMB_SIZE[1] * 2), color))


class App(ctk.CTk):
    def __init__(self):
        if sys.platform == "win32":
            # Faz a barra de tarefas mostrar o ícone do app, e não o do Python
            ctypes.windll.shell32.SetCurrentProcessExplicitAppUserModelID(APP_ID)
        super().__init__(fg_color=BG)
        self.title(APP_NAME)
        self._set_icon()
        # A altura se ajusta sozinha ao conteúdo; o usuário só muda a largura
        self.minsize(600, 0)
        self.resizable(True, False)

        family = font_family()
        self.f_title = ctk.CTkFont(family=family, size=24, weight="bold")
        self.f_label = ctk.CTkFont(family=family, size=13, weight="bold")
        self.f_body = ctk.CTkFont(family=family, size=13)
        self.f_small = ctk.CTkFont(family=family, size=12)
        self.f_button = ctk.CTkFont(family=family, size=16, weight="bold")

        self.settings = settings.load()
        self.folder = Path(self.settings["folder"])
        self.tools: Tools | None = None
        self.events: queue.Queue = queue.Queue()

        self.download: Download | None = None
        self.saved_files: list[Path] = []
        # Link do último download. Enquanto o painel de resultado (Concluído, erro...) está na
        # tela, mudar o link fecha o painel e o botão "Baixar" volta
        self.result_url: str | None = None

        self.preview_info: Preview | None = None
        self.preview_url: str | None = None   # link da prévia que está na tela
        self.preview_seq = 0                  # descarta respostas de prévias antigas
        self.preview_job: str | None = None
        self.last_clipboard = ""

        root = ctk.CTkFrame(self, fg_color="transparent")
        root.pack(fill="both", expand=True, padx=24, pady=20)
        self._build_header(root)
        self._build_link_card(root)
        self._build_options_card(root)
        self._build_download_area(root)
        self._apply_settings()

        self.protocol("WM_DELETE_WINDOW", self._on_close)
        self.bind("<FocusIn>", self._on_focus)
        self.after(100, self._poll_events)
        self._start_setup()
        threading.Thread(target=self._update_worker, daemon=True).start()

    # ======================================================================
    # Construção da tela
    # ======================================================================
    def _card(self, parent) -> ctk.CTkFrame:
        card = ctk.CTkFrame(parent, fg_color=CARD, corner_radius=16, border_width=1, border_color=BORDER)
        card.pack(fill="x", pady=(0, 14))
        card.grid_columnconfigure((0, 1), weight=1, uniform="col")
        return card

    def _label(self, parent, text, font=None, color=TEXT, **kwargs) -> ctk.CTkLabel:
        return ctk.CTkLabel(parent, text=text, font=font or self.f_label, text_color=color, anchor="w", **kwargs)

    def _secondary_button(self, parent, text, command, width=90) -> ctk.CTkButton:
        return ctk.CTkButton(
            parent, text=text, command=command, width=width, height=40, corner_radius=10,
            fg_color=FIELD, hover_color=FIELD_HOVER, border_width=1, border_color=BORDER,
            text_color=TEXT, font=self.f_body,
        )

    def _primary_button(self, parent, text, command, width=130) -> ctk.CTkButton:
        return ctk.CTkButton(
            parent, text=text, command=command, width=width, height=40, corner_radius=10,
            fg_color=ACCENT, hover_color=ACCENT_HOVER, text_color="#ffffff", font=self.f_label,
        )

    def _option_menu(self, parent, values, command) -> ctk.CTkOptionMenu:
        return ctk.CTkOptionMenu(
            parent, values=values, command=command, height=40, corner_radius=10,
            fg_color=FIELD, button_color=FIELD, button_hover_color=FIELD_HOVER,
            text_color=TEXT, font=self.f_body,
            dropdown_fg_color=CARD, dropdown_hover_color=FIELD_HOVER,
            dropdown_text_color=TEXT, dropdown_font=self.f_body,
        )

    def _set_icon(self):
        """Ícone da janela (os arquivos são gerados por assets/gerar_icones.py)."""
        try:
            if sys.platform == "win32":
                self.iconbitmap(str(asset("icon.ico")))
            else:
                self._icon = tkinter.PhotoImage(file=str(asset("icon.png")))  # guardado para não sumir
                self.iconphoto(True, self._icon)
        except Exception:
            pass  # sem ícone o app funciona igual

    def _build_header(self, parent):
        header = ctk.CTkFrame(parent, fg_color="transparent")
        header.pack(fill="x", pady=(0, 16))
        self.header = header
        header.grid_columnconfigure(0, weight=1)

        self._label(header, APP_NAME, font=self.f_title).grid(row=0, column=0, sticky="w")
        self._label(header, "Baixe vídeos e músicas em poucos cliques", font=self.f_small, color=MUTED,
                    height=18).grid(row=1, column=0, sticky="w")
        ctk.CTkLabel(header, text=f"v{APP_VERSION}", font=self.f_small, text_color=MUTED,
                     fg_color=FIELD, corner_radius=8, height=26, padx=10).grid(row=0, column=1, rowspan=2)

        # Faixa de nova versão: fica escondida até _on_update_found
        self.update_banner = ctk.CTkFrame(parent, fg_color=CARD, corner_radius=12,
                                          border_width=1, border_color=ACCENT)
        self.update_banner.grid_columnconfigure(0, weight=1)
        self.update_label = self._label(self.update_banner, "")
        self.update_label.grid(row=0, column=0, sticky="w", padx=(18, 8), pady=10)
        self.update_button = self._primary_button(self.update_banner, "Baixar nova versão", None)
        self.update_button.grid(row=0, column=1, padx=(0, 10), pady=10)

    def _build_link_card(self, parent):
        card = self._card(parent)
        self._label(card, "Link do vídeo ou playlist").grid(
            row=0, column=0, columnspan=2, sticky="w", padx=18, pady=(14, 6))

        row = ctk.CTkFrame(card, fg_color="transparent")
        row.grid(row=1, column=0, columnspan=2, sticky="ew", padx=18, pady=(0, 16))
        row.grid_columnconfigure(0, weight=1)

        self.url_entry = ctk.CTkEntry(
            row, placeholder_text="https://www.youtube.com/watch?v=...", height=40, corner_radius=10,
            fg_color=FIELD, border_color=BORDER, border_width=1, text_color=TEXT,
            placeholder_text_color=MUTED, font=self.f_body,
        )
        self.url_entry.grid(row=0, column=0, sticky="ew", padx=(0, 8))
        self.url_entry.bind("<KeyRelease>", lambda _e: self._on_url_changed())
        self.url_entry.bind("<Return>", lambda _e: self._start_download())
        self._secondary_button(row, "Colar", self._paste).grid(row=0, column=1)

        # Prévia do vídeo (aparece depois que um link é colado)
        self.preview = ctk.CTkFrame(card, fg_color=FIELD, corner_radius=12)
        self.preview.grid_columnconfigure(1, weight=1)
        self.preview_thumb = ctk.CTkLabel(self.preview, text="")
        self.preview_thumb.grid(row=0, column=0, rowspan=3, padx=12, pady=12)
        self.preview_title = self._label(self.preview, "", wraplength=330, justify="left")
        self.preview_title.grid(row=0, column=1, sticky="sw", padx=(0, 12), pady=(12, 0))
        self.preview_meta = self._label(self.preview, "", font=self.f_small, color=MUTED,
                                        wraplength=330, justify="left")
        self.preview_meta.grid(row=1, column=1, sticky="nw", padx=(0, 12))
        self.preview_tag = ctk.CTkLabel(self.preview, text="", font=self.f_small, text_color=ACCENT_TEXT,
                                        fg_color=CARD, corner_radius=6, height=22, padx=8)
        self.preview_tag.grid(row=2, column=1, sticky="nw", padx=(0, 12), pady=(0, 12))
        # Só aparece quando o link é de um vídeo que está numa playlist
        self.playlist_switch = ctk.CTkSwitch(
            self.preview, text="Baixar a playlist inteira", font=self.f_body, text_color=TEXT,
            progress_color=ACCENT, fg_color=BORDER, button_color=TEXT, button_hover_color="#ffffff",
        )

    def _build_options_card(self, parent):
        card = self._card(parent)
        self._label(card, "O que baixar").grid(row=0, column=0, columnspan=2, sticky="w", padx=18, pady=(14, 6))

        self.mode = ctk.CTkSegmentedButton(
            card, values=["Vídeo", "Áudio"], command=self._on_mode_changed, height=40, corner_radius=10,
            fg_color=FIELD, selected_color=ACCENT, selected_hover_color=ACCENT_HOVER,
            unselected_color=FIELD, unselected_hover_color=FIELD_HOVER, text_color=TEXT, font=self.f_label,
        )
        self.mode.grid(row=1, column=0, columnspan=2, sticky="ew", padx=18)

        self._label(card, "Formato").grid(row=2, column=0, sticky="w", padx=(18, 6), pady=(14, 4))
        self._label(card, "Qualidade").grid(row=2, column=1, sticky="w", padx=(6, 18), pady=(14, 4))
        self.format_menu = self._option_menu(card, VIDEO_FORMATS, lambda _v: self._save_choices())
        self.format_menu.grid(row=3, column=0, sticky="ew", padx=(18, 6))
        self.quality_menu = self._option_menu(card, list(VIDEO_QUALITIES), lambda _v: self._save_choices())
        self.quality_menu.grid(row=3, column=1, sticky="ew", padx=(6, 18))

        # Só aparece em algumas escolhas (veja _update_quality_hint)
        self.quality_hint = self._label(
            card, "Acima de 1080p, o vídeo pode não abrir no QuickTime (Mac). Use o VLC ou escolha 1080p.",
            font=self.f_small, color=MUTED, height=18, wraplength=500, justify="left")

        folder_row = ctk.CTkFrame(card, fg_color="transparent")
        folder_row.grid(row=5, column=0, columnspan=2, sticky="ew", padx=18, pady=(14, 16))
        folder_row.grid_columnconfigure(0, weight=1)
        folder_field = ctk.CTkFrame(folder_row, fg_color=FIELD, corner_radius=10, height=40)
        folder_field.grid(row=0, column=0, sticky="ew", padx=(0, 8))
        folder_field.grid_propagate(False)
        folder_field.grid_rowconfigure(0, weight=1)
        folder_field.grid_columnconfigure(1, weight=1)
        self._label(folder_field, "Salvar em", height=20).grid(row=0, column=0, padx=(12, 8))
        self.folder_label = self._label(folder_field, "", font=self.f_body, color=MUTED, height=20)
        self.folder_label.grid(row=0, column=1, sticky="ew", padx=(0, 12))
        self._secondary_button(folder_row, "Alterar", self._choose_folder).grid(row=0, column=1)

    def _build_download_area(self, parent):
        # O botão "Baixar" e o painel de status ocupam o mesmo lugar
        self.download_area = ctk.CTkFrame(parent, fg_color="transparent")
        self.download_area.pack(fill="x")

        self.download_button = ctk.CTkButton(
            self.download_area, text="Baixar", command=self._start_download, height=52, corner_radius=12,
            fg_color=ACCENT, hover_color=ACCENT_HOVER, text_color="#ffffff", font=self.f_button,
        )

        self.status_card = ctk.CTkFrame(self.download_area, fg_color=CARD, corner_radius=16,
                                        border_width=1, border_color=BORDER)
        self.status_card.grid_columnconfigure(0, weight=1)
        self.status_title = self._label(self.status_card, "")
        self.status_title.grid(row=0, column=0, sticky="w", padx=18, pady=(14, 4))
        self.status_percent = self._label(self.status_card, "")
        self.status_percent.grid(row=0, column=1, sticky="e", padx=18, pady=(14, 4))
        self.status_bar = ctk.CTkProgressBar(self.status_card, height=8, corner_radius=4,
                                             fg_color=FIELD, progress_color=ACCENT)
        self.status_bar.grid(row=1, column=0, columnspan=2, sticky="ew", padx=18)
        self.status_detail = self._label(self.status_card, "", font=self.f_small, color=MUTED,
                                         wraplength=520, justify="left")
        self.status_detail.grid(row=2, column=0, columnspan=2, sticky="w", padx=18, pady=(6, 14))

        self.status_buttons = ctk.CTkFrame(self.status_card, fg_color="transparent")
        self.status_buttons.grid(row=3, column=0, columnspan=2, sticky="e", padx=18, pady=(0, 14))
        self.cancel_button = self._secondary_button(self.status_buttons, "Cancelar", self._cancel_download)
        self.back_button = self._secondary_button(self.status_buttons, "Voltar", self._hide_status)
        self.open_button = self._secondary_button(self.status_buttons, "Abrir pasta", self._open_result, width=110)
        self.retry_button = self._primary_button(self.status_buttons, "Tentar de novo", self._retry)
        self.another_button = self._primary_button(self.status_buttons, "Baixar outro", self._download_another)

        self.indeterminate = False

    # ======================================================================
    # Painel de status (preparação e download)
    # ======================================================================
    def _show_status(self, title: str, fraction: float | None = None, detail: str | None = None,
                     color: str = TEXT, bar_color: str = ACCENT, buttons: tuple = ()):
        """Mostra o painel de status no lugar do botão Baixar.

        fraction=None deixa a barra "andando" (quando não dá para saber o quanto falta).
        detail=None mantém o texto de detalhe que já estava.
        """
        self.status_title.configure(text=title, text_color=color)
        self.status_bar.configure(progress_color=bar_color)
        if fraction is None:
            self.status_percent.configure(text="")
            if not self.indeterminate:
                self.status_bar.configure(mode="indeterminate")
                self.status_bar.start()
                self.indeterminate = True
        else:
            if self.indeterminate:
                self.status_bar.stop()
                self.status_bar.configure(mode="determinate")
                self.indeterminate = False
            self.status_bar.set(fraction)
            self.status_percent.configure(text=f"{fraction:.0%}")
        if detail is not None:
            self.status_detail.configure(text=detail)

        # Só mexe nos botões se mudaram (evita piscar a cada atualização de progresso)
        if tuple(self.status_buttons.pack_slaves()) != tuple(buttons):
            for button in self.status_buttons.pack_slaves():
                button.pack_forget()
            for button in buttons:
                button.pack(side="left", padx=(8, 0))
            if buttons:
                self.status_buttons.grid()
            else:
                self.status_buttons.grid_remove()

        if not self.status_card.winfo_manager():
            self.download_button.pack_forget()
            self.status_card.pack(fill="x")

    def _hide_status(self):
        if self.indeterminate:
            self.status_bar.stop()
            self.status_bar.configure(mode="determinate")
            self.indeterminate = False
        self.result_url = None
        self.status_card.pack_forget()
        self.download_button.pack(fill="x")

    # ======================================================================
    # Eventos vindos das threads
    # ======================================================================
    def _emit(self, kind: str, payload=None):
        self.events.put((kind, payload))

    def _poll_events(self):
        try:
            while True:
                kind, payload = self.events.get_nowait()
                getattr(self, f"_on_{kind}")(payload)
        except queue.Empty:
            pass
        self.after(100, self._poll_events)

    # ======================================================================
    # Preparação (primeira execução e atualização diária)
    # ======================================================================
    def _start_setup(self):
        self._show_status("Preparando o app…", detail="Verificando os componentes necessários.")
        threading.Thread(target=self._setup_worker, args=(self.settings["last_update_check"],), daemon=True).start()

    def _setup_worker(self, last_update_check: str):
        try:
            tools = ensure_tools(lambda text, fraction: self._emit("setup_progress", (text, fraction)))
            today = date.today().isoformat()
            if last_update_check != today:
                self._emit("setup_progress", ("Verificando atualizações do yt-dlp…", None))
                if update_ytdlp(tools.ytdlp):
                    self._emit("update_checked", today)
            self._emit("setup_done", tools)
        except Exception as error:
            self._emit("setup_failed", str(error))

    def _on_setup_progress(self, payload):
        text, fraction = payload
        self._show_status(text, fraction, detail="Isso só acontece na primeira vez que o app é aberto.")

    def _on_update_checked(self, today: str):
        self.settings["last_update_check"] = today
        settings.save(self.settings)

    def _on_setup_done(self, tools: Tools):
        self.tools = tools
        self._hide_status()
        if self.url_entry.get().strip():
            self.preview_url = None
            self._on_url_changed(delay=0)
        else:
            self._auto_paste()

    def _on_setup_failed(self, message: str):
        self._show_status(
            "Não foi possível preparar o app", 0, color=ERROR, bar_color=ERROR,
            detail=f"Verifique sua conexão com a internet e tente de novo.\n({message})",
            buttons=(self.retry_button,),
        )

    # ======================================================================
    # Aviso de nova versão
    # ======================================================================
    def _update_worker(self):
        tag = check_for_update(APP_VERSION)
        if tag:
            self._emit("update_found", tag)

    def _on_update_found(self, tag: str):
        self.update_label.configure(text=f"Saiu a versão {tag.removeprefix('v')}")
        self.update_button.configure(command=lambda: webbrowser.open(RELEASE_PAGE + tag))
        self.update_banner.pack(fill="x", pady=(0, 14), after=self.header)

    # ======================================================================
    # Link e prévia
    # ======================================================================
    def _paste(self):
        try:
            text = self.clipboard_get().strip()
        except Exception:
            return
        self.url_entry.delete(0, "end")
        self.url_entry.insert(0, text)
        self._on_url_changed(delay=0)

    def _auto_paste(self):
        """Se há um link copiado (e ainda não colado), cola sozinho."""
        try:
            text = self.clipboard_get().strip()
        except Exception:
            return
        if text != self.last_clipboard and looks_like_url(text) and not self.url_entry.get().strip():
            self.last_clipboard = text
            self._paste()

    def _on_focus(self, event):
        if event.widget is self and self.tools and not self.download:
            self._auto_paste()

    def _on_url_changed(self, delay: int = 600):
        url = self.url_entry.get().strip()
        if self.preview_job:
            self.after_cancel(self.preview_job)
            self.preview_job = None
        # A pessoa colou ou digitou outro link depois de um download: fecha o painel de
        # resultado para o botão "Baixar" voltar (sem precisar clicar em "Baixar outro")
        if self.result_url is not None and not self.download and url != self.result_url:
            self._hide_status()
        if not looks_like_url(url):
            self.preview_url = None
            self.preview_info = None
            self.preview_seq += 1
            self.preview.grid_forget()
            return
        if url != self.preview_url:
            # Espera a pessoa parar de digitar antes de buscar a prévia
            self.preview_job = self.after(delay, self._load_preview)

    def _load_preview(self):
        self.preview_job = None
        url = self.url_entry.get().strip()
        self.preview_url = url
        self.preview_info = None
        self.preview_seq += 1
        self._show_preview(solid_thumbnail(FIELD_HOVER), "Carregando a prévia…", "", None)
        if self.tools:
            threading.Thread(target=self._preview_worker, args=(self.preview_seq, url), daemon=True).start()

    def _preview_worker(self, seq: int, url: str):
        try:
            info = fetch_preview(self.tools, url)
        except PreviewError as error:
            self._emit("preview_failed", (seq, str(error)))
            return
        except Exception:
            self._emit("preview_failed", (seq, "Não consegui ler as informações deste link."))
            return
        image = fetch_image(info.thumbnail_url) if info.thumbnail_url else None
        thumb = thumbnail_from(image) if image else solid_thumbnail(FIELD_HOVER)
        self._emit("preview_loaded", (seq, info, thumb))

    def _on_preview_loaded(self, payload):
        seq, info, thumb = payload
        if seq != self.preview_seq:
            return
        self.preview_info = info
        self._show_preview(thumb, info.title, info.subtitle, info.tag)
        if info.offers_playlist:
            self.playlist_switch.deselect()
            self.playlist_switch.grid(row=3, column=0, columnspan=2, sticky="w", padx=12, pady=(0, 12))

    def _on_preview_failed(self, payload):
        seq, message = payload
        if seq != self.preview_seq:
            return
        self._show_preview(solid_thumbnail(FIELD_HOVER), "Não foi possível ler este link", message, None)

    def _show_preview(self, thumb: Image.Image, title: str, meta: str, tag: str | None):
        self.preview_thumb.configure(image=ctk.CTkImage(thumb, size=THUMB_SIZE))
        self.preview_title.configure(text=shorten(title, 90))
        self.preview_meta.configure(text=meta)
        if tag:
            self.preview_tag.configure(text=tag)
            self.preview_tag.grid()
        else:
            self.preview_tag.grid_remove()
        self.playlist_switch.grid_forget()
        self.preview.grid(row=2, column=0, columnspan=2, sticky="ew", padx=18, pady=(0, 16))

    # ======================================================================
    # Opções
    # ======================================================================
    def _apply_settings(self):
        mode = self.settings["mode"] if self.settings["mode"] in ("Vídeo", "Áudio") else "Vídeo"
        self.mode.set(mode)
        self._fill_menus(mode)
        self.folder_label.configure(text=short_path(self.folder))

    def _fill_menus(self, mode: str):
        if mode == "Vídeo":
            formats, qualities = VIDEO_FORMATS, list(VIDEO_QUALITIES)
            fmt, quality = self.settings["video_format"], self.settings["video_quality"]
        else:
            formats, qualities = AUDIO_FORMATS, list(AUDIO_QUALITIES)
            fmt, quality = self.settings["audio_format"], self.settings["audio_quality"]
        self.format_menu.configure(values=formats)
        self.format_menu.set(fmt if fmt in formats else formats[0])
        self.quality_menu.configure(values=qualities)
        self.quality_menu.set(quality if quality in qualities else qualities[0])
        self._update_quality_hint()

    def _update_quality_hint(self):
        """Mostra o aviso do QuickTime quando a escolha pode passar de 1080p."""
        if self.mode.get() == "Vídeo" and may_exceed_1080p(self.format_menu.get(), self.quality_menu.get()):
            self.quality_hint.grid(row=4, column=0, columnspan=2, sticky="w", padx=18, pady=(8, 0))
        else:
            self.quality_hint.grid_forget()

    def _on_mode_changed(self, mode: str):
        self.settings["mode"] = mode
        self._fill_menus(mode)
        settings.save(self.settings)

    def _save_choices(self):
        prefix = "video" if self.mode.get() == "Vídeo" else "audio"
        self.settings[f"{prefix}_format"] = self.format_menu.get()
        self.settings[f"{prefix}_quality"] = self.quality_menu.get()
        settings.save(self.settings)
        self._update_quality_hint()

    def _choose_folder(self):
        chosen = filedialog.askdirectory(initialdir=self.folder if self.folder.exists() else Path.home())
        if chosen:
            self.folder = Path(chosen)
            self.folder_label.configure(text=short_path(self.folder))
            self.settings["folder"] = str(self.folder)
            settings.save(self.settings)

    # ======================================================================
    # Download
    # ======================================================================
    def _wants_playlist(self, url: str) -> bool:
        if self.preview_info and self.preview_url == url:
            if self.preview_info.is_playlist:
                return True
            return self.preview_info.offers_playlist and bool(self.playlist_switch.get())
        return is_playlist_only(url)

    def _start_download(self):
        url = self.url_entry.get().strip()
        if not self.tools or self.download:
            return
        if not looks_like_url(url):
            self.url_entry.configure(border_color=ERROR)
            self.url_entry.focus()
            self.after(1500, lambda: self.url_entry.configure(border_color=BORDER))
            return
        self.result_url = url
        try:
            self.folder.mkdir(parents=True, exist_ok=True)
        except OSError:
            self._show_status("Não foi possível baixar", 0, color=ERROR, bar_color=ERROR,
                              detail="Não consegui criar a pasta de destino. Escolha outra em “Alterar”.",
                              buttons=(self.back_button,))
            return

        request = Request(
            url=url, audio=self.mode.get() == "Áudio", fmt=self.format_menu.get(),
            quality=self.quality_menu.get(), folder=self.folder, playlist=self._wants_playlist(url),
        )
        self.saved_files = []
        self.download = Download(self.tools, request, lambda kind, data: self._emit(f"download_{kind}", data))
        self._show_status("Iniciando…", None, detail="Lendo as informações do link. Isso leva alguns segundos.",
                          buttons=(self.cancel_button,))
        self.download.start()

    def _on_download_progress(self, p: Progress):
        if not self.download:
            return
        title = "Baixando…"
        if p.count and p.count > 1 and p.index:
            title = f"Baixando {p.index} de {p.count}…"
        parts = [shorten(p.title, 48), human_speed(p.speed)]
        if p.eta is not None and p.fraction is not None and p.fraction < 1:
            parts.append(f"{human_time(p.eta)} restantes")
        detail = "  ·  ".join(part for part in parts if part)
        self._show_status(title, p.fraction, detail=detail, buttons=(self.cancel_button,))

    def _on_download_stage(self, text: str):
        if self.download:
            self._show_status(text, None, buttons=(self.cancel_button,))

    def _on_download_file(self, path: Path):
        self.saved_files.append(path)

    def _on_download_finished(self, result: Result):
        self.download = None
        if result.cancelled:
            self._show_status("Cancelado", 0, color=MUTED, detail="O download foi interrompido.",
                              buttons=(self.back_button,))
        elif result.ok:
            files = result.files
            if len(files) == 1:
                detail = f"{files[0].name}\nSalvo em {short_path(files[0].parent)}"
            else:
                detail = f"{len(files)} arquivos salvos em {short_path(self._result_folder())}"
            failed = len(result.failures)
            if failed and all(is_unavailable(reason) for reason in result.failures):
                detail += (f"\n{failed} vídeo está indisponível no YouTube (removido, privado ou bloqueado) e foi pulado."
                           if failed == 1 else
                           f"\n{failed} vídeos estão indisponíveis no YouTube (removidos, privados ou bloqueados) e foram pulados.")
            elif failed:
                detail += (f"\n1 vídeo não pôde ser baixado: {result.failures[0]}" if failed == 1 else
                           f"\n{failed} vídeos não puderam ser baixados. Exemplo: {result.failures[-1]}")
            self._show_status("Concluído ✓", 1, color=SUCCESS, bar_color=SUCCESS, detail=detail,
                              buttons=(self.open_button, self.another_button))
        else:
            self._show_status("Não foi possível baixar", 0, color=ERROR, bar_color=ERROR,
                              detail=result.error, buttons=(self.back_button, self.retry_button))

    def _cancel_download(self):
        if self.download:
            self._show_status("Cancelando…", None, buttons=())
            self.download.cancel()

    def _result_folder(self) -> Path:
        """Pasta onde os arquivos foram salvos (numa playlist, a subpasta com o nome dela)."""
        folders = {path.parent for path in self.saved_files}
        return folders.pop() if len(folders) == 1 else self.folder

    def _open_result(self):
        if len(self.saved_files) == 1:
            reveal_file(self.saved_files[0])
        else:
            open_folder(self._result_folder())

    def _retry(self):
        if self.tools:
            self._start_download()
        else:
            self._start_setup()

    def _download_another(self):
        # Só limpa o campo se ainda estiver com o link que acabou de ser baixado: se a pessoa
        # já colou um link novo (por exemplo, durante o download), ele fica
        same_link = self.url_entry.get().strip() == self.result_url
        self._hide_status()
        if same_link:
            self.url_entry.delete(0, "end")
            self._on_url_changed()
        self.url_entry.focus()

    def _on_close(self):
        if self.download:
            if not messagebox.askyesno("Download em andamento", "Um download está em andamento. Cancelar e sair?"):
                return
            self.download.cancel()
            self.download.wait(10)  # dá tempo de apagar os arquivos incompletos
        self.destroy()


if __name__ == "__main__":
    restore_library_path()
    ctk.set_appearance_mode("dark")
    App().mainloop()
