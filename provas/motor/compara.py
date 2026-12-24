"""Roda os dois modelos no ONNX Runtime, que aqui é só a régua, e compara com cada motor.

    python compara.py <pasta de trabalho> <motor>...

Critério, escrito antes da primeira rodada (equipe: relatório 009):
- leitor de texto: o texto lido é igual ao da régua em todos os recortes, e a maior diferença
  entre as saídas fica em até 1e-3;
- rede da arte: cosseno de pelo menos 0,9999 com a régua e maior diferença em até 1e-3.

Escreve `resultado.md` e sai com 1 se algum motor que rodou ficar fora do critério.
"""

import json
import platform
import struct
import sys
import time
from pathlib import Path

import numpy as np
import onnx
import onnxruntime
import yaml

MAX_DIFF = 1e-3
MIN_COSINE = 0.9999


def load(path):
    data = Path(path).read_bytes()
    (dims,) = struct.unpack_from("<I", data, 0)
    shape = struct.unpack_from(f"<{dims}I", data, 4)
    return np.frombuffer(data, dtype="<f4", offset=4 * (1 + dims)).reshape(shape)


def letters(work):
    config = yaml.safe_load((work / "modelos" / "inference.yml").read_text(encoding="utf-8"))
    found = config["PostProcess"]["character_dict"]
    # Posição 0 é o "nada" do CTC; o espaço vem no fim.
    return [""] + list(found) + [" "]


def decode(output, table):
    best = output[0].argmax(axis=1)
    text = []
    previous = 0
    for index in best:
        if index != previous and index != 0:
            text.append(table[index] if index < len(table) else "?")
        previous = index
    return "".join(text)


def operators(path):
    model = onnx.load(str(path), load_external_data=False)
    counts = {}
    for node in model.graph.node:
        counts[node.op_type] = counts.get(node.op_type, 0) + 1
    opset = ", ".join(f"{item.domain or 'ai.onnx'} {item.version}" for item in model.opset_import)
    return opset, dict(sorted(counts.items()))


def main():
    work = Path(sys.argv[1])
    engines = sys.argv[2:]
    lines = ["# Prova dos motores", ""]
    failed = False

    lines += ["## Operadores", ""]
    for name in ("rec.onnx", "embed.onnx", "embed-fp16.onnx", "embed-int8.onnx"):
        path = work / "modelos" / name
        if not path.exists():
            continue
        opset, counts = operators(path)
        lines += [f"**{name}** ({path.stat().st_size} bytes; {opset}; {sum(counts.values())} nós)", ""]
        lines += [", ".join(f"{op} {count}" for op, count in counts.items()), ""]

    table = letters(work)
    expected = json.loads((work / "esperado.json").read_text(encoding="utf-8"))
    options = onnxruntime.SessionOptions()
    options.intra_op_num_threads = 1

    for kind in ("rec", "embed"):
        start = time.perf_counter()
        session = onnxruntime.InferenceSession(str(work / "modelos" / f"{kind}.onnx"), options, providers=["CPUExecutionProvider"])
        loaded = (time.perf_counter() - start) * 1000
        feed = session.get_inputs()[0]
        lines += [f"## {kind}", "", f"Entrada `{feed.name}` {feed.shape}; saída {session.get_outputs()[0].shape}.", ""]
        reference = {}
        times = []
        for path in sorted((work / "entradas" / kind).glob("*.bin")):
            data = load(path)
            best = float("inf")
            # O menor de três, como nos motores.
            for _ in range(3):
                start = time.perf_counter()
                reference[path.stem] = session.run(None, {feed.name: data})[0]
                best = min(best, (time.perf_counter() - start) * 1000)
            times.append(best)
        lines += [f"Régua ({platform.machine()}, uma thread): carga {loaded:.1f} ms, {len(times)} entradas, mediana {sorted(times)[len(times) // 2]:.3f} ms.", ""]

        if kind == "rec":
            read = {key: decode(value, table) for key, value in reference.items()}
            known = [key for key in read if key in expected]
            right = sum(read[key] == expected[key] for key in known)
            lines += [f"Régua: {len(reference)} recortes; saída {next(iter(reference.values())).shape}; tabela de {len(table)} letras.", ""]
            lines += [f"Só para saber se a régua está bem ligada: ela leu certo {right} de {len(known)} textos conhecidos. Não é medida de acerto.", ""]
            lines += ["| Recorte | Esperado | Régua |", "|---|---|---|"]
            lines += [f"| {key} | {expected.get(key, '')} | {read[key]} |" for key in sorted(read)]
            lines += [""]

        lines += ["| Motor | Entradas | Maior diferença | Menor cosseno | Texto igual | Passou |", "|---|---|---|---|---|---|"]
        for engine in engines:
            folder = work / "saida" / engine / kind
            outputs = {path.stem: load(path) for path in sorted(folder.glob("*.bin"))} if folder.exists() else {}
            if not outputs:
                lines += [f"| {engine} | 0 | não rodou | | | não |"]
                failed = True
                continue
            worst, cosine, same, wrong = 0.0, 1.0, 0, []
            for key, ours in outputs.items():
                theirs = reference[key]
                if ours.shape != theirs.shape:
                    wrong.append(f"{key}: formato {ours.shape} contra {theirs.shape}")
                    continue
                worst = max(worst, float(np.abs(ours - theirs).max()))
                a, b = ours.ravel().astype(np.float64), theirs.ravel().astype(np.float64)
                cosine = min(cosine, float(a @ b / (np.linalg.norm(a) * np.linalg.norm(b) + 1e-30)))
                if kind == "rec":
                    if decode(ours, table) == read[key]:
                        same += 1
                    else:
                        wrong.append(f"{key}: {decode(ours, table)!r} contra {read[key]!r}")
            complete = len(outputs) == len(reference)
            if kind == "rec":
                passed = complete and not wrong and worst <= MAX_DIFF
                text = f"{same} de {len(outputs)}"
            else:
                passed = complete and not wrong and worst <= MAX_DIFF and cosine >= MIN_COSINE
                text = ""
            failed |= not passed
            lines += [f"| {engine} | {len(outputs)} de {len(reference)} | {worst:.2e} | {cosine:.6f} | {text} | {'sim' if passed else 'NÃO'} |"]
            lines += [f"|  | {note} | | | | |" for note in wrong[:10]]
        lines += [""]

    (work / "resultado.md").write_text("\n".join(lines) + "\n", encoding="utf-8")
    print("\n".join(lines))
    sys.exit(1 if failed else 0)


main()
