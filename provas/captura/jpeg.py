"""O JPEG 95 que o Prova Captura grava muda o que os leitores de texto leem?

    python jpeg.py <pasta de trabalho> <resultado.md>

Baixa o PP-OCRv6 small e o tiny (soma conferida) e dez cartas do Scryfall. Põe cada carta numa mesa,
com inclinação, desfoque, pouca luz e ruído, do tamanho que ela tem na moldura. O mesmo quadro é
lido de três jeitos, nos mesmos recortes: sem compressão; como JPEG; e, na foto, como a versão
menor a guarda, com o JPEG da câmera recortado na moldura e comprimido de novo. Nenhuma imagem é
gravada nem mostrada.
"""

import hashlib
import io
import json
import re
import sys
import time
import urllib.parse
import urllib.request
from concurrent.futures import ProcessPoolExecutor
from pathlib import Path

import numpy as np
from PIL import Image, ImageFilter

HUB = "https://huggingface.co/PaddlePaddle/PP-OCRv6_"
READERS = {
    "small": ("small_rec_onnx/resolve/b8f84f0b80c529de40b4fbb3544b84fa7233a513/",
              "5435fd747c9e0efe15a96d0b378d5bd157e9492ed8fd80edf08f30d02fa24634"),
    "tiny": ("tiny_rec_onnx/resolve/2612ab37152ae0a677521bae4e1e3d4fb4cf7c30/",
             "9ef676d6ed3c88256a2d92c640c44f25b0c40947e111b14b8be8f594091563e6"),
}
HEADERS = {"User-Agent": "prova-captura/0.1", "Accept": "*/*"}
CARDS = ["Lightning Bolt", "Counterspell", "Llanowar Elves", "Serra Angel", "Dark Ritual",
         "Giant Growth", "Swords to Plowshares", "Shock", "Opt", "Cultivate"]
# Faixas da carta, em fração: esquerda, topo, largura e altura.
STRIPS = {"nome": (0.04, 0.03, 0.72, 0.075), "rodape1": (0.04, 0.925, 0.30, 0.022), "rodape2": (0.04, 0.945, 0.30, 0.022)}
# Largura e altura do quadro em pé. A imagem do Scryfall tem 1040 de altura: na foto ela é esticada.
SIZES = {"ao vivo 1280x960": (960, 1280), "alta 1920x1440": (1440, 1920), "foto 4032x3024": (3024, 4032)}
# Desfoque em pontos a cada 1280 de altura, luz, ruído e inclinação. A última é para falhar em parte.
SCENES = {"boa": (0.4, 1.0, 2, 0.01), "desfocada": (1.3, 0.9, 3, 0.03), "escura": (0.6, 0.35, 7, 0.03), "no limite": (2.1, 0.5, 6, 0.03)}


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
    width, height = size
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


def jpeg(frame):
    data = io.BytesIO()
    frame.save(data, "JPEG", quality=95, subsampling=2)
    return Image.open(data).convert("RGB")


def as_kept(frame):
    """A foto da versão menor: o JPEG da câmera, deitado como o sensor, recortado e comprimido de novo.

    A conta do recorte é a do Shot.kt: moldura de 65% da altura, com 15% de margem de cada lado.
    """
    lying = jpeg(frame.transpose(Image.ROTATE_90))
    tall = 0.65 * 1.3 * lying.width
    wide = 0.65 * 63 / 88 * 1.3 * lying.width
    left, top = int((lying.width - tall) / 2) & ~1, int((lying.height - wide) / 2) & ~1
    part = jpeg(lying.crop((left, top, lying.width - left, lying.height - top)))
    whole = lying.copy()
    whole.paste(part, (left, top))
    return whole.transpose(Image.ROTATE_270)


def strip(frame, corners, box):
    """Endireita uma faixa da carta para 48 de altura, que é o que o leitor pede."""
    x, y, w, h = box
    # Um plano da carta em que a faixa sai com 48 de altura.
    tall = 48 / h
    wide = tall * 63 / 88
    out = (round(w * wide), 48)
    flat = [(-x * wide, -y * tall), ((1 - x) * wide, -y * tall), ((1 - x) * wide, (1 - y) * tall), (-x * wide, (1 - y) * tall)]
    return frame.transform(out, Image.PERSPECTIVE, solve(corners, flat), Image.BICUBIC)


LOADED = {}


def ready(folder):
    import onnxruntime
    import yaml

    options = onnxruntime.SessionOptions()
    options.intra_op_num_threads = 1
    for name in READERS:
        session = onnxruntime.InferenceSession(str(Path(folder) / f"{name}.onnx"), options, providers=["CPUExecutionProvider"])
        config = yaml.safe_load((Path(folder) / f"{name}.yml").read_text(encoding="utf-8"))
        LOADED[name] = session, [""] + list(config["PostProcess"]["character_dict"]) + [" "]


def read(reader, image):
    session, table = LOADED[reader]
    pixels = (np.asarray(image, dtype=np.float32)[:, :, ::-1] / 255 - 0.5) / 0.5
    # A faixa inteira, na proporção dela: o leitor aceita qualquer largura.
    feed = np.zeros((1, 3, 48, max(320, image.width)), dtype=np.float32)
    feed[0, :, :, :image.width] = pixels.transpose(2, 0, 1)
    best = session.run(None, {session.get_inputs()[0].name: feed})[0][0].argmax(axis=1)
    return "".join(table[now] for before, now in zip([0, *best], best) if now != before and now != 0).strip()


def number_in(text):
    """O número do rodapé: o primeiro inteiro da linha, sem os zeros da frente. 193 não é 93."""
    found = re.search(r"\d+", text)
    return found.group(0).lstrip("0") if found else None


def compare(job):
    name, png, size_name, scene_name, seed = job
    frame, corners = scene(Image.open(io.BytesIO(png)).convert("RGB"), SIZES[size_name], SCENES[scene_name], seed)
    raw = as_camera(frame)
    kinds = {"cru": raw, "jpeg": jpeg(raw)}
    if size_name.startswith("foto"):
        kinds["guardada"] = as_kept(raw)
    texts = {}
    for label, box in STRIPS.items():
        strips = {kind: strip(image, corners, box) for kind, image in kinds.items()}
        for reader in READERS:
            for kind, image in strips.items():
                texts[reader, label, kind] = read(reader, image)
    return name, size_name, scene_name, texts


def main():
    work, report = Path(sys.argv[1]), Path(sys.argv[2])
    work.mkdir(parents=True, exist_ok=True)
    for name, (place, digest) in READERS.items():
        data = fetch(HUB + place + "inference.onnx")
        if hashlib.sha256(data).hexdigest() != digest:
            sys.exit(f"::error::a soma do {name} não confere")
        (work / f"{name}.onnx").write_bytes(data)
        (work / f"{name}.yml").write_bytes(fetch(HUB + place + "inference.yml"))

    images, numbers = {}, {}
    for name in CARDS:
        card = json.loads(fetch("https://api.scryfall.com/cards/named?exact=" + urllib.parse.quote(name)))
        time.sleep(0.6)  # o limite deles é de 2 pedidos por segundo
        images[name] = fetch(card["image_uris"]["png"])
        numbers[name] = card["collector_number"]

    jobs = [(name, images[name], size, look, 100 * at + spot)
            for at, name in enumerate(CARDS) for size in SIZES for spot, look in enumerate(SCENES)]
    with ProcessPoolExecutor(initializer=ready, initargs=(str(work),)) as pool:
        results = list(pool.map(compare, jobs))

    def right(reader, label, kind, result):
        text = result[3][reader, label, kind]
        return text == result[0] if label == "nome" else number_in(text) == numbers[result[0]]

    lines = ["Cada coluna compara duas formas da mesma imagem, em nome e número. Ganhou: errava antes e acerta depois. "
             "Perdeu: o contrário.", "",
             "| Leitor | Quadro | Cena | Comparação | Certos antes | Certos depois | Ganhou | Perdeu | De |", "|---|---|---|---|---|---|---|---|---|"]
    lost, totals = [], {}
    for reader in READERS:
        for size in SIZES:
            for look in SCENES:
                here = [r for r in results if r[1] == size and r[2] == look]
                pairs = [("cru", "jpeg")] + ([("jpeg", "guardada")] if size.startswith("foto") else [])
                for before, after in pairs:
                    checks = [(r, label, right(reader, label, before, r), right(reader, label, after, r)) for r in here for label in ("nome", "rodape1")]
                    gains = sum(not a and b for _, _, a, b in checks)
                    losses = [(r, label) for r, label, a, b in checks if a and not b]
                    first, then = sum(a for _, _, a, _ in checks), sum(b for _, _, _, b in checks)
                    lines.append(f"| {reader} | {size} | {look} | {before} e {after} | {first} | {then} | {gains} | {len(losses)} | {len(checks)} |")
                    total = totals.setdefault((reader, before, after), [0, 0, 0, 0, 0])
                    for i, value in enumerate((first, then, gains, len(losses), len(checks))):
                        total[i] += value
                    lost += [f"| {reader} | {size} | {look} | {r[0]}, {label} | `{r[3][reader, label, before]}` | `{r[3][reader, label, after]}` |" for r, label in losses]
    lines += ["", "| Leitor | Comparação | Certos antes | Certos depois | Ganhou | Perdeu | De |", "|---|---|---|---|---|---|---|"]
    lines += [f"| {reader} | {before} e {after} | " + " | ".join(map(str, total)) + " |" for (reader, before, after), total in totals.items()]
    if lost:
        lines += ["", "O que se perdeu:", "", "| Leitor | Quadro | Cena | Recorte | Antes | Depois |", "|---|---|---|---|---|---|", *lost]
    report.write_text("\n".join(lines) + "\n", encoding="utf-8")
    print("\n".join(lines))


if __name__ == "__main__":
    main()
