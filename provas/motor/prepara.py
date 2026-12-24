"""Monta as entradas da prova: recortes de texto desenhado e de dez cartas do Scryfall.

    python prepara.py <pasta de trabalho>

Grava `entradas/rec/*.bin` e `entradas/embed/*.bin` no formato do `comum/io.rs`.
As imagens ficam só na memória: nada é gravado em imagem nem escrito no registro.
"""

import io
import json
import struct
import sys
import time
import urllib.parse
import urllib.request
from pathlib import Path

import numpy as np
from PIL import Image, ImageDraw, ImageFont

REC = (48, 320)
EMBED = (448, 320)
FONTS = [
    "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
    "/usr/share/fonts/truetype/dejavu/DejaVuSerif-Bold.ttf",
]
NAMES = [
    "Rampant Growth",
    "Empurrão Fatal",
    "Vislumbrar o Núcleo",
    "Mercador Cinzento de Asfódelos",
    "Coração de Kiran",
    "Açoite das Sombras",
    "Dissection Practice",
    "Potioner's Trove",
    "Lim-Dûl's Vault",
    "Æther Vial",
]
FOOTERS = [
    "U 0079",
    "SOS • EN",
    "SOS ★ PT",
    "0123/280 R",
    "C 0057 ★",
    "AER • PT",
    "M 0001 PRM ★ EN",
    "210/264 U",
]
CARDS = [
    "Lightning Bolt",
    "Counterspell",
    "Llanowar Elves",
    "Serra Angel",
    "Dark Ritual",
    "Giant Growth",
    "Swords to Plowshares",
    "Shock",
    "Opt",
    "Cultivate",
]
# Faixas da carta, em fração: esquerda, topo, largura e altura.
STRIPS = {
    "nome": (0.04, 0.03, 0.72, 0.075),
    "tipo": (0.06, 0.565, 0.70, 0.060),
    "rodape1": (0.04, 0.925, 0.30, 0.022),
    "rodape2": (0.04, 0.945, 0.30, 0.022),
}
HEADERS = {"User-Agent": "prova-motor/0.1", "Accept": "*/*"}


def save(path, array):
    array = np.ascontiguousarray(array, dtype="<f4")
    with open(path, "wb") as out:
        out.write(struct.pack("<I", array.ndim))
        out.write(struct.pack(f"<{array.ndim}I", *array.shape))
        out.write(array.tobytes())


def for_rec(image):
    """Como o PaddleOCR prepara a linha: altura 48, proporção mantida, resto preenchido."""
    height, width = REC
    image = image.convert("RGB")
    wide = min(width, max(1, round(image.width * height / image.height)))
    pixels = np.asarray(image.resize((wide, height), Image.BILINEAR), dtype=np.float32)
    pixels = pixels[:, :, ::-1]  # BGR, como no programa de referência
    pixels = (pixels / 255.0 - 0.5) / 0.5
    out = np.zeros((1, 3, height, width), dtype=np.float32)
    out[0, :, :, :wide] = pixels.transpose(2, 0, 1)
    return out


def for_embed(image):
    """A normalização não importa para a prova: os três motores recebem os mesmos números."""
    height, width = EMBED
    pixels = np.asarray(image.convert("RGB").resize((width, height), Image.BILINEAR), dtype=np.float32) / 255.0
    pixels = (pixels - np.array([0.485, 0.456, 0.406], dtype=np.float32)) / np.array([0.229, 0.224, 0.225], dtype=np.float32)
    return pixels.transpose(2, 0, 1)[None]


def drawn(text, font_path, size, dark):
    font = ImageFont.truetype(font_path, size)
    left, top, right, bottom = font.getbbox(text)
    pad = size // 3
    image = Image.new("RGB", (right - left + 2 * pad, bottom - top + 2 * pad), (20, 20, 20) if dark else (235, 230, 215))
    ImageDraw.Draw(image).text((pad - left, pad - top), text, font=font, fill=(240, 240, 240) if dark else (25, 25, 25))
    return image


def fetch(url):
    request = urllib.request.Request(url, headers=HEADERS)
    with urllib.request.urlopen(request, timeout=30) as answer:
        return answer.read()


def card_image(name):
    card = json.loads(fetch("https://api.scryfall.com/cards/named?exact=" + urllib.parse.quote(name)))
    time.sleep(0.6)  # o limite deles é de 2 pedidos por segundo
    image = Image.open(io.BytesIO(fetch(card["image_uris"]["png"])))
    image.load()
    return image


def main():
    work = Path(sys.argv[1])
    rec = work / "entradas" / "rec"
    embed = work / "entradas" / "embed"
    rec.mkdir(parents=True, exist_ok=True)
    embed.mkdir(parents=True, exist_ok=True)
    expected = {}

    count = 0
    for at, text in enumerate(NAMES + FOOTERS):
        is_footer = at >= len(NAMES)
        for size in (14, 28) if is_footer else (24, 40):
            for font in FONTS:
                count += 1
                key = f"d{count:03d}"
                save(rec / f"{key}.bin", for_rec(drawn(text, font, size, dark=is_footer)))
                expected[key] = text

    rng = np.random.default_rng(7)
    save(embed / "r001.bin", rng.standard_normal((1, 3, *EMBED), dtype=np.float32))
    save(embed / "r002.bin", np.zeros((1, 3, *EMBED), dtype=np.float32))

    for at, name in enumerate(CARDS, 1):
        image = card_image(name)
        save(embed / f"c{at:03d}.bin", for_embed(image))
        for label, (x, y, w, h) in STRIPS.items():
            box = (round(x * image.width), round(y * image.height), round((x + w) * image.width), round((y + h) * image.height))
            save(rec / f"c{at:03d}-{label}.bin", for_rec(image.crop(box)))
        expected[f"c{at:03d}-nome"] = name

    (work / "esperado.json").write_text(json.dumps(expected, ensure_ascii=False, indent=1), encoding="utf-8")
    print(f"{len(list(rec.glob('*.bin')))} recortes de texto, {len(list(embed.glob('*.bin')))} entradas da rede da arte")


main()
