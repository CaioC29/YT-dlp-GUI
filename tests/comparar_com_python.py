"""Confere se o Rust monta os mesmos comandos do yt-dlp que o app em Python.

Uso:  .venv\\Scripts\\python.exe tests\\comparar_com_python.py

Só existe durante a migração: sai junto com o código em Python (veja docs/migracao-rust.md).
"""

import json
import re
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT))
sys.dont_write_bytecode = True

from downloader import Request, build_command  # noqa: E402
from tools import Tools  # noqa: E402

# Os mesmos casos, na mesma ordem, do teste print_commands (src/downloader.rs)
CASES = [
    (False, "MP4", "1080p"), (False, "MP4", "2160p (4K)"), (False, "MP4", "Melhor disponível"),
    (False, "MOV", "720p"), (False, "WEBM", "1440p"),
    (True, "MP3", "320 kbps"), (True, "WAV", "Melhor disponível"),
]
URLS = ["youtu.be/abc", "https://vimeo.com/1"]

output = subprocess.run(["cargo", "test", "print_commands", "--", "--nocapture"], cwd=ROOT, capture_output=True,
                        encoding="utf-8")
if output.returncode != 0:
    sys.exit(output.stderr)
rust = [json.loads(line) for line in re.findall(r"CMD (\[.*\])", output.stdout)]

tools = Tools(ytdlp=Path("Y"), ffmpeg_dir=Path("F"), deno=Path("D"))
python = [build_command(tools, Request(url, audio, fmt, quality, Path("P"), playlist), Path("T"))[1:]
          for audio, fmt, quality in CASES for url in URLS for playlist in (False, True)]

if len(rust) != len(python):
    sys.exit(f"ERRO: {len(rust)} comandos do Rust e {len(python)} do Python")
different = [(r, p) for r, p in zip(rust, python) if r != p]
for r, p in different:
    print("Rust:  ", r, "\nPython:", p, "\n")
if different:
    sys.exit(f"ERRO: {len(different)} comandos diferentes")
print(f"OK: {len(rust)} comandos iguais")
