"""Gera os ícones do app a partir do icon.svg.

Rode depois de mudar o icon.svg:   .venv\\Scripts\\python.exe assets\\gerar_icones.py

Cria, nesta mesma pasta:
- icon.png  (512 px): ícone da janela no macOS e no Linux
- icon.ico  (16 a 256 px): ícone da janela e do .exe no Windows
- icon.icns (até 1024 px): ícone do app no macOS

O Pillow não lê SVG, então este script desenha os <path> do SVG direto. Ele entende
os comandos mais comuns (M, L, H, V, C e Z, maiúsculos ou minúsculos) e a cor de
preenchimento por classe (<style>) ou pelo atributo fill. Se um dia o SVG usar outra
coisa (arcos, gradientes...), exporte um PNG de 1024 px no seu editor e troque este
script por um Image.open("icon.png").
"""

import re
import xml.etree.ElementTree as ET
from pathlib import Path

from PIL import Image, ImageDraw

HERE = Path(__file__).resolve().parent
MASTER = 1024        # tamanho da imagem principal, de onde saem as outras
SUPERSAMPLE = 4      # desenha 4x maior e reduz: deixa as bordas suaves
CURVE_STEPS = 32     # quantos pedaços de reta formam cada curva

# Versão para tamanhos pequenos (até SMALL px: barra de título e barra de tarefas).
# No tamanho original, o fundo #222023 some na barra de tarefas escura do Windows, os
# cantos viram curvas de 2 ou 3 pixels e a seta parece encostar na borda. Então, aqui:
# - o fundo fica um pouco mais claro (SMALL_BACKGROUND)
# - os cantos ganham SMALL_EXTRA_RADIUS pixels a mais de raio
# - a seta fica menor (SMALL_DRAWING_SCALE), com mais espaço até a borda
# CORNER é o raio dos cantos no icon.svg (142,8 de 1000). O primeiro <path> do SVG
# precisa ser o fundo.
SMALL = 48
SMALL_BACKGROUND = "#34333b"
SMALL_EXTRA_RADIUS = 1.5
SMALL_DRAWING_SCALE = 0.82
CORNER = 0.1428
ICO_SIZES = (16, 20, 24, 32, 40, 48, 64, 128, 256)


def _colors_from_style(root) -> dict[str, str]:
    """Lê as regras '.cls-1{fill:#222023}' do <style>."""
    colors = {}
    for style in root.iter("{http://www.w3.org/2000/svg}style"):
        for name, fill in re.findall(r"\.([\w-]+)\s*\{[^}]*?fill\s*:\s*([^;}\s]+)", style.text or ""):
            colors[name] = fill
    return colors


def _path_to_polygons(d: str) -> list[list[tuple[float, float]]]:
    """Transforma o 'd' de um <path> em listas de pontos (uma por forma fechada)."""
    tokens = re.findall(r"[MmLlHhVvCcZz]|-?(?:\d+\.?\d*|\.\d+)(?:e-?\d+)?", d)
    polygons, points = [], []
    x = y = 0.0
    start = (0.0, 0.0)
    command = None
    i = 0

    def number() -> float:
        nonlocal i
        i += 1
        return float(tokens[i - 1])

    while i < len(tokens):
        if tokens[i].isalpha():
            command = tokens[i]
            i += 1
            if command in "Zz":
                if points:
                    polygons.append(points)
                points = []
                x, y = start
                continue
        relative = command.islower()
        dx, dy = (x, y) if relative else (0.0, 0.0)
        kind = command.upper()
        if kind == "M":
            if points:
                polygons.append(points)
            x, y = number() + dx, number() + dy
            start = (x, y)
            points = [(x, y)]
            command = "l" if relative else "L"  # números seguidos depois de um M são retas
        elif kind == "L":
            x, y = number() + dx, number() + dy
            points.append((x, y))
        elif kind == "H":
            x = number() + dx
            points.append((x, y))
        elif kind == "V":
            y = number() + dy
            points.append((x, y))
        elif kind == "C":
            x1, y1 = number() + dx, number() + dy
            x2, y2 = number() + dx, number() + dy
            x3, y3 = number() + dx, number() + dy
            x0, y0 = x, y
            for step in range(1, CURVE_STEPS + 1):
                t = step / CURVE_STEPS
                a, b, c, e = (1 - t) ** 3, 3 * (1 - t) ** 2 * t, 3 * (1 - t) * t ** 2, t ** 3
                points.append((a * x0 + b * x1 + c * x2 + e * x3, a * y0 + b * y1 + c * y2 + e * y3))
            x, y = x3, y3
        else:
            raise ValueError(f"Comando de SVG não suportado: {command}")
    if points:
        polygons.append(points)
    return polygons


def render(svg_file: Path, size: int) -> Image.Image:
    """Desenha o SVG no tamanho dado. Até SMALL px, usa a versão para tamanhos pequenos."""
    root = ET.parse(svg_file).getroot()
    _, _, width, height = (float(v) for v in root.get("viewBox").split())
    big = size * SUPERSAMPLE
    colors = _colors_from_style(root)
    small = size <= SMALL
    scale = SMALL_DRAWING_SCALE if small else 1.0

    def to_pixels(px: float, py: float) -> tuple[float, float]:
        # Reduz o desenho em volta do centro (nos tamanhos pequenos) e converte para pixels
        px = width / 2 + (px - width / 2) * scale
        py = height / 2 + (py - height / 2) * scale
        return px * big / width, py * big / height

    image = Image.new("RGBA", (big, big), (0, 0, 0, 0))
    draw = ImageDraw.Draw(image)
    for index, path in enumerate(root.iter("{http://www.w3.org/2000/svg}path")):
        if small and index == 0:
            # O primeiro <path> é o fundo: nos tamanhos pequenos vira um quadrado mais claro
            # e com cantos mais arredondados (veja SMALL_BACKGROUND)
            radius = (size * CORNER + SMALL_EXTRA_RADIUS) * SUPERSAMPLE
            draw.rounded_rectangle((0, 0, big - 1, big - 1), radius=radius, fill=SMALL_BACKGROUND)
            continue
        fill = path.get("fill") or colors.get(path.get("class", ""), "#000000")
        for polygon in _path_to_polygons(path.get("d")):
            draw.polygon([to_pixels(px, py) for px, py in polygon], fill=fill)
    return image.resize((size, size), Image.LANCZOS)


def main() -> None:
    master = render(HERE / "icon.svg", MASTER)
    master.resize((512, 512), Image.LANCZOS).save(HERE / "icon.png")
    icons = [render(HERE / "icon.svg", size) for size in ICO_SIZES]
    icons[-1].save(HERE / "icon.ico", sizes=[icon.size for icon in icons], append_images=icons[:-1])
    master.save(HERE / "icon.icns")
    print("Ícones gerados em", HERE)


if __name__ == "__main__":
    main()
