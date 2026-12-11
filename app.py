"""YT-dlp GUI — protótipo da interface.

Por enquanto esta tela NÃO baixa nada: a prévia do vídeo e o progresso são
simulados, só para vermos o visual e o fluxo antes de ligar o yt-dlp.
"""

import os
import subprocess
import sys
from pathlib import Path
from tkinter import filedialog

import customtkinter as ctk
from PIL import Image, ImageDraw

APP_NAME = "YT-dlp GUI"
APP_VERSION = "2.0"

# ---------------------------------------------------------------------------
# Cores — mude aqui para trocar o visual do app inteiro
# ---------------------------------------------------------------------------
BG = "#0e0e11"            # fundo da janela
CARD = "#17171c"          # fundo dos cartões
FIELD = "#212128"         # campos, menus e botões secundários
FIELD_HOVER = "#2b2b34"
BORDER = "#2e2e38"
TEXT = "#f4f4f6"
MUTED = "#8e8e9a"         # textos secundários
ACCENT = "#ff4d6d"        # cor de destaque (botão Baixar, seleção, progresso)
ACCENT_HOVER = "#e63e5c"
SUCCESS = "#3ddc97"

VIDEO_FORMATS = ["MP4", "MOV", "WEBM"]
AUDIO_FORMATS = ["MP3", "M4A", "WAV", "OPUS"]
VIDEO_QUALITIES = ["Melhor disponível", "2160p (4K)", "1440p", "1080p", "720p", "480p", "360p"]
AUDIO_QUALITIES = ["Melhor disponível", "320 kbps", "192 kbps", "128 kbps"]

DEFAULT_FOLDER = Path.home() / "Downloads" / "YT-dlp"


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


def short_path(path: Path) -> str:
    """Troca a pasta do usuário por ~ para o caminho caber na tela."""
    try:
        return str(Path("~") / path.relative_to(Path.home()))
    except ValueError:
        return str(path)


def placeholder_thumbnail(width: int = 320, height: int = 180) -> Image.Image:
    """Miniatura de exemplo (gradiente com botão de play), com cantos arredondados."""
    start, end = (255, 77, 109), (108, 77, 255)
    img = Image.new("RGB", (width, height))
    draw = ImageDraw.Draw(img)
    for x in range(width):
        t = x / (width - 1)
        color = tuple(int(s + (e - s) * t) for s, e in zip(start, end))
        draw.line([(x, 0), (x, height)], fill=color)

    cx, cy, r = width // 2, height // 2, 30
    draw.ellipse((cx - r, cy - r, cx + r, cy + r), fill=(255, 255, 255))
    draw.polygon([(cx - 9, cy - 14), (cx - 9, cy + 14), (cx + 15, cy)], fill=start)

    mask = Image.new("L", (width, height), 0)
    ImageDraw.Draw(mask).rounded_rectangle((0, 0, width - 1, height - 1), radius=20, fill=255)
    img.putalpha(mask)
    return img


class App(ctk.CTk):
    def __init__(self):
        super().__init__(fg_color=BG)
        self.title(APP_NAME)
        # A altura se ajusta sozinha ao conteúdo; o usuário só muda a largura
        self.minsize(600, 0)
        self.resizable(True, False)

        family = font_family()
        self.f_title = ctk.CTkFont(family=family, size=24, weight="bold")
        self.f_label = ctk.CTkFont(family=family, size=13, weight="bold")
        self.f_body = ctk.CTkFont(family=family, size=13)
        self.f_small = ctk.CTkFont(family=family, size=12)
        self.f_button = ctk.CTkFont(family=family, size=16, weight="bold")

        self.folder = DEFAULT_FOLDER
        self.progress_value = 0.0
        self.downloading = False

        root = ctk.CTkFrame(self, fg_color="transparent")
        root.pack(fill="both", expand=True, padx=24, pady=20)

        self._build_header(root)
        self._build_link_card(root)
        self._build_options_card(root)
        self._build_download_area(root)

    # ------------------------------------------------------------------ helpers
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

    def _option_menu(self, parent, values) -> ctk.CTkOptionMenu:
        return ctk.CTkOptionMenu(
            parent, values=values, height=40, corner_radius=10,
            fg_color=FIELD, button_color=FIELD, button_hover_color=FIELD_HOVER,
            text_color=TEXT, font=self.f_body,
            dropdown_fg_color=CARD, dropdown_hover_color=FIELD_HOVER,
            dropdown_text_color=TEXT, dropdown_font=self.f_body,
        )

    # ------------------------------------------------------------------ seções
    def _build_header(self, parent):
        header = ctk.CTkFrame(parent, fg_color="transparent")
        header.pack(fill="x", pady=(0, 16))
        header.grid_columnconfigure(0, weight=1)

        self._label(header, APP_NAME, font=self.f_title).grid(row=0, column=0, sticky="w")
        self._label(header, "Baixe vídeos e músicas em poucos cliques", font=self.f_small, color=MUTED,
                    height=18).grid(row=1, column=0, sticky="w")
        ctk.CTkLabel(header, text=f"v{APP_VERSION} · protótipo", font=self.f_small, text_color=MUTED,
                     fg_color=FIELD, corner_radius=8, height=26, padx=10).grid(row=0, column=1, rowspan=2)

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
        self._secondary_button(row, "Colar", self._paste).grid(row=0, column=1)

        # Prévia do vídeo (aparece depois que um link é colado)
        self.preview = ctk.CTkFrame(card, fg_color=FIELD, corner_radius=12)
        self.preview.grid_columnconfigure(1, weight=1)
        thumb = ctk.CTkImage(placeholder_thumbnail(), size=(128, 72))
        ctk.CTkLabel(self.preview, image=thumb, text="").grid(row=0, column=0, rowspan=3, padx=12, pady=12)
        self.preview_title = self._label(self.preview, "", wraplength=320, justify="left")
        self.preview_title.grid(row=0, column=1, sticky="sw", padx=(0, 12), pady=(12, 0))
        self.preview_meta = self._label(self.preview, "", font=self.f_small, color=MUTED, height=20)
        self.preview_meta.grid(row=1, column=1, sticky="nw", padx=(0, 12))
        self.preview_tag = ctk.CTkLabel(self.preview, text="", font=self.f_small, text_color=ACCENT,
                                        fg_color=CARD, corner_radius=6, height=22, padx=8)
        self.preview_tag.grid(row=2, column=1, sticky="nw", padx=(0, 12), pady=(0, 12))
        # Só aparece quando o link é de uma playlist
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
        self.mode.set("Vídeo")

        self._label(card, "Formato").grid(row=2, column=0, sticky="w", padx=(18, 6), pady=(14, 4))
        self.quality_label = self._label(card, "Qualidade")
        self.quality_label.grid(row=2, column=1, sticky="w", padx=(6, 18), pady=(14, 4))

        self.format_menu = self._option_menu(card, VIDEO_FORMATS)
        self.format_menu.grid(row=3, column=0, sticky="ew", padx=(18, 6))
        self.quality_menu = self._option_menu(card, VIDEO_QUALITIES)
        self.quality_menu.set("1080p")
        self.quality_menu.grid(row=3, column=1, sticky="ew", padx=(6, 18))

        folder_row = ctk.CTkFrame(card, fg_color="transparent")
        folder_row.grid(row=4, column=0, columnspan=2, sticky="ew", padx=18, pady=(14, 16))
        folder_row.grid_columnconfigure(0, weight=1)
        folder_field = ctk.CTkFrame(folder_row, fg_color=FIELD, corner_radius=10, height=40)
        folder_field.grid(row=0, column=0, sticky="ew", padx=(0, 8))
        folder_field.grid_propagate(False)
        folder_field.grid_rowconfigure(0, weight=1)
        folder_field.grid_columnconfigure(1, weight=1)
        self._label(folder_field, "Salvar em", height=20).grid(row=0, column=0, padx=(12, 8))
        self.folder_label = self._label(folder_field, short_path(self.folder), font=self.f_body, color=MUTED,
                                        height=20)
        self.folder_label.grid(row=0, column=1, sticky="ew", padx=(0, 12))
        self._secondary_button(folder_row, "Alterar", self._choose_folder).grid(row=0, column=1)

    def _build_download_area(self, parent):
        # O botão "Baixar" e o painel de progresso ocupam o mesmo lugar
        self.download_area = ctk.CTkFrame(parent, fg_color="transparent")
        self.download_area.pack(fill="x")

        self.download_button = ctk.CTkButton(
            self.download_area, text="Baixar", command=self._start_fake_download, height=52, corner_radius=12,
            fg_color=ACCENT, hover_color=ACCENT_HOVER, text_color="#ffffff", font=self.f_button,
        )
        self.download_button.pack(fill="x")

        self.progress_card = ctk.CTkFrame(self.download_area, fg_color=CARD, corner_radius=16,
                                          border_width=1, border_color=BORDER)
        self.progress_card.grid_columnconfigure(0, weight=1)
        self.progress_title = self._label(self.progress_card, "Baixando…")
        self.progress_title.grid(row=0, column=0, sticky="w", padx=18, pady=(14, 4))
        self.progress_percent = self._label(self.progress_card, "0%")
        self.progress_percent.grid(row=0, column=1, sticky="e", padx=18, pady=(14, 4))
        self.progress_bar = ctk.CTkProgressBar(self.progress_card, height=8, corner_radius=4,
                                               fg_color=FIELD, progress_color=ACCENT)
        self.progress_bar.grid(row=1, column=0, columnspan=2, sticky="ew", padx=18)
        self.progress_detail = self._label(self.progress_card, "", font=self.f_small, color=MUTED, height=20)
        self.progress_detail.grid(row=2, column=0, columnspan=2, sticky="w", padx=18, pady=(6, 0))

        buttons = ctk.CTkFrame(self.progress_card, fg_color="transparent")
        buttons.grid(row=3, column=0, columnspan=2, sticky="e", padx=18, pady=(8, 14))
        self.cancel_button = self._secondary_button(buttons, "Cancelar", self._finish_download)
        self.open_button = self._secondary_button(buttons, "Abrir pasta", lambda: open_folder(self.folder), width=110)
        self.new_button = ctk.CTkButton(
            buttons, text="Novo download", command=self._reset, width=130, height=40, corner_radius=10,
            fg_color=ACCENT, hover_color=ACCENT_HOVER, text_color="#ffffff", font=self.f_label,
        )

    # ------------------------------------------------------------------ ações
    def _paste(self):
        try:
            text = self.clipboard_get().strip()
        except Exception:
            return
        self.url_entry.delete(0, "end")
        self.url_entry.insert(0, text)
        self._on_url_changed()

    def _on_url_changed(self):
        url = self.url_entry.get().strip()
        if not url.startswith("http"):
            self.preview.grid_forget()
            return
        # Protótipo: dados de exemplo. Na versão real vêm do yt-dlp.
        is_playlist = "list=" in url
        self.preview_title.configure(text="Título do vídeo aparece aqui (exemplo de prévia)")
        self.preview_meta.configure(text="Nome do canal  ·  12:34")
        self.preview_tag.configure(text="Playlist · 24 vídeos" if is_playlist else "Vídeo")
        if is_playlist:
            self.playlist_switch.select()
            self.playlist_switch.grid(row=3, column=0, columnspan=2, sticky="w", padx=12, pady=(0, 12))
        else:
            self.playlist_switch.deselect()
            self.playlist_switch.grid_forget()
        self.preview.grid(row=2, column=0, columnspan=2, sticky="ew", padx=18, pady=(0, 16))

    def _on_mode_changed(self, mode: str):
        formats, qualities, default_quality = (
            (VIDEO_FORMATS, VIDEO_QUALITIES, "1080p") if mode == "Vídeo"
            else (AUDIO_FORMATS, AUDIO_QUALITIES, "Melhor disponível")
        )
        self.format_menu.configure(values=formats)
        self.format_menu.set(formats[0])
        self.quality_menu.configure(values=qualities)
        self.quality_menu.set(default_quality)

    def _choose_folder(self):
        chosen = filedialog.askdirectory(initialdir=self.folder if self.folder.exists() else Path.home())
        if chosen:
            self.folder = Path(chosen)
            self.folder_label.configure(text=short_path(self.folder))

    # ------------------------------------------------------- download simulado
    def _start_fake_download(self):
        self.downloading = True
        self.progress_value = 0.0
        self.progress_bar.set(0)
        self.progress_percent.configure(text="0%")
        self.progress_bar.configure(progress_color=ACCENT)
        self.progress_title.configure(text="Baixando…", text_color=TEXT)
        self.new_button.pack_forget()
        self.open_button.pack_forget()
        self.cancel_button.pack(side="left")
        self.download_button.pack_forget()
        self.progress_card.pack(fill="x")
        self._fake_step()

    def _fake_step(self):
        if not self.downloading:
            return
        self.progress_value = min(1.0, self.progress_value + 0.008)
        self.progress_bar.set(self.progress_value)
        self.progress_percent.configure(text=f"{self.progress_value:.0%}")
        remaining = int((1 - self.progress_value) * 20)
        self.progress_detail.configure(text=f"5.2 MB/s  ·  0:{remaining:02d} restantes")
        if self.progress_value >= 1.0:
            self._finish_download(success=True)
        else:
            self.after(40, self._fake_step)

    def _finish_download(self, success: bool = False):
        self.downloading = False
        self.cancel_button.pack_forget()
        if success:
            self.progress_title.configure(text="Concluído ✓", text_color=SUCCESS)
            self.progress_bar.configure(progress_color=SUCCESS)
            self.progress_detail.configure(text=f"Salvo em {short_path(self.folder)}")
        else:
            self.progress_title.configure(text="Cancelado", text_color=MUTED)
            self.progress_detail.configure(text="O download foi interrompido.")
        self.open_button.pack(side="left", padx=(0, 8))
        self.new_button.pack(side="left")

    def _reset(self):
        self.progress_card.pack_forget()
        self.download_button.pack(fill="x")


if __name__ == "__main__":
    ctk.set_appearance_mode("dark")
    App().mainloop()
