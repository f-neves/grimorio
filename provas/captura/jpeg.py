"""O JPEG 95 que o Prova Captura grava muda o que o leitor de texto lê?

    python jpeg.py <pasta de trabalho> <resultado.md>

Baixa o PP-OCRv6 small (soma conferida) e dez cartas do Scryfall. Põe cada carta numa mesa, com
inclinação, desfoque, pouca luz e ruído, do tamanho que ela tem na moldura. O mesmo quadro é lido
sem compressão e depois do JPEG, nos mesmos recortes. Nenhuma imagem é gravada nem mostrada.
"""

import hashlib
import io
import json
import sys
import time
import urllib.parse
import urllib.request
from concurrent.futures import ProcessPoolExecutor
from pathlib import Path

import numpy as np
from PIL import Image, ImageFilter

PADDLE = "https://huggingface.co/PaddlePaddle/PP-OCRv6_small_rec_onnx/resolve/b8f84f0b80c529de40b4fbb3544b84fa7233a513/"
SUMS = {
    "inference.onnx": "5435fd747c9e0efe15a96d0b378d5bd157e9492ed8fd80edf08f30d02fa24634",
    "inference.yml": "ab078671bb49f06228eadccd34f1bb501e157f7a047095ffb943ba81512c77d1",
}
HEADERS = {"User-Agent": "prova-captura/0.1", "Accept": "*/*"}
CARDS = ["Lightning Bolt", "Counterspell", "Llanowar Elves", "Serra Angel", "Dark Ritual",
         "Giant Growth", "Swords to Plowshares", "Shock", "Opt", "Cultivate"]
# Faixas da carta, em fração: esquerda, topo, largura e altura.
STRIPS = {"nome": (0.04, 0.03, 0.72, 0.075), "rodape1": (0.04, 0.925, 0.30, 0.022), "rodape2": (0.04, 0.945, 0.30, 0.022)}
# Largura e altura do quadro em pé, e quantas vezes ele passa pelo JPEG. A foto recortada passa duas.
SIZES = {"ao vivo 1280x960": (960, 1280, 1), "alta 1920x1440": (1440, 1920, 1), "foto recortada": (1920, 2560, 2)}
# Desfoque em pontos a cada 1280 de altura, luz, ruído e inclinação.
SCENES = {"boa": (0.4, 1.0, 2, 0.01), "desfocada": (1.3, 0.9, 3, 0.03), "escura": (0.6, 0.35, 7, 0.03)}


def fetch(url):
    with urllib.request.urlopen(urllib.request.Request(url, headers=HEADERS), timeout=60) as answer:
        return answer.read()


def solve(src, dst):
    """Os oito números da perspectiva que leva cada ponto de `dst` ao de `src`, como o PIL pede."""
    rows, values = [], []
    for (x, y), (u, v) in zip(dst, src):
        rows += [[x, y, 1, 0, 0, 0, -u * x, -u * y], [0, 0, 0, x, y, 1, -v * x, -v * y]]
        values += [u, v]
    return np.linalg.solve(np.array(rows, float), np.array(values, float))


def scene(card, size, look, seed):
    """A carta na mesa, e os quatro cantos dela no quadro."""
    width, height, _ = size
    blur, light, noise, tilt = look
    rng = np.random.default_rng(seed)
    tall = 0.65 * height
    wide = tall * 63 / 88
    corners = [(width / 2 + sx * wide / 2, height / 2 + sy * tall / 2) for sx, sy in ((-1, -1), (1, -1), (1, 1), (-1, 1))]
    corners = [(x + rng.uniform(-tilt, tilt) * wide, y + rng.uniform(-tilt, tilt) * wide) for x, y in corners]
    table = np.clip(rng.normal((60, 66, 74), 14, (height // 4, width // 4, 3)), 0, 255).astype(np.uint8)
    frame = Image.fromarray(table).resize((width, height), Image.BICUBIC)
    flat = [(0, 0), (card.width, 0), (card.width, card.height), (0, card.height)]
    how = solve(flat, corners)
    frame.paste(card.transform((width, height), Image.PERSPECTIVE, how, Image.BICUBIC), (0, 0),
                Image.new("L", card.size, 255).transform((width, height), Image.PERSPECTIVE, how, Image.BICUBIC))
    frame = frame.filter(ImageFilter.GaussianBlur(blur * height / 1280))
    pixels = np.asarray(frame, dtype=np.float32) * light + rng.normal(0, noise, (height, width, 1))
    return Image.fromarray(np.clip(pixels, 0, 255).astype(np.uint8)), corners


def as_camera(frame):
    """O que a câmera entrega: o cinza inteiro e a cor pela metade, sem compressão."""
    y, cb, cr = frame.convert("YCbCr").split()
    half = (frame.width // 2, frame.height // 2)
    cb, cr = (c.resize(half, Image.BOX).resize(frame.size, Image.BILINEAR) for c in (cb, cr))
    return Image.merge("YCbCr", (y, cb, cr)).convert("RGB")


def as_jpeg(frame, times):
    for _ in range(times):
        data = io.BytesIO()
        frame.save(data, "JPEG", quality=95, subsampling=2)
        frame = Image.open(data).convert("RGB")
    return frame, data.getbuffer().nbytes


def strip(frame, corners, box):
    """Endireita uma faixa da carta para 48 de altura, que é o que o leitor pede."""
    x, y, w, h = box
    # Um plano da carta em que a faixa sai com 48 de altura.
    tall = 48 / h
    wide = tall * 63 / 88
    out = (min(320, round(w * wide)), 48)
    flat = [(-x * wide, -y * tall), ((1 - x) * wide, -y * tall), ((1 - x) * wide, (1 - y) * tall), (-x * wide, (1 - y) * tall)]
    return frame.transform(out, Image.PERSPECTIVE, solve(corners, flat), Image.BICUBIC)


SESSION = TABLE = None


def ready(folder):
    global SESSION, TABLE
    import onnxruntime
    import yaml

    options = onnxruntime.SessionOptions()
    options.intra_op_num_threads = 1
    SESSION = onnxruntime.InferenceSession(str(Path(folder) / "inference.onnx"), options, providers=["CPUExecutionProvider"])
    config = yaml.safe_load((Path(folder) / "inference.yml").read_text(encoding="utf-8"))
    TABLE = [""] + list(config["PostProcess"]["character_dict"]) + [" "]


def read(image):
    pixels = (np.asarray(image, dtype=np.float32)[:, :, ::-1] / 255 - 0.5) / 0.5
    feed = np.zeros((1, 3, 48, 320), dtype=np.float32)
    feed[0, :, :, :image.width] = pixels.transpose(2, 0, 1)
    best = SESSION.run(None, {SESSION.get_inputs()[0].name: feed})[0][0].argmax(axis=1)
    return "".join(TABLE[now] for before, now in zip([0, *best], best) if now != before and now != 0).strip()


def compare(job):
    name, png, size_name, scene_name, seed = job
    size = SIZES[size_name]
    frame, corners = scene(Image.open(io.BytesIO(png)).convert("RGB"), size, SCENES[scene_name], seed)
    raw = as_camera(frame)
    packed, weight = as_jpeg(raw, size[2])
    texts = {label: (read(strip(raw, corners, box)), read(strip(packed, corners, box))) for label, box in STRIPS.items()}
    return name, size_name, scene_name, texts, weight


def main():
    work, report = Path(sys.argv[1]), Path(sys.argv[2])
    work.mkdir(parents=True, exist_ok=True)
    for name, digest in SUMS.items():
        data = fetch(PADDLE + name)
        if hashlib.sha256(data).hexdigest() != digest:
            sys.exit(f"::error::a soma de {name} não confere")
        (work / name).write_bytes(data)

    images, footers = {}, {}
    for name in CARDS:
        card = json.loads(fetch("https://api.scryfall.com/cards/named?exact=" + urllib.parse.quote(name)))
        time.sleep(0.6)  # o limite deles é de 2 pedidos por segundo
        images[name] = fetch(card["image_uris"]["png"])
        footers[name] = card["collector_number"]

    jobs = [(name, images[name], size, look, 100 * at + spot)
            for at, name in enumerate(CARDS) for size in SIZES for spot, look in enumerate(SCENES)]
    with ProcessPoolExecutor(initializer=ready, initargs=(str(work),)) as pool:
        results = list(pool.map(compare, jobs))

    lines = ["| Quadro | Cena | Textos iguais com e sem JPEG | Nome certo: sem, com | Número certo: sem, com | JPEG do quadro inteiro |", "|---|---|---|---|---|---|"]
    changes = []
    for size in SIZES:
        for look in SCENES:
            here = [r for r in results if r[1] == size and r[2] == look]
            same = sum(a == b for r in here for a, b in r[3].values())
            named = [sum(r[3]["nome"][side] == r[0] for r in here) for side in (0, 1)]
            number = [sum(footers[r[0]].lstrip("0") in r[3]["rodape1"][side].replace(" ", "") for r in here) for side in (0, 1)]
            weight = sum(r[4] for r in here) // len(here)
            lines.append(f"| {size} | {look} | {same} de {3 * len(here)} | {named[0]}, {named[1]} | {number[0]}, {number[1]} | {weight} |")
            changes += [f"| {size} | {look} | {r[0]}, {label} | `{a}` | `{b}` |" for r in here for label, (a, b) in r[3].items() if a != b]
    lines += ["", f"{len(changes)} de {3 * len(results)} textos mudaram.", ""]
    if changes:
        lines += ["| Quadro | Cena | Recorte | Sem JPEG | Com JPEG |", "|---|---|---|---|---|", *changes]
    report.write_text("\n".join(lines) + "\n", encoding="utf-8")
    print("\n".join(lines))


if __name__ == "__main__":
    main()
