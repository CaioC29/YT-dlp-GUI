"""Gera os ícones do app a partir do icon.svg.

O app não precisa deste script: ele usa os arquivos prontos. Rode só depois de mudar o
icon.svg (precisa do Python):

    pip install pillow
    python assets/gerar_icones.py

Cria, nesta mesma pasta:
- icon.png  (512 px): ícone da janela no macOS e no Linux
- icon.ico  (16 a 256 px): ícone da janela e do .exe no Windows
- icon.icns (até 1024 px): ícone do app no macOS

O Pillow não lê SVG, então este script desenha os <path> do SVG direto. Ele entende
os comandos mais comuns (M, L, H, V, C e Z, maiúsculos ou minúsculos), formas preenchidas
(fill) e traços (stroke e stroke-width, sempre com pontas e cantos arredondados), com o
estilo na classe (<style>) ou no próprio <path>. Se um dia o SVG usar outra coisa (arcos,
gradientes...), exporte um PNG de 1024 px no seu editor e troque este script por um
Image.open("icon.png").
"""

import re
import xml.etree.ElementTree as ET
from pathlib import Path

from PIL import Image, ImageDraw

HERE = Path(__file__).resolve().parent
MASTER = 1024        # tamanho da imagem principal, de onde saem as outras
SUPERSAMPLE = 4      # desenha pelo menos 4x maior e reduz: deixa as bordas suaves
CURVE_STEPS = 32     # quantos pedaços de reta formam cada curva

ICO_SIZES = (16, 20, 24, 32, 40, 48, 64, 128, 256)


def _styles(root) -> dict[str, dict[str, str]]:
    """Lê as regras do <style>: '.cls-1{fill:#5865f2}' vira {"cls-1": {"fill": "#5865f2"}}."""
    styles = {}
    for style in root.iter("{http://www.w3.org/2000/svg}style"):
        for name, rules in re.findall(r"\.([\w-]+)\s*\{([^}]*)\}", style.text or ""):
            styles[name] = dict(re.findall(r"([\w-]+)\s*:\s*([^;\s]+)", rules))
    return styles


def _path_to_polygons(d: str) -> list[list[tuple[float, float]]]:
    """Transforma o 'd' de um <path> em listas de pontos (uma por forma ou traço)."""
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
                    polygons.append(points + [start])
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
    """Desenha o SVG no tamanho dado."""
    root = ET.parse(svg_file).getroot()
    _, _, width, height = (float(v) for v in root.get("viewBox").split())
    big = size * max(SUPERSAMPLE, MASTER // size)
    styles = _styles(root)

    image = Image.new("RGBA", (big, big), (0, 0, 0, 0))
    draw = ImageDraw.Draw(image)
    for path in root.iter("{http://www.w3.org/2000/svg}path"):
        style = styles.get(path.get("class", ""), {}) | path.attrib
        fill, stroke = style.get("fill", "#000000"), style.get("stroke", "none")
        line = float(style.get("stroke-width", 1)) * big / width
        for polygon in _path_to_polygons(path.get("d")):
            points = [(px * big / width, py * big / height) for px, py in polygon]
            if fill != "none":
                draw.polygon(points, fill=fill)
            if stroke != "none":
                draw.line(points, fill=stroke, width=round(line))
                for px, py in points:  # um círculo em cada ponto arredonda pontas e cantos
                    draw.ellipse((px - line / 2, py - line / 2, px + line / 2, py + line / 2), fill=stroke)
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
