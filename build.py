"""Empacota o app num executável com o PyInstaller.

Uso (uma vez: .venv\\Scripts\\python.exe -m pip install pyinstaller):
    .venv\\Scripts\\python.exe build.py

O resultado fica na pasta dist/:
- Windows: YT-dlp-GUI.exe (um arquivo só)
- macOS:   YT-dlp-GUI.app (o formato normal de app do Mac)
- Linux:   YT-dlp-GUI (um arquivo só)

O GitHub Actions (.github/workflows/release.yml) roda este mesmo script nos três
sistemas a cada versão nova. O yt-dlp, o ffmpeg e o Deno não vão dentro do
executável: o app baixa na primeira vez que é aberto (veja tools.py).
"""

import sys

import PyInstaller.__main__

NAME = "YT-dlp-GUI"

args = [
    "app.py",
    "--name", NAME,
    "--windowed",      # sem a janela preta de console
    "--noconfirm",     # apaga o resultado anterior sem perguntar
    "--clean",
    # Os ícones que o app usa na janela (veja app.asset)
    "--add-data", "assets/icon.png:assets",
    "--add-data", "assets/icon.ico:assets",
]

if sys.platform == "win32":
    args += ["--onefile", "--icon", "assets/icon.ico"]
elif sys.platform == "darwin":
    # No Mac, o normal é uma pasta .app (o --onefile com .app está sendo descontinuado)
    args += ["--icon", "assets/icon.icns", "--osx-bundle-identifier", "io.github.caioc29.ytdlpgui"]
else:
    args += ["--onefile"]

PyInstaller.__main__.run(args)
