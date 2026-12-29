"""Usa o Prova Captura como uma pessoa usaria, num emulador já ligado, e confere o que ficou no disco.

    python prova.py <captura-8.apk> <captura-8-seguinte.apk> <nuvem.apk> <pasta de saída> <parte>

As partes são as de STEPS. As que instalam por cima (por-cima-3 a -6) pedem ao lado do
primeiro APK os das versões 3 a 6, montados para 120 cartas: captura-3-assinado.apk e os outros.

As partes são independentes, e cada uma vai num emulador, para acabarem mais cedo.

A montagem é a de 8 cartas. As fotos são da cena do emulador.
"""

import hashlib
import json
import os
import re
import subprocess
import sys
import time
import xml.etree.ElementTree as ET
import zipfile
from pathlib import Path

PACKAGE = "com.neves.grimorio.prova"
ROOT = f"/data/data/{PACKAGE}/files/capturas/teste"
PILOT = ROOT.replace("teste", "ensaio")
FRESH = ROOT.replace("teste", "novas")
FRESH_CARDS = 40
LIGHT = ROOT.replace("teste", "clara")
LIGHT_CARDS = 7
UNSEEN = ROOT.replace("teste", "ineditas")
UNSEEN_CARDS = 37
SECOND = ROOT.replace("teste", "leva2")
READING = f"/data/data/{PACKAGE}/files/capturas/leitura.txt"
# A primeira carta de cada grupo das fotos novas, e quantas ele tem.
GROUPS = [(1, 10), (11, 4), (15, 10), (25, 4), (29, 4), (33, 4), (37, 4)]
CARDS = 8
# As imagens dos cartazes em volta da câmera do emulador (cena.sh).
# Onde estão as fotos que a versão nova não pode mexer. Com a versão 5, também as fotos novas; com a 6, as inéditas.
PLACES = [ROOT, PILOT]
# As somas delas, nas partes que instalam por cima.
kept = None
SIDES = [Path(os.environ["ANDROID_HOME"]) / f"emulator/resources/lado{at}.png" for at in range(8)]
SMALL_KINDS = ["live"] * 3 + ["high"] * 2 + ["photo"]
FULL_KINDS = ["live"] * 5 + ["high"] * 3 + ["photo"]
EXTRA_KINDS = ["live"] * 3 + ["photo"]
ADB = str(Path(__import__("os").environ["ANDROID_HOME"]) / "platform-tools" / "adb")
apk, newer, cloud, out, part = *map(Path, sys.argv[1:5]), sys.argv[5]
out.mkdir(parents=True, exist_ok=True)


def adb(*args, check=True, binary=False):
    done = subprocess.run([ADB, *args], capture_output=True, timeout=600)
    if check and done.returncode:
        raise RuntimeError(f"adb {' '.join(args)}: {done.stderr.decode()}{done.stdout.decode()}")
    return done.stdout if binary else done.stdout.decode(errors="replace").strip()


def shell(command, check=True):
    return adb("shell", command, check=check)


def root(command, check=True):
    return shell(f"su 0 sh -c '{command}'", check=check)


def nodes():
    for _ in range(5):
        text = adb("exec-out", "uiautomator", "dump", "/dev/tty", check=False)
        start, end = text.find("<?xml"), text.rfind("</hierarchy>")
        if start >= 0 and end > 0:
            return [node.attrib for node in ET.fromstring(text[start:end + 12]).iter("node")]
        time.sleep(1)
    raise RuntimeError(f"a tela não respondeu: {text[:200]}")


def words():
    return " | ".join(filter(None, (n["text"] or n["content-desc"] for n in nodes())))


def find(pattern, is_ready=True):
    for node in nodes():
        label = node["text"] or node["content-desc"]
        # Os botões das janelas do Android saem em maiúsculas; os do sistema, pelo nome interno.
        matches = re.fullmatch(pattern, label, re.S | re.I) or node["resource-id"].endswith(f":id/{pattern}")
        if matches and (node["enabled"] == "true" or not is_ready):
            return node
    return None


def wait(pattern, timeout=40, is_ready=True):
    limit = time.time() + timeout
    while time.time() < limit:
        node = find(pattern, is_ready)
        if node:
            return node
        time.sleep(0.4)
    raise RuntimeError(f"não apareceu {pattern!r}. Na tela: {words()}")


def touch(node):
    left, top, right, bottom = map(int, re.findall(r"\d+", node["bounds"]))
    shell(f"input tap {(left + right) // 2} {(top + bottom) // 2}")


def tap(pattern, timeout=40):
    """Toca no texto, rolando a tela se ele estiver mais embaixo. Antes de rolar, dá tempo de a
    tela chegar: deslizar por cima de uma janela a fecha."""
    limit = time.time() + timeout
    calm = time.time() + 5
    while time.time() < limit:
        node = find(pattern)
        if node:
            touch(node)
            time.sleep(0.6)
            return
        if time.time() > calm:
            shell("input swipe 540 1700 540 900 200")
        time.sleep(0.6)
    raise RuntimeError(f"não achei {pattern!r}. Na tela: {words()}")


def shot(name):
    (out / f"{name}.png").write_bytes(adb("exec-out", "screencap", "-p", binary=True))


def need(condition, message):
    if not condition:
        raise RuntimeError(message)


def launch():
    shell(f"am start -W -n {PACKAGE}/.MainActivity")


def folders():
    session = root(f"ls {ROOT}", check=False).split()
    return root(f"ls {ROOT}/{session[0]}").split() if session else []


def session_folder():
    found = root(f"ls {ROOT}").split()
    need(len(found) == 1, f"esperava uma sessão, e há {found}")
    return f"{ROOT}/{found[0]}"


def capture(card, total=CARDS):
    """Uma captura, com a abertura da pilha se for a primeira dela."""
    limit = time.time() + 40
    while not find(rf"Carta {card} de {total}"):
        need(time.time() < limit, f"a carta {card} não chegou. Na tela: {words()}")
        for button in ("Próxima pilha", "Próximo grupo", "Abrir a câmera"):
            node = find(button)
            if node:
                touch(node)
                time.sleep(1)
                break
    wait("Capturar")
    start = time.time()
    tap("Capturar")
    # Acabou quando o botão volta, ou quando a pilha fecha.
    wait(r"Capturar|.*(pilha pronta|grupo pronto)", timeout=60)
    need(not find(r"Não gravou.*"), f"não gravou: {words()}")
    return time.time() - start


def installs():
    adb("uninstall", PACKAGE, check=False)
    need("Success" in adb("install", str(apk)), "não instalou")
    shell("logcat -c", check=False)
    launch()
    wait("Prova Captura")
    shot("01-comeco")
    tap("Abrir o teste")
    wait("Começar")


def denied():
    tap("Começar")
    tap("permission_deny_button", timeout=20)
    wait("Sem a câmera não dá para gravar")
    shot("02-sem-permissao")
    shell(f"pm grant {PACKAGE} android.permission.CAMERA")
    # Dar a permissão pelo adb não fecha o aplicativo; tirar fecharia.
    tap("Tentar de novo")
    wait("Abrir a câmera")
    shot("03-pilha")


def taps(one, other):
    """Dois toques separados por menos tempo do que a pessoa leva para ver a tela mudar."""
    points = []
    for text in (one, other):
        left, top, right, bottom = map(int, re.findall(r"\d+", find(text)["bounds"]))
        points.append(f"input tap {(left + right) // 2} {(top + bottom) // 2}")
    shell(f"{points[0]} & sleep 0.3; {points[1]}; wait")


def quick_taps():
    """Na carta 2, com a 1 gravada: o segundo de dois toques seguidos não vale para a carta que aparece."""
    sums = f"cd {session_folder()} && md5sum 001-boa/*"
    before = root(sums)
    need("001-boa/foto.jpg" in before, f"a carta 1 não está gravada: {before}")
    taps("Voltar uma", "Capturar")
    wait(r"Para refazer a carta 1, .*", timeout=60)
    # Se o Capturar valesse, a foto estaria a caminho: espera mais do que uma captura leva aqui.
    time.sleep(25)
    need(find(r"Para refazer a carta 1, .*"), f"o Capturar valeu. Na tela: {words()}")
    taps("Pular", "Pular")
    wait(r"A carta 1 ficou como estava\.")
    time.sleep(3)
    need(find(r"A carta 1 ficou como estava\."), f"o segundo Pular valeu. Na tela: {words()}")
    need(not [f for f in folders() if f.startswith("002")], f"mexeu na carta 2: {folders()}")
    after = root(sums)
    need(after == before, f"a foto gravada mudou:\n{before}\n{after}")


def first():
    tap("Abrir a câmera")
    wait("Capturar")
    time.sleep(2)
    shot("04-camera")
    took = [capture(1)]
    shot("05-gravada")
    quick_taps()
    took.append(capture(2))
    wait(r".*pilha pronta")
    shot("06-revisao")
    return f"{took[0]:.1f} s e {took[1]:.1f} s por captura, do toque ao botão de volta"


def reviews_again():
    """Fechado na revisão, volta para ela, e não para a pilha seguinte."""
    shell(f"am force-stop {PACKAGE}")
    launch()
    tap("Abrir o teste")
    tap("Continuar")
    wait(r".*pilha pronta")
    tap("Carta 2")
    wait("Refazer esta carta")
    time.sleep(2)
    shot("06-de-perto")
    tap("Voltar às fotos")
    wait(r".*pilha pronta")


def killed():
    """Fechado no meio de uma gravação, não deixa captura pela metade, e continua na mesma carta."""
    tap("Próxima pilha")
    tap("Abrir a câmera")
    wait("Capturar")
    tap("Capturar")
    shell(f"am force-stop {PACKAGE}")
    before = folders()
    launch()
    tap("Abrir o teste")
    left = wait(r"Primeira metade: faltam \d+ cartas\.")["text"]
    after = folders()
    need(sorted(after) == ["001-boa", "002-boa", "sessao.json"], f"sobrou no disco: {after}")
    need("faltam 6" in left, left)
    shot("07-retomada")
    tap("Continuar")
    capture(3)
    return f"no instante da queda havia {before}"


def between_names():
    """Fechado entre as duas trocas de nome da regravação: a captura antiga volta."""
    shell(f"am force-stop {PACKAGE}")
    folder = session_folder()
    root(f"mv {folder}/002-boa {folder}/trocando-002-boa")
    root(f"mkdir {folder}/gravando")
    launch()
    tap("Abrir o teste")
    wait("Continuar")
    need("002-boa" in folders() and not [f for f in folders() if f.startswith(("trocando", "gravando"))], f"ficou {folders()}")


def skips_and_redoes():
    tap("Continuar")
    capture(4)
    wait(r".*pilha pronta")
    tap("Carta 4")
    tap("Refazer esta carta")
    before = root(f"stat -c %Y {session_folder()}/004-boa/captura.json")
    wait("Capturar")
    tap("Capturar")
    wait(r".*pilha pronta", timeout=60)
    need(root(f"stat -c %Y {session_folder()}/004-boa/captura.json") != before, "não regravou")
    tap("Próxima pilha")
    tap("Abrir a câmera")
    wait("Pular")
    tap("Pular")
    wait(r".*pilha pronta")
    need("005-boa.pulada" in folders(), f"não pulou: {folders()}")
    tap("Próxima pilha")
    tap("Abrir a câmera")
    tap("Voltar uma")
    wait(r"A carta 5 não está mais pulada\.")
    need("005-boa.pulada" not in folders(), "o pulo não foi desfeito")
    tap("Pular")
    wait(r".*pilha pronta")
    tap("Próxima pilha")


def camera_users():
    """Quem está com a câmera agora, segundo o Android."""
    found = re.search(r"Active Camera Clients:(.*?)Allowed user", shell("dumpsys media.camera"), re.S)
    return found.group(1).strip() if found else "sem a lista no dumpsys"


def background():
    """Sair e voltar pela tela inicial do celular: a câmera volta."""
    tap("Abrir a câmera")
    wait("Capturar")
    need(PACKAGE in camera_users(), f"não sei ler quem usa a câmera: {camera_users()}")
    shell("input keyevent HOME")
    time.sleep(3)
    need(PACKAGE not in camera_users(), "a câmera continuou presa com o aplicativo atrás")
    launch()
    wait("Capturar")
    time.sleep(2)
    capture(6)


def half():
    for card in (7, 8):
        capture(card)
    tap("Terminar esta metade")
    wait("Primeira metade pronta")
    shot("08-metade")


def quick_half(condition):
    """Uma metade com uma captura só, e o resto pulado: para o que vem depois, basta."""
    capture(1)
    while True:
        node = find(r"Próxima pilha|Abrir a câmera|Pular|Terminar .*")
        if node:
            touch(node)
            if node["text"].startswith("Terminar"):
                break
        time.sleep(0.5)
    wait(r".* metade pronta|Ensaio pronto")


def quick_first():
    shell(f"pm grant {PACKAGE} android.permission.CAMERA")
    tap("Começar")
    quick_half("boa")


def pack():
    return copy_out(7)


def quick_pack():
    """Uma cópia grande o bastante para se ver a tela dela: um arquivo de 900 MB entra na pasta da carta."""
    junk = f"{session_folder()}/001-boa/peso.bin"
    root(f"dd if=/dev/zero of={junk} bs=1048576 count=900 && chmod 644 {junk}")
    note = copy_out(1, watch=True)
    root(f"rm {junk}")
    return note


def refuses_broken():
    """Foto cortada no disco: a carta é apontada antes de copiar, e refeita."""
    photo = f"{session_folder()}/001-boa/foto.jpg"
    root(f"truncate -s 1000 {photo}")
    tap("Preparar para copiar")
    wait("Refaça antes de copiar")
    shot("07-refazer")
    tap(r"Refazer a carta 1, .*")
    wait("Capturar")
    tap("Capturar")
    wait(r".*pilha pronta", timeout=60)
    need(int(root(f"stat -c %s {photo}")) > 1000, "não regravou")
    shell("input keyevent BACK")


def copy_out(expected, watch=False):
    tap("Preparar para copiar")
    wait(r"(?i)save", timeout=60)
    shot("09-pasta")
    tap(r"(?i)save")
    if watch:
        wait(r"(Copiando|Conferindo): \d+%.*", timeout=20)
        need("KEEP_SCREEN_ON" in shell("dumpsys window windows"), "a tela pode apagar durante a cópia")
        shot("10-copiando")
    wait("Cópia pronta e conferida", timeout=180)
    need(find(r"prova-captura-teste-boa\.zip"), f"não disse o nome: {words()}")
    shot("10-copiada")
    place = root("find /sdcard/ -name prova-captura-teste-boa.zip").splitlines()
    need(len(place) == 1, f"achei {place}")
    root(f"cp {place[0]} /data/local/tmp/copia.zip && chmod 644 /data/local/tmp/copia.zip")
    adb("pull", "/data/local/tmp/copia.zip", str(out / "copia.zip"))
    with zipfile.ZipFile(out / "copia.zip") as copy:
        need(copy.testzip() is None, "o arquivo está estragado")
        names = copy.namelist()
        records = [json.loads(copy.read(n)) for n in names if n.endswith("/captura.json")]
    need(len(records) == expected, f"vieram {len(records)} capturas")
    need(any(n.endswith("/sessao.json") for n in names), "faltou o registro da sessão")
    tap("Voltar")
    return f"{len(names)} arquivos"


def measures():
    """O registro bate com os arquivos, e quanto pesa cada captura."""
    lines, totals = [], []
    with zipfile.ZipFile(out / "copia.zip") as copy:
        folder = copy.namelist()[0].split("/")[0]
        info = json.loads(copy.read(f"{folder}/sessao.json"))
        for name in sorted(n for n in copy.namelist() if n.endswith("/captura.json")):
            record = json.loads(copy.read(name))
            kinds = [f["kind"] for f in record["files"]]
            need([k for k in kinds if "raw" not in k] == FULL_KINDS and kinds.count("live-raw") == (record["card"] % 10 == 1), f"{name}: {kinds} {record['highError']}")
            for file in record["files"]:
                data = copy.read(name.replace("captura.json", file["name"]))
                need(len(data) == file["bytes"], f"{name}: {file['name']} com outro tamanho")
                need(file["crop"][:2] == [0, 0], "a versão completa recortou")
                if "raw" in file["kind"]:
                    need(len(data) == file["sourceWidth"] * file["sourceHeight"] * 3 // 2, f"o quadro cru tem {len(data)} bytes")
                    continue
                left, top, right, bottom = file["crop"]
                need(jpeg_size(data) == (right - left, bottom - top), f"{file['name']}: {jpeg_size(data)} e recorte {file['crop']}")
            totals.append(sum(f["bytes"] for f in record["files"]))
            if len(totals) == 1:
                (out / "captura-exemplo.json").write_text(json.dumps(record, indent=1), encoding="utf-8")
                for file in record["files"]:
                    lines.append(f"    {file['name']}: {file['sourceWidth']}x{file['sourceHeight']}, recorte {file['crop']}, giro {file['rotation']}, {file['bytes']} bytes, nitidez {file.get('sharpness', 0):.0f}")
                (out / "exemplo.jpg").write_bytes(copy.read(name.replace("captura.json", "ao-vivo-1.jpg")))
                (out / "exemplo-foto.jpg").write_bytes(copy.read(name.replace("captura.json", "foto.jpg")))
            lines.append(f"    carta {record['card']}: tempos {record['times']}")
    lines.append(f"    por captura: {min(totals)} a {max(totals)} bytes, média {sum(totals) // len(totals)}")
    lines.append(f"    câmera: {info['camera']}")
    return "\n" + "\n".join(lines)


def jpeg_size(data):
    at = 2
    while True:
        need(data[at] == 0xFF, "JPEG estranho")
        kind, length = data[at + 1], int.from_bytes(data[at + 2:at + 4])
        if kind in (0xC0, 0xC1, 0xC2):
            return int.from_bytes(data[at + 7:at + 9]), int.from_bytes(data[at + 5:at + 7])
        at += 2 + length


def no_space():
    """Com o disco quase cheio, não começa a metade e diz quanto falta."""
    free = int(shell("stat -f -c '%a %S' /data").split()[0]) * int(shell("stat -f -c '%a %S' /data").split()[1])
    root(f"fallocate -l {free - 700_000_000} /data/local/tmp/cheio")
    try:
        tap("Continuar")
        tap("Luz fraca, carta na mesa")
        wait("Falta espaço")
        shot("11-sem-espaco")
        message = wait(r"Preciso de .*")["text"]
        tap("Entendi")
    finally:
        root("rm -f /data/local/tmp/cheio")
    return message


def full_during():
    """O disco enche com a câmera aberta: para na carta e guarda o que há."""
    shell("input keyevent BACK")
    tap("Continuar")
    # O que foi pulado na primeira metade aparece na segunda, para as duas andarem juntas.
    wait(r"Na primeira metade você pulou: 2\. Pule as mesmas\.")
    tap("Abrir a câmera")
    wait("Capturar")
    blocks, size = map(int, shell("stat -f -c '%a %S' /data").split())
    root(f"fallocate -l {blocks * size - 700_000_000} /data/local/tmp/cheio")
    try:
        tap("Capturar")
        wait("Pouco espaço no celular")
        shot("12-encheu")
    finally:
        root("rm -f /data/local/tmp/cheio")
    tap("Voltar")


def erases_half():
    tap("Apagar esta metade")
    wait("Apagar esta metade\\?")
    tap("Apagar")
    wait("Feita, copiada e apagada deste celular.")
    need(not [f for f in folders() if f.endswith("-boa")], f"sobrou {folders()}")
    need("002-boa.pulada" in folders(), "perdeu a marca das puladas")
    need(find(r"Segunda metade: faltam 8 cartas\."), f"perdeu o andamento: {words()}")
    shot("13-apagada")


def second_half():
    tap("Continuar")
    quick_half("fraca")
    tap("Parar por agora")
    wait("As duas metades estão prontas.*")
    shot("14-pronto")


def erases_all():
    tap("Apagar tudo e recomeçar")
    wait("Apagar tudo\\?")
    tap("Apagar tudo")
    wait("Começar")
    left = root(f"find {ROOT} -type f")
    need(not left, f"sobrou {left}")


def with_text(path):
    """Uma carta de mentira com texto nas faixas que o leitor lê, deitada como o sensor a entrega."""
    from PIL import Image, ImageDraw, ImageFont

    card = Image.new("RGB", (960, 1280), "white")
    draw = ImageDraw.Draw(card)
    for text, top, size in (("Lightning Bolt", 0.045, 60), ("U 0079", 0.925, 26), ("SOS EN 2026", 0.945, 26)):
        draw.text((0.05 * 960, top * 1280), text, fill="black", font=ImageFont.load_default(size))
    card.transpose(Image.ROTATE_90).save(path, quality=95)


def times():
    """Mede os tempos. Aqui só se prova que cada passo roda: o relógio do emulador não vale."""
    # A sala do emulador não tem texto, e dois motores que não leem nada concordam sempre.
    with_text(out / "texto.jpg")
    adb("push", str(out / "texto.jpg"), "/data/local/tmp/texto.jpg")
    for name in ("ao-vivo-1", "alta-1"):
        root(f"cat /data/local/tmp/texto.jpg > {session_folder()}/001-boa/{name}.jpg")
    tap("Medir tempos")
    wait("Medindo")
    wait("Copiar resultado", timeout=400)
    shot("15-tempos")
    result = root(f"cat {session_folder()}/tempos.txt")
    (out / "tempos.txt").write_text(result, encoding="utf-8")
    need("NÃO RODOU" not in result, result)
    for name in ("Leitor (small)", "Leitor (tiny)", "Rede da arte"):
        used = [int(n) for n in re.findall(re.escape(name) + r".* threads=(\d+)", result)]
        # Na ordem: rten com 1, rten com 4, tract com 1, e de volta.
        need(len(used) == 6 and used == used[::-1] and used[0] < used[1] and used[2] == 1, f"{name}: pedi 1, 4, 1, 1, 4 e 1 threads, e houve {used}")
        # Os dois motores no mesmo arquivo: as mesmas letras escolhidas, e a mesma soma a menos de 0,01%.
        peaks = set(re.findall(re.escape(name) + r".* picos=(\w+)", result))
        need(len(peaks) == 1, f"{name}: os motores não concordam: {peaks}")
        need(peaks != {"0" * 16}, f"{name}: não leu letra nenhuma, e a comparação não vale")
        sums = [float(s) for s in re.findall(re.escape(name) + r".* soma=([\d.]+)", result)]
        need(len(sums) == 6 and max(sums) - min(sums) <= 1e-4 * max(sums), f"{name}: somas diferentes: {sums}")
    need("capturas usadas: 001-boa" in result, "não disse que capturas usou")
    left = root(f"ls /data/data/{PACKAGE}/no_backup")
    need("medida" not in left, f"os modelos ficaram no celular: {left}")
    tap("Voltar")
    return "\n    " + result.replace("\n", "\n    ")


def with_card(path):
    """Um quadro com uma carta desenhada, clara em fundo escuro, deitado como o sensor o entrega."""
    from PIL import Image, ImageDraw, ImageFont

    frame = Image.new("RGB", (960, 1280), (40, 44, 48))
    draw = ImageDraw.Draw(frame)
    left, top, mm = 180, 221, 9.52
    draw.rectangle((left, top, left + 63 * mm, top + 88 * mm), fill=(225, 222, 214))
    draw.rectangle((left + 4 * mm, top + 12 * mm, left + 59 * mm, top + 48 * mm), fill=(120, 90, 70))
    for text, x, y, size in (("Lightning Bolt", 4, 4, 42), ("R 0079", 3, 80, 22), ("SOS EN", 3, 83.5, 22)):
        draw.text((left + x * mm, top + y * mm), text, fill="black", font=ImageFont.load_default(size))
    frame.transpose(Image.ROTATE_90).save(path, quality=95)


def reads(is_drawn=True):
    """Testar o leitor: os dois motores rodam e leem o mesmo. O relógio do emulador não vale."""
    if is_drawn:
        with_card(out / "carta.jpg")
        adb("push", str(out / "carta.jpg"), "/data/local/tmp/carta.jpg")
        root(f"cat /data/local/tmp/carta.jpg > {session_folder()}/001-boa/ao-vivo-2.jpg")
    # De novo, para sair da tela em que a prova anterior ficou.
    shell(f"am force-stop {PACKAGE}")
    launch()
    tap("Testar o leitor")
    wait("Começar o teste")
    shot("16-leitor")
    tap("Começar o teste")
    wait("Testando o leitor")
    shell("input keyevent BACK")
    need(find("Testando o leitor"), "o Voltar fechou o teste no meio")
    wait("Copiar resultado", timeout=1800)
    shot("17-leitor-pronto")
    result = root(f"cat {READING}")
    (out / "leitura.txt").write_text(result, encoding="utf-8")
    need(not re.search("NÃO RODOU|INCOMPLETO|A TELA SAIU|não abriu", result), result)
    runs = re.findall(r"^(?:frio|uso|depois do uso), (?:rten|tract), \d threads: calor=[\d.]+°C.*carga=\d+ primeira=\d+/\d+ .*pico_kb=\d+$", result, re.M)
    need(len(runs) == 16, f"esperava 16 medidas, e há {len(runs)}: {result}")
    if is_drawn:
        need(re.search(r"^texto 1: Lightning Bolt // .*(SOS EN.*0079|0079.*SOS EN)", result, re.M), f"não leu a carta desenhada: {result}")
        need(not re.search(r"^DIFERENTE .*: texto 1:", result, re.M), f"os motores leram diferente a carta desenhada: {result}")
    else:
        used = re.search(r"^fotos: (.*)$", result, re.M)[1].split()
        need(len(set(used)) == 12 and all(name.startswith("teste/") for name in used), f"leu {used}")
    left = root(f"ls /data/data/{PACKAGE}/no_backup")
    need("leitura" not in left, f"os quadros abertos ficaram no celular: {left}")
    tap("Voltar ao começo")
    wait("Prova Captura")
    return "\n    " + result.replace("\n", "\n    ")


def read_killed():
    """Fechado ou parado no meio, o teste não deixa os quadros abertos no aparelho e diz que não acabou."""
    place = f"/data/data/{PACKAGE}/no_backup"
    for is_killed in (True, False):
        shell(f"am force-stop {PACKAGE}")
        launch()
        tap("Testar o leitor")
        tap("Começar o teste")
        # O uso leva três minutos com qualquer número de fotos: dá tempo de interromper.
        wait(r"Agora: uso, .*", timeout=600)
        need("quadros.bin" in root(f"ls {place}/leitura"), "não havia quadros abertos: a prova não vale")
        if is_killed:
            shell(f"am force-stop {PACKAGE}")
            launch()
        else:
            tap("Parar o teste")
        wait("Prova Captura")
        time.sleep(3)
        need("leitura" not in root(f"ls {place}"), "os quadros abertos ficaram no celular")
        need("INCOMPLETO" in root(f"cat {READING}"), "o resultado pela metade não diz que é")
    return "fechado e parado"


def pilot():
    """O ensaio não mexe no teste: grava, copia, recebe um APK por cima e é apagado, e o teste fica."""
    sums = f"find {ROOT} -type f | sort | xargs md5sum"
    before = root(sums)
    need("captura.json" in before, "não há teste gravado para proteger")
    shell("input keyevent BACK")
    tap("Abrir o ensaio")
    tap("Começar")
    quick_half("boa")
    shot("16-ensaio")
    pilot_kinds = [f["kind"] for f in json.loads(root(f"cat {PILOT}/*/001-boa/captura.json"))["files"]]
    need(pilot_kinds == SMALL_KINDS, f"o ensaio gravou {pilot_kinds}")
    tap("Preparar para copiar")
    tap("save")
    wait("Cópia pronta e conferida", timeout=120)
    wait(r"prova-captura-ensaio\.zip")
    need(root("find /sdcard/ -name prova-captura-ensaio.zip"), "a cópia do ensaio não está lá")
    tap("Voltar")
    # De novo na mesma pasta: o Android muda o nome, e a tela tem de dizer o que ficou.
    tap("Preparar para copiar")
    tap("save")
    wait("Cópia pronta e conferida", timeout=120)
    wait(r"prova-captura-ensaio \(1\)\.zip")
    need(root("find /sdcard/ -name 'prova-captura-ensaio*1*.zip'".replace("'", '"')), "a segunda cópia não está com o nome dito")
    version = lambda: re.search(r"versionCode=(\d+)", shell(f"dumpsys package {PACKAGE}")).group(1)
    old = version()
    need("Success" in adb("install", "-r", str(newer)), "não instalou a versão nova por cima")
    need(int(version()) > int(old), f"a versão não subiu: {old} e {version()}")
    launch()
    tap("Abrir o ensaio")
    wait("O ensaio está pronto.*")
    need(root(sums) == before, "a troca de APK mexeu no teste")
    tap("Apagar tudo e recomeçar")
    wait(r"Apagar tudo\?")
    tap("Apagar tudo")
    wait("Começar")
    need(not root(f"find {PILOT} -type f"), "o ensaio não foi apagado")
    need(root(sums) == before, "apagar o ensaio mexeu no teste")
    shell("input keyevent BACK")
    tap("Abrir o teste")
    wait("Preparar para copiar")
    return f"{len(before.splitlines())} arquivos do teste iguais no fim"


def small_version():
    """No teste, a versão menor só aparece quando a completa não cabe, e com aviso."""
    need(not find(r"Começar na versão menor"), "a versão menor apareceu com espaço de sobra")
    blocks, size = map(int, shell("stat -f -c '%a %S' /data").split())
    # Cabem 8 cartas de 7 MB, e não de 14, com 1 GB de folga.
    root(f"fallocate -l {blocks * size - 1_085_000_000} /data/local/tmp/cheio")
    try:
        shell("input keyevent BACK")
        tap("Abrir o teste")
        wait(r"ATENÇÃO: para guardar as fotos inteiras faltam .*")
        shot("17-versao-menor")
        tap("Começar na versão menor")
        tap("Versão menor")
        wait("Abrir a câmera")
    finally:
        root("rm -f /data/local/tmp/cheio")
    capture(1)
    record = json.loads(root(f"cat {session_folder()}/001-boa/captura.json"))
    kinds = [f["kind"] for f in record["files"]]
    need(kinds == SMALL_KINDS and record["files"][-1]["crop"][:2] != [0, 0], f"gravou {kinds}")
    return f"{sum(f['bytes'] for f in record['files'])} bytes"


def broken_session():
    """Registro estragado: nem o Voltar do Android leva a um Começar por cima das fotos."""
    shell(f"am force-stop {PACKAGE}")
    file = f"{session_folder()}/sessao.json"
    root(f"cp {file} /data/local/tmp/sessao.json && truncate -s 5 {file}")
    launch()
    tap("Abrir o teste")
    wait("O teste não abriu")
    shot("18-nao-abriu")
    shell("input keyevent BACK")
    wait("Prova Captura")
    need(not find("Começar"), "ofereceu começar por cima")
    root(f"cat /data/local/tmp/sessao.json > {file}")
    tap("Abrir o teste")
    wait("Continuar")


def refuses_cloud():
    """O seletor devolve um lugar que não é do aparelho: nada é escrito nele."""
    # A tela de arquivos do Android sai de cena, e uma nuvem de mentira responde no lugar dela.
    screens = [p for p in shell("pm list packages documentsui").replace("package:", "").split() if p]
    need(screens, "não achei a tela de arquivos do Android")
    need("Success" in adb("install", str(cloud)), "não instalou a nuvem de mentira")
    for package in screens:
        root(f"pm disable-user --user 0 {package}")
    try:
        tap("Preparar para copiar")
        wait("Escolha uma pasta deste celular", timeout=60)
        shot("19-nuvem")
        log = adb("logcat", "-d", "-s", "ensaio.nuvem")
        need("ESCOLHIDA" in log, f"a nuvem de mentira não foi a escolhida: {log}")
        need("ABERTA" not in log, f"o aplicativo abriu o arquivo na nuvem: {log}")
        size = root("cat /data/data/ensaio.nuvem/files/bytes 2>/dev/null | wc -c", check=False)
        need(size.strip() == "0", f"a nuvem recebeu {size} bytes")
        tap("Entendi")
        need(not find(r".* Já copiada\."), "a tela diz que copiou")
    finally:
        for package in screens:
            root(f"pm enable {package}")


def engines_agree():
    """Os dois motores, nos 256 números da rede da arte: a régua do relatório 009."""
    import math
    import random
    import struct

    with zipfile.ZipFile(apk) as packed:
        for name in ("assets/modelos/arte.onnx", "lib/x86_64/libmedidor.so", "lib/x86_64/libmedidor_tract.so"):
            (out / Path(name).name).write_bytes(packed.read(name))
    rng = random.Random(7)
    smooth = bytes(min(255, max(0, int(128 + 90 * ((x // 40 + y // 56 + c) % 3 - 1) + rng.gauss(0, 12)))) for c in range(3) for y in range(448) for x in range(320))
    (out / "entradas.bin").write_bytes(smooth + rng.randbytes(3 * 448 * 320))
    place = "/data/local/tmp/motores"
    shell(f"rm -rf {place} && mkdir {place}")
    for name in ("arte.onnx", "libmedidor.so", "libmedidor_tract.so", "entradas.bin"):
        adb("push", str(out / name), f"{place}/{name}")
        (out / name).unlink()
    values = []
    for engine in ("libmedidor.so", "libmedidor_tract.so"):
        shell(f"cd {place} && chmod 755 {engine} && MEDIDOR_VALORES={engine}.f32 ./{engine} rede arte.onnx entradas.bin 448 320 2")
        data = adb("exec-out", f"cat {place}/{engine}.f32", binary=True)
        need(len(data) == 2 * 256 * 4, f"{engine} deu {len(data)} bytes, e não dois vetores de 256")
        values.append(struct.unpack("<512f", data))
    worst = max(abs(a - b) for a, b in zip(*values))
    pairs = [(values[0][i:i + 256], values[1][i:i + 256]) for i in (0, 256)]
    norms = [math.hypot(*vector) for pair in pairs for vector in pair]
    need(all(abs(norm - 1) <= 1e-3 for norm in norms), f"a rede devia dar vetores de norma 1, e deu {norms}")
    cosine = min(sum(x * y for x, y in zip(a, b)) / (math.hypot(*a) * math.hypot(*b)) for a, b in pairs)
    need(worst <= 1e-3 and cosine >= 0.9999, f"diferença {worst}, cosseno {cosine}")
    return f"maior diferença {worst:.2e}, menor cosseno {cosine:.6f}, normas de {min(norms):.6f} a {max(norms):.6f}, em 2 vetores de 256"


def traffic():
    """Quantos bytes o aplicativo mandou pela rede, na conta do Android."""
    uid = re.search(r"(?:userId|appId)=(\d+)", shell(f"dumpsys package {PACKAGE}"))[1]
    root("cmd netstats force-update 2>/dev/null; dumpsys netstats --poll >/dev/null 2>&1", check=False)
    stats = root("dumpsys netstats detail")
    need("UID stats" in stats, f"não achei a conta de rede: {stats[:300]}")
    found, is_mine = 0, False
    for line in stats[stats.index("UID stats"):].splitlines():
        if "uid=" in line:
            is_mine = f"uid={uid} " in line
        elif line.startswith("UID tag stats") or line.startswith("Xt stats"):
            break
        elif is_mine and (sent := re.search(r"\btb=(\d+)", line)):
            found += int(sent[1])
    return found


def sends(base=ROOT, button="Enviar pelo Wi-Fi", back=r".* Já copiada\."):
    """O QR na parede da cena, lido pela câmera do aplicativo, e as fotos no computador. Depois do
    envio, o Voltar leva à tela de onde ele saiu, que mostra `back`."""
    inbox = out / "chegada"
    inbox.mkdir(exist_ok=True)
    server = subprocess.Popen([sys.executable, "provas/captura/recebe.py", str(inbox), "--ip", "127.0.0.1", "--anuncia", "10.0.2.2", "--linhas"], stdout=subprocess.PIPE, text=True)
    try:
        invite = server.stdout.readline().removeprefix("CONVITE ").strip()
        wall = Path(__import__("tempfile").gettempdir()) / "qr.png"
        __import__("segno").make(invite, error="m", micro=False).save(str(wall), scale=16, border=4)
        # A cena se monta quando a câmera abre, e lê os arquivos nessa hora.
        for side in SIDES:
            side.write_bytes(wall.read_bytes())
        for name in ("wall", "table"):
            print("cena", name, adb("emu", "virtualscene-image", name, str(wall), check=False))
        tap(button)
        # A tela da câmera pode passar em menos tempo do que se leva para vê-la.
        wait(r"As fotos chegaram ao computador|O envio não terminou", timeout=180)
        shot("20-chegou")
        need(find("As fotos chegaram ao computador"), f"não enviou: {words()}")
        need(server.wait(10) == 0, "o programa não fechou")
    finally:
        server.kill()
    arrived = list(inbox.iterdir())
    need(len(arrived) == 1 and find(re.escape(arrived[0].name)), f"chegou {arrived}, e a tela diz {words()}")
    folder = f"{base}/{root(f'ls {base}').strip()}"
    with zipfile.ZipFile(arrived[0]) as copy:
        need(copy.testzip() is None, "chegou estragado")
        files = {name.split("/", 1)[1]: hashlib.md5(copy.read(name)).hexdigest() for name in copy.namelist() if not name.endswith("sessao.json")}
    here = root(f"cd {folder} && md5sum 001*boa/*" + (" marcas.json" if base == SECOND else "")).split()
    here = dict(zip(here[1::2], here[::2]))
    need(here and all(files.get(name) == digest for name, digest in here.items()), f"as fotos não são iguais: {here} e {files}")
    size = arrived[0].stat().st_size
    arrived[0].unlink()
    tap("Voltar")
    wait(back)
    sent = traffic()
    need(sent >= size, f"a conta de rede do Android não viu o envio: {sent} bytes, e chegaram {size}")
    return f"{len(files)} arquivos, {size} bytes, e o Android contou {sent}"


def sends_fresh():
    """As fotos novas também passam pelo receptor."""
    shell(f"pm grant {PACKAGE} android.permission.CAMERA")
    shell("input keyevent BACK")
    opens_fresh()
    capture(1, FRESH_CARDS)
    shell("input keyevent BACK")
    wait(r"1 cartas gravadas, .*")
    return sends(FRESH)


def unseen_folder():
    found = root(f"ls {UNSEEN}").split()
    need(len(found) == 1, f"esperava uma sessão de inéditas, e há {found}")
    return f"{UNSEEN}/{found[0]}"


def unseen_files():
    return sorted(root(f"ls {unseen_folder()}").split())


def unseen_record(place):
    return json.loads(root(f"cat {unseen_folder()}/{place}/captura.json"))


def unseen_shot(card, position=1):
    """Toca em Capturar e espera a escolha entre outra foto e a próxima carta."""
    wait(rf"Carta {card} de {UNSEEN_CARDS}" + (f", foto {position}" if position > 1 else ""))
    tap("Capturar")
    wait("Próxima carta", timeout=60)
    need(find(rf"Carta {card} de {UNSEEN_CARDS}: {position} fotos?"), f"não gravou: {words()}")


def opens_unseen():
    tap("Abrir as cartas inéditas")
    wait("Começar")
    tap("Começar")
    wait(r"A mesma carta em duas edições: até 10 cartas")
    shot("50-ineditas")
    tap("Abrir a câmera")
    wait("Capturar")
    time.sleep(2)
    shot("51-camera")


def sends_midway():
    """Duas fotos da carta 1, e o envio pela tela da câmera, sem terminar nada."""
    shell(f"pm grant {PACKAGE} android.permission.CAMERA")
    shell("input keyevent BACK")
    opens_unseen()
    need(find("Enviar o que já tirei", is_ready=False)["enabled"] == "false", "ofereceu enviar sem foto nenhuma")
    unseen_shot(1)
    shot("52-escolha")
    need(find(r"Há fotos ainda não enviadas\."), f"não disse que falta enviar: {words()}")
    tap("Outra foto desta carta")
    unseen_shot(1, 2)
    note = sends(UNSEEN, "Enviar o que já tirei", r"Carta 1 de 37: 2 fotos")
    wait("Próxima carta")
    need(find(r"Tudo o que você tirou já foi copiado\."), f"não disse que enviou: {words()}")
    shot("53-depois-do-envio")
    need(unseen_files() == ["001-2-boa", "001-boa", "sessao.json"], f"o envio mexeu na gravação: {unseen_files()}")
    info = json.loads(root(f"cat {unseen_folder()}/sessao.json"))
    need(info["copied"] == ["boa"] and "reviewed" not in info, f"o envio fechou alguma coisa: {info}")
    return note


def extra_after_sending():
    before = root(f"cd {unseen_folder()} && md5sum 001-boa/* 001-2-boa/*")
    tap("Outra foto desta carta")
    unseen_shot(1, 3)
    need(find(r"Há fotos ainda não enviadas\."), f"não disse que falta enviar: {words()}")
    need(root(f"cd {unseen_folder()} && md5sum 001-boa/* 001-2-boa/*") == before, "a extra mexeu nas outras")
    kinds = [[f["kind"] for f in unseen_record(place)["files"] if "raw" not in f["kind"]] for place in ("001-boa", "001-2-boa", "001-3-boa")]
    need(kinds == [FULL_KINDS, EXTRA_KINDS, EXTRA_KINDS], f"gravou {kinds}")
    need([unseen_record(f"001-{n}-boa")["position"] for n in (2, 3)] == [2, 3], "o número da posição não está no registro")
    shell("input keyevent BACK")
    wait(r"1 cartas gravadas, com mais 2 fotos em outras posições, .* Há fotos ainda não enviadas\.")
    shot("54-gravacao")


def extra_killed():
    """Fechado enquanto escreve uma extra: ela não fica pela metade, e as outras não mudam."""
    sums = f"cd {unseen_folder()} && md5sum 001-boa/* 001-2-boa/* 001-3-boa/*"
    before = root(sums)
    script = out / "fecha-extra.sh"
    script.write_bytes(f"cd {unseen_folder()}\nn=0\nwhile [ ! -e gravando ] && [ $n -lt 1500 ]; do sleep 0.02; n=$((n+1)); done\nam force-stop {PACKAGE}\nls\n".encode())
    adb("push", str(script), "/data/local/tmp/fecha-extra.sh")
    for _ in range(5):
        tap("Continuar")
        wait("Capturar")
        tap("Voltar uma")
        wait(r"Carta 1 de 37: \d fotos")
        tap("Outra foto desta carta")
        wait(r"Carta 1 de 37, foto \d")
        tap("Capturar")
        at_fall = root("sh /data/local/tmp/fecha-extra.sh").split()
        launch()
        tap("Abrir as cartas inéditas")
        wait(r"faltam até 36 cartas\.")
        need(root(sums) == before, "a queda mexeu nas fotos que já havia")
        need(not [f for f in unseen_files() if not f.endswith("-boa") and f != "sessao.json"], f"sobrou no disco: {unseen_files()}")
        need(not find(r"ATENÇÃO: cartas com problema.*"), words())
        if "gravando" in at_fall:
            return f"no instante da queda havia {at_fall}"
        need(len(unseen_files()) < 7, "a carta chegou a seis fotos sem a queda pegar a escrita")
    raise RuntimeError("nenhuma queda pegou a escrita no meio")


def unseen_beside():
    """As inéditas ao lado das gravações antigas: extras, rever, refazer e apagar uma só."""
    tap("Voltar ao começo")
    opens_unseen()
    unseen_shot(1)
    for position in (2, 3):
        tap("Outra foto desta carta")
        wait(rf"Carta 1 de 37, foto {position}")
        if position == 2:
            shot("55-extra")
        unseen_shot(1, position)
    tap("Próxima carta")
    unseen_shot(2)
    tap("Pular o resto do grupo")
    wait(r".*grupo pronto")
    wait(r"Com mais de uma foto: carta 1, 3 fotos\.")
    shot("56-rever")
    sums = f"cd {unseen_folder()} && md5sum 001-boa/* 002-boa/* 001-3-boa/*"
    before = root(sums)
    tap("Carta 1")
    tap("Ver a foto 2")
    wait("Apagar esta foto")
    shot("57-de-perto")
    old = unseen_record("001-2-boa")["at"]
    tap("Refazer esta foto")
    wait("Capturar")
    tap("Capturar")
    wait(r".*grupo pronto", timeout=60)
    need(unseen_record("001-2-boa")["at"] != old, "não regravou a extra")
    need(root(sums) == before, "refazer a extra mexeu nas outras")
    tap("Carta 1")
    tap("Ver a foto 2")
    tap("Apagar esta foto")
    wait(r"Apagar a foto 2 da carta 1\?")
    tap("Apagar")
    wait("Ver a foto 3")
    need("001-2-boa" not in unseen_files() and root(sums) == before, f"apagar a extra mexeu nas outras: {unseen_files()}")
    tap("Voltar às fotos")
    same_120()
    shell("input keyevent BACK")
    wait(r"2 cartas gravadas, com mais 1 foto em outra posição, .*")


def zooms():
    """O zoom escolhido vale para tudo o que se grava, e se mantém de uma carta para outra."""
    shell(f"pm grant {PACKAGE} android.permission.CAMERA")
    shell("input keyevent BACK")
    opens_unseen()
    camera = json.loads(root(f"cat {unseen_folder()}/sessao.json"))["camera"]
    camera = {key: value for key, value in camera.items() if not key.endswith("Sizes")}
    need(find("2x"), f"o aparelho não mostrou o 2x: {camera}. Na tela: {words()}")
    unseen_shot(1)
    seen = [zoom_of("001-boa", camera["startZoom"], "aplicativo")]
    need(zoom_in_use() == f"{camera['startZoom']:.0f}x", f"começou em {zoom_in_use()}")
    tap("2x")
    need(zoom_in_use() == "2x", f"o 2x não ficou marcado: {zoom_in_use()}")
    shot("58-zoom")
    tap("Outra foto desta carta")
    unseen_shot(1, 2)
    seen.append(zoom_of("001-2-boa", 2, "pessoa"))
    for card in (2, 3):
        tap("Próxima carta")
        need(zoom_in_use() == "2x", "o zoom não se manteve")
        unseen_shot(card)
        # A completa troca de arranjo no meio, e volta: os quadros grandes e a carta seguinte provam a troca.
        seen.append(zoom_of(f"{card:03d}-boa", 2, "pessoa"))
    if find("3x"):
        tap("3x")
        tap("Próxima carta")
        unseen_shot(4)
        seen.append(zoom_of("004-boa", 3, "pessoa"))
    return f"{camera}; {seen}"


def zoom_in_use():
    return next((n["text"] for n in nodes() if n["content-desc"].endswith(", em uso")), None)


def zoom_of(place, ratio, by):
    record = unseen_record(place)
    need(record["zoom"] == ratio and record["zoomBy"] == by, f"{place}: zoom {record['zoom']} por {record['zoomBy']}")
    found = {file["name"]: (file["sensor"] or {}).get("zoom") for file in record["files"]}
    need(all(value is not None and abs(value - ratio) < 0.1 for value in found.values()), f"{place}: pedi {ratio}x, e vieram {found}, {record['times']}")
    return f"{place} {ratio}x em {len(found)} arquivos"


def second_folder():
    found = root(f"ls {SECOND}").split()
    need(len(found) == 1, f"esperava uma leva 2, e há {found}")
    return f"{SECOND}/{found[0]}"


def marked():
    """As cartas marcadas, no disco."""
    row = json.loads(root(f"cat {second_folder()}/marcas.json"))["cards"]
    need(re.fullmatch("[01]{40}", row), f"o arquivo das marcas é outro: {row}")
    return [at + 1 for at, mark in enumerate(row) if mark == "1"]


def second_shot(card):
    wait(rf"Carta {card} de 40")
    tap("Capturar")
    wait("Próxima carta", timeout=60)
    need(find(rf"Carta {card} de 40: 1 foto"), f"não gravou: {words()}")


def opens_second():
    tap("Abrir a Leva 2")
    wait("Começar")
    tap("Começar")
    wait("Abrir a câmera")
    need(not find("Pular o grupo") and not find("Grupo 1.*"), f"a leva fala em grupos: {words()}")
    shot("60-leva")
    tap("Abrir a câmera")
    wait("Capturar")
    time.sleep(2)


def marks_cards():
    """Marca antes da foto, marca e desmarca depois dela, e nada disso aparece no registro das fotos."""
    shell(f"pm grant {PACKAGE} android.permission.CAMERA")
    shell("input keyevent BACK")
    opens_second()
    need(find(r"Zoom sugerido: 1x.*"), f"não sugeriu o zoom: {words()}")
    need(not find("Pular o resto do grupo"), "a leva não tem grupo a pular")
    tap("É proxy")
    wait("Marcada: proxy")
    need(marked() == [1], f"marcou {marked()}")
    shot("61-marcada")
    second_shot(1)
    need(find("Marcada: proxy"), f"a marca sumiu depois da foto: {words()}")
    tap("Próxima carta")
    wait("É proxy")
    second_shot(2)
    tap("É proxy")
    wait("Marcada: proxy")
    need(marked() == [1, 2], f"marcou {marked()}")
    tap("Marcada: proxy")
    wait("É proxy")
    need(marked() == [1] and find(r"Carta 2 de 40: 1 foto"), f"não desmarcou, ou saiu da carta: {marked()}, {words()}")
    shot("62-desmarcada")
    texts = root(f"cat {second_folder()}/sessao.json {second_folder()}/001-boa/captura.json").lower()
    need("proxy" not in texts and "marca" not in texts, "o registro das fotos fala da marca")


def marks_after_sending():
    """A marca posta depois do envio volta a faltar enviar."""
    need(find(r"Tudo o que você tirou já foi copiado\."), f"não disse que enviou: {words()}")
    tap("É proxy")
    wait(r"Há fotos ou marcas ainda não enviadas\.")
    need(marked() == [1, 2], f"marcou {marked()}")


def marks_killed():
    """Fechado no instante do toque: o arquivo fica inteiro, com a marca nova ou a velha, e as fotos iguais."""
    sums = f"cd {second_folder()} && md5sum 001-boa/* 002-boa/*"
    before, seen = root(sums), []
    for _ in range(4):
        node = find(r"É proxy|Marcada: proxy")
        touch(node)
        shell(f"am force-stop {PACKAGE}")
        need(marked() in ([1], [1, 2]), f"ficou {marked()}")
        seen.append(marked())
        need(root(sums) == before, "a marca mexeu nas fotos")
        launch()
        tap("Abrir a Leva 2")
        wait(r"faltam até 38 cartas\.")
        tap("Continuar")
        wait("Carta 3 de 40")
        wait("Capturar")
        tap("Voltar uma")
        wait(r"Carta 2 de 40: 1 foto")
    if marked() == [1]:
        tap("É proxy")
        wait("Marcada: proxy")
    return f"depois de cada queda: {seen}"


def marks_in_review():
    """Rever antes de acabar: a lista das marcadas, e a marca que se tira ali."""
    shell("input keyevent BACK")
    tap("Rever as fotos")
    wait(r"Marcadas como proxy: 1, 2\.")
    need(not find(r"Carta 3, pulada.*"), "a carta que ainda não veio aparece como pulada")
    shot("63-rever")
    tap("Carta 1")
    tap("Tirar a marca de proxy")
    wait(r"Esta carta está sem marca\.")
    shot("64-de-perto")
    tap("Voltar às fotos")
    wait(r"Marcadas como proxy: 2\.")
    need(marked() == [2], f"marcou {marked()}")
    tap("Continuar")
    wait("Carta 3 de 40")
    wait("Capturar")
    shell("input keyevent BACK")
    wait(r"2 cartas gravadas, .* Há fotos ou marcas ainda não enviadas\.")


def second_beside():
    """A leva 2 no celular que já tem as outras gravações: nenhuma delas muda."""
    tap("Abrir as cartas inéditas")
    wait(r"2 cartas gravadas, com mais 1 foto em outra posição, .*")
    shell("input keyevent BACK")
    opens_second()
    tap("É proxy")
    second_shot(1)
    need(marked() == [1], f"marcou {marked()}")
    same_120()
    shell("input keyevent BACK")
    wait(r"1 cartas gravadas, .*")


def only_wifi():
    """Sem Wi-Fi, com os dados móveis ligados: não envia, e diz."""
    before = traffic()
    shell("svc wifi disable")
    time.sleep(5)
    need("CELLULAR" in shell("dumpsys connectivity"), "o emulador está sem dados móveis: a prova não valeria")
    tap("Enviar pelo Wi-Fi")
    wait("Não dá para enviar agora")
    shot("21-sem-wifi")
    need(find(r"O Wi-Fi está desligado .*"), f"disse outra coisa: {words()}")
    tap("Entendi")
    need(traffic() == before, "saiu alguma coisa pelos dados móveis")
    shell("svc wifi enable")


def old_photos():
    """As que já estavam no celular: nome, tamanho, data e soma de cada arquivo."""
    places = " ".join(PLACES)
    return root(f"find {places} -type f | sort | xargs stat -c %n:%s:%Y; find {places} -type f | sort | xargs md5sum")


def with_120(version):
    """Como está o celular: 120 cartas da versão antiga, revistas, medidas e copiadas, e o ensaio de 8.
    A versão antiga grava duas, e a segunda se repete no disco."""
    global kept
    adb("uninstall", PACKAGE, check=False)
    need("Success" in adb("install", str(apk.with_name(f"captura-{version}-assinado.apk"))), "não instalou a antiga")
    shell(f"pm grant {PACKAGE} android.permission.CAMERA")
    shell("logcat -c", check=False)
    launch()
    tap("Abrir o teste")
    tap("Começar")
    capture(1, 120)
    capture(2, 120)
    shell(f"am force-stop {PACKAGE}")
    folder = session_folder()
    # A cópia nasce do root: dono e rótulo passam a ser os da pasta do aplicativo.
    lines = [f"cd {folder}", "for n in $(seq 3 120); do", "d=$(printf %03d-boa $n)", "cp -r 002-boa $d",
             'sed -i "s/\\"card\\": 2,/\\"card\\": $n,/" $d/captura.json', "done",
             "echo medidos > tempos.txt", f"mkdir -p {PILOT}/20261224-200000",
             f"for n in 1 2 3 4 5 6 7 8; do cp -r 00$n-boa {PILOT}/20261224-200000/; done", f"cp sessao.json {PILOT}/20261224-200000/",
             "cat /data/local/tmp/teste.json > sessao.json", f"cat /data/local/tmp/ensaio.json > {PILOT}/20261224-200000/sessao.json",
             "chown -R $(stat -c %u:%g sessao.json) . " + PILOT, "chcon -R $(stat -c %C sessao.json) . " + PILOT]
    info = json.loads(root(f"cat {folder}/sessao.json"))
    piles = [pile["key"] for pile in info["piles"]]
    done = info | {"reviewed": [f"boa/{key}" for key in piles], "copied": ["boa"]}
    small = done | {"round": "ensaio", "cards": 8, "recipe": "menor", "piles": [{"key": key, "size": 1} for key in piles]}
    need(len(piles) == 8 and info["cards"] == 120, f"a sessão antiga é outra: {info}")
    for name, content in (("teste", done), ("ensaio", small)):
        (out / f"{name}.json").write_text(json.dumps(content), encoding="utf-8")
        adb("push", str(out / f"{name}.json"), f"/data/local/tmp/{name}.json")
    script = out / "repete.sh"
    script.write_bytes(("\n".join(["set -e", *lines]) + "\n").encode())
    adb("push", str(script), "/data/local/tmp/repete.sh")
    root("sh /data/local/tmp/repete.sh")
    record = json.loads(root(f"cat {folder}/120-boa/captura.json"))
    need(record["card"] == 120, f"a carta 120 diz {record['card']}")
    launch()
    tap("Abrir o teste")
    wait(r"120 cartas gravadas, .*")
    need(not find(r"ATENÇÃO: cartas com problema.*"), words())
    shot("30-antiga")
    shell("input keyevent BACK")
    extra = 0
    if version == 5:
        # As fotos novas no meio: duas gravadas, e o resto por fazer.
        PLACES.append(FRESH)
        opens_fresh()
        capture(1, FRESH_CARDS)
        capture(2, FRESH_CARDS)
        extra = 2
    if version == 6:
        # As inéditas no meio: duas cartas, uma delas com uma foto extra.
        PLACES.append(UNSEEN)
        opens_unseen()
        unseen_shot(1)
        tap("Outra foto desta carta")
        unseen_shot(1, 2)
        tap("Próxima carta")
        unseen_shot(2)
        extra = 3
    shell(f"am force-stop {PACKAGE}")
    kept = old_photos()
    count = len([line for line in kept.splitlines() if "captura.json" in line]) // 2
    need(count == 128 + extra, f"há {count} registros, e não {128 + extra}")
    return f"{len(kept.splitlines()) // 2} arquivos da versão {version}"


def on_top():
    """A 7 por cima da antiga: as fotos iguais, e o aplicativo as abre."""
    version = lambda: int(re.search(r"versionCode=(\d+)", shell(f"dumpsys package {PACKAGE}")).group(1))
    old = version()
    need("Success" in adb("install", "-r", str(apk)), "não instalou por cima")
    need(version() == 7 > old, f"a versão era {old} e é {version()}")
    need(old_photos() == kept, "instalar por cima mexeu nas 120")
    launch()
    shot("31-comeco")
    tap("Abrir o teste")
    wait(r"120 cartas gravadas, .*")
    need(not find(r"ATENÇÃO: cartas com problema.*"), words())
    shell("input keyevent BACK")
    tap("Abrir o ensaio")
    wait(r"8 cartas gravadas, .*")
    need(find(r"O ensaio está pronto.*"), words())
    shell("input keyevent BACK")
    if FRESH in PLACES:
        tap("Abrir as fotos novas")
        wait(r"2 cartas gravadas, .*")
        wait(r"faltam até 38 cartas\.")
        shell("input keyevent BACK")
    same_120()
    return f"de {old} para 7"


def same_120():
    if kept is None:
        return
    need(old_photos() == kept, "as fotos que já estavam no celular mudaram")


def fresh_folder():
    found = root(f"ls {FRESH}").split()
    need(len(found) == 1, f"esperava uma sessão nova, e há {found}")
    return f"{FRESH}/{found[0]}"


def fresh_files():
    return root(f"ls {fresh_folder()}").split()


def opens_fresh():
    tap("Abrir as fotos novas")
    wait("Começar")
    shot("32-novas")
    tap("Começar")
    wait(r"Antigas de 1998 a 2014: até 10 cartas")
    wait("Pular o grupo")
    shot("33-grupo")


def skips_groups():
    """Grupos pulados e pela metade, e o de inclinar."""
    opens_fresh()
    capture(1, FRESH_CARDS)
    shot("34-camera")
    tap("Pular o resto do grupo")
    wait(r".*grupo pronto")
    shot("35-grupo-pronto")
    tap("Próximo grupo")
    for name in ("Antigas até 1998", "Pares com a mesma arte", "The List", "Promos", "Dupla face"):
        wait(rf"{name}: até \d+ cartas")
        tap("Pular o grupo")
    wait(r"Com reflexo no nome: até 4 cartas")
    shot("36-inclinar")
    capture(37, FRESH_CARDS)
    capture(38, FRESH_CARDS)
    tap("Pular o resto do grupo")
    wait(r".*grupo pronto")
    tap("Terminar as fotos novas")
    wait(r"As fotos novas estão prontas\..*")
    need(find(r"3 cartas gravadas, .*"), words())
    need(not find("Apagar.*") and not find("Medir tempos"), f"sobrou botão: {words()}")
    shot("37-prontas")
    files = fresh_files()
    need(sorted(f for f in files if f.endswith("-boa")) == ["001-boa", "037-boa", "038-boa"], f"gravou {files}")
    need(sum(f.endswith(".pulada") for f in files) == 37, f"pulou {files}")
    same_120()
    return tilted(37)


def tilted(card):
    """O grupo de inclinar: dez quadros em 3 a 4 segundos, sem os grandes."""
    record = json.loads(root(f"cat {fresh_folder()}/{card:03d}-boa/captura.json"))
    kinds = [f["kind"] for f in record["files"]]
    need(kinds == ["live"] * 10 + ["photo"] and record["recipe"] == "inclinando", f"gravou {kinds}")
    times = [f["atMs"] for f in record["files"] if f["kind"] == "live"]
    span = times[-1] - times[0]
    # O emulador entrega poucos quadros por segundo: aqui só o piso é certo.
    need(span >= 3000, f"os dez quadros couberam em {span} ms")
    return f"dez quadros em {span} ms, captura {record['times']}"


def redoes_skipped():
    """Um grupo pulado por engano: a carta se grava depois, em Rever as fotos."""
    tap("Rever as fotos")
    tap("Promos")
    tap(r"Carta 29, pulada\. Gravar")
    wait("Capturar")
    need(not find("Pular o resto do grupo"), "refazer uma carta oferece pular o grupo")
    tap("Capturar")
    wait(r".*grupo pronto", timeout=60)
    need("029-boa" in fresh_files(), f"não gravou: {fresh_files()}")
    shell("input keyevent BACK")
    wait(r"4 cartas gravadas, .*")
    same_120()


def light():
    """A mesa clara: quatro cartas e três trocas, com vinte quadros em cada troca."""
    tap("Abrir a mesa clara")
    tap("Começar")
    wait(r"Em cima de algo claro: até 4 cartas")
    shot("42-clara")
    for card in range(1, 5):
        capture(card, LIGHT_CARDS)
    wait(r".*grupo pronto")
    tap("Próximo grupo")
    wait(r"A mão trocando a carta: até 3 cartas")
    shot("43-troca")
    took = [capture(card, LIGHT_CARDS) for card in (5, 6, 7)]
    wait(r".*grupo pronto")
    tap("Terminar a mesa clara")
    wait(r"A mesa clara está pronta\..*")
    need(find(r"7 cartas gravadas, .*"), words())
    folder = f"{LIGHT}/{root(f'ls {LIGHT}').strip()}"
    kinds = [[f["kind"] for f in json.loads(root(f"cat {folder}/{card:03d}-boa/captura.json"))["files"]] for card in (2, 5)]
    need(kinds == [FULL_KINDS, ["live"] * 20 + ["photo"]], f"gravou {kinds}")
    swap = json.loads(root(f"cat {folder}/005-boa/captura.json"))
    frames = [f for f in swap["files"] if f["kind"] == "live"]
    span = frames[-1]["atMs"] - frames[0]["atMs"]
    need(swap["recipe"] == "trocando" and span >= 5500 and all(f["sensor"] for f in frames), f"a troca: {swap['recipe']}, {span} ms, sem sensor em {sum(not f['sensor'] for f in frames)}")
    same_120()
    return f"média de {sum(took) / len(took):.1f} s por troca"


def packs_fresh(expected, key="novas"):
    """A cópia só leva a sessão nova, com nome próprio. A da mesa clara leva também o teste do leitor."""
    tap("Preparar para copiar")
    wait(r"(?i)save", timeout=60)
    shot("38-pasta")
    tap(r"(?i)save")
    wait("Cópia pronta e conferida", timeout=180)
    wait(rf"prova-captura-{key}\.zip")
    shot("39-copiada")
    place = root("find /sdcard/ -name prova-captura-*.zip").splitlines()
    need(len(place) == 1 and place[0].endswith(f"prova-captura-{key}.zip"), f"achei {place}")
    root(f"cp {place[0]} /data/local/tmp/copia.zip && chmod 644 /data/local/tmp/copia.zip")
    adb("pull", "/data/local/tmp/copia.zip", str(out / "copia.zip"))
    with zipfile.ZipFile(out / "copia.zip") as copy:
        need(copy.testzip() is None, "o arquivo está estragado")
        names = copy.namelist()
        records = [json.loads(copy.read(n)) for n in names if n.endswith("/captura.json")]
        need(all(n.startswith(f"{key}-") for n in names), f"entrou outra coisa: {names[:5]}")
        need(len(records) == expected, f"vieram {len(records)} capturas")
        place = FRESH.replace("novas", key)
        folder = f"{place}/{root(f'ls {place}').strip()}"
        need([n.split("/", 1)[1] for n in names].count("leitura.txt") == (key == "clara"), f"o teste do leitor: {names[:5]}")
        here = dict(reversed(line.split(None, 1)) for line in root(f"find {folder} -type f | sort | xargs md5sum").splitlines())
        # O registro da sessão muda depois da cópia, quando ela é anotada.
        for name in names:
            if name.endswith("/leitura.txt"):
                need(copy.read(name).decode().strip() == (out / "leitura.txt").read_text(encoding="utf-8").strip(), "o teste do leitor saiu diferente")
            elif not name.endswith("sessao.json"):
                need(here[f"{folder}/{name.split('/', 1)[1]}"] == hashlib.md5(copy.read(name)).hexdigest(), f"{name} saiu diferente")
    tap("Voltar")
    wait(r".* Já copiada\.")
    same_120()
    return f"{len(names)} arquivos"


def full_disk(leave, work):
    blocks, size = map(int, shell("stat -f -c '%a %S' /data").split())
    root(f"fallocate -l {blocks * size - leave} /data/local/tmp/cheio")
    try:
        work()
    finally:
        root("rm -f /data/local/tmp/cheio")


def fresh_no_space():
    """Sem espaço para começar, nada se grava; e com o disco cheio no meio, o que há fica."""
    tap("Abrir as fotos novas")
    wait("Começar")

    def refuses():
        tap("Começar")
        wait("Falta espaço")
        need(find(r"Preciso de .* Não apague as fotos do teste para isso\."), words())
        shot("40-sem-espaco")
        tap("Entendi")
        need(not root(f"ls {FRESH}", check=False).startswith("20"), "criou a sessão sem espaço")

    full_disk(700_000_000, refuses)
    same_120()
    shell("input keyevent BACK")
    opens_fresh()
    capture(1, FRESH_CARDS)

    def fills():
        tap("Capturar")
        wait("Pouco espaço no celular")
        need(find(r"Libere espaço e toque em .* Não apague as fotos do teste para isso\."), words())
        shot("41-encheu")

    full_disk(700_000_000, fills)
    tap("Voltar")
    wait(r"1 cartas gravadas, .*")
    same_120()


def fresh_killed():
    """Fechado enquanto escreve a captura, não deixa nada pela metade, e volta na mesma carta."""
    script = out / "fecha.sh"
    script.write_bytes(f"cd {fresh_folder()}\nn=0\nwhile [ ! -e gravando ] && [ $n -lt 1000 ]; do sleep 0.03; n=$((n+1)); done\nam force-stop {PACKAGE}\nls\n".encode())
    adb("push", str(script), "/data/local/tmp/fecha.sh")
    for _ in range(4):
        tap("Continuar")
        wait("Capturar")
        tap("Capturar")
        before = root("sh /data/local/tmp/fecha.sh").split()
        launch()
        tap("Abrir as fotos novas")
        wait(r"faltam até \d+ cartas\.")
        after = fresh_files()
        taken = sorted(f for f in after if f.endswith("-boa"))
        need(sorted(after) == [*taken, "sessao.json"] and taken == [f"{n + 1:03d}-boa" for n in range(len(taken))], f"sobrou no disco: {after}")
        for place in taken:
            record = json.loads(root(f"cat {fresh_folder()}/{place}/captura.json"))
            sizes = dict(line.split() for line in root(f"cd {fresh_folder()}/{place} && stat -c \"%n %s\" *").splitlines())
            noted = {file["name"]: str(file["bytes"]) for file in record["files"]}
            need("foto.jpg" in noted and noted == {name: size for name, size in sizes.items() if name != "captura.json"}, f"{place} está pela metade: {noted} e {sizes}")
        same_120()
        if "gravando" in before:
            tap("Continuar")
            return f"no instante da queda havia {before}"
    raise RuntimeError(f"nenhuma queda pegou a escrita no meio: {before}")


def whole_fresh():
    """As 40, fechando também na revisão de um grupo."""
    took = []
    ready = sum(f.endswith("-boa") for f in fresh_files())
    for first, size in GROUPS:
        for card in range(first, first + size):
            if card > ready:
                took.append(capture(card, FRESH_CARDS))
        wait(r".*grupo pronto")
        if first == 11:
            shell(f"am force-stop {PACKAGE}")
            launch()
            tap("Abrir as fotos novas")
            tap("Continuar")
            wait(r"Antigas até 1998: grupo pronto")
    tap("Terminar as fotos novas")
    wait(r"As fotos novas estão prontas\..*")
    need(find(r"40 cartas gravadas, .*"), words())
    kinds = [f["kind"] for f in json.loads(root(f"cat {fresh_folder()}/012-boa/captura.json"))["files"]]
    need(kinds == FULL_KINDS, f"gravou {kinds}")
    same_120()
    return f"média de {sum(took) / len(took):.1f} s por captura; {tilted(40)}"


def quiet():
    """Nenhuma queda, e nada das fotos no registro do Android."""
    log = adb("logcat", "-d", "-b", "main,system,crash", check=False)
    (out / "logcat.txt").write_text(log, encoding="utf-8")
    for sign in (f"Process: {PACKAGE}", f"ANR in {PACKAGE}"):
        need(sign not in log, f"o Android registrou {sign}")
    pid = shell(f"pidof {PACKAGE}", check=False)
    need(pid, "o aplicativo não está aberto")
    groups = root(f"grep Groups /proc/{pid}/status")
    need(groups.startswith("Groups:"), f"não li os grupos do processo: {groups!r}")
    # Fora do envio, o aplicativo não abre conexão nenhuma: o Android conta os bytes de cada um.
    sent = traffic()
    need(part.startswith("enviar") or sent == 0, f"saíram {sent} bytes pela rede")
    return f"{sent} bytes pela rede"


STEPS = {
    "gravar": [
        ("instala e abre", installs),
        ("sem permissão, explica; com ela, segue", denied),
        ("grava a primeira pilha", first),
        ("fechado na revisão, e a foto de perto", reviews_again),
        ("fechado durante a gravação", killed),
        ("fechado entre as trocas de nome", between_names),
        ("regrava e pula", skips_and_redoes),
        ("sai e volta com a câmera aberta", background),
        ("termina a metade", half),
        ("prepara para copiar", pack),
        ("registro e tamanho", measures),
        ("sem queda, e a rede", quiet),
    ],
    "medir": [
        ("instala e abre", installs),
        ("primeira metade, curta", quick_first),
        ("volta ao começo", lambda: tap("Parar por agora")),
        ("mede os tempos", times),
        ("os dois motores nos 256 números", engines_agree),
        ("o teste do leitor interrompido", read_killed),
        ("testa o leitor", reads),
        ("volta ao teste", lambda: tap("Abrir o teste")),
        ("ensaio, troca de APK e teste separados", pilot),
        ("registro estragado não vira começo", broken_session),
        ("sem queda, e a rede", quiet),
    ],
    "enviar": [
        ("instala e abre", installs),
        ("primeira metade, curta", quick_first),
        ("volta ao começo", lambda: tap("Parar por agora")),
        ("envia pelo Wi-Fi, com o QR lido pela câmera", sends),
        ("sem Wi-Fi não envia", only_wifi),
        ("sem queda, e a rede", quiet),
    ],
    # Também à parte, pelo mesmo motivo: um envio por emulador.
    "enviar-meio": [
        ("instala e abre", installs),
        ("envia no meio, pela tela da câmera, e volta para a mesma carta", sends_midway),
        ("extra depois do envio", extra_after_sending),
        ("fechado no meio de uma extra", extra_killed),
        ("sem queda, e a rede", quiet),
    ],
    "zoom": [
        ("instala e abre", installs),
        ("o zoom se mantém", zooms),
        ("sem queda, e a rede", quiet),
    ],
    "por-cima-3": [
        ("120 gravadas na versão 3", lambda: with_120(3)),
        ("a 7 por cima, e as fotos iguais", on_top),
        ("grupos pulados e pela metade", skips_groups),
        ("carta de grupo pulado, gravada depois", redoes_skipped),
        ("copia só as novas", lambda: packs_fresh(4)),
        ("inéditas ao lado das antigas, com extras", unseen_beside),
        ("as fotos continuam iguais", same_120),
        ("sem queda, e a rede", quiet),
    ],
    "por-cima-4": [
        ("120 gravadas na versão 4", lambda: with_120(4)),
        ("a 7 por cima, e as fotos iguais", on_top),
        ("falta de espaço", fresh_no_space),
        ("fechado durante a gravação", fresh_killed),
        ("a sessão inteira", whole_fresh),
        ("copia só as novas", lambda: packs_fresh(40)),
        ("sem queda, e a rede", quiet),
    ],
    "por-cima-5": [
        ("120 e duas das novas gravadas na versão 5", lambda: with_120(5)),
        ("a 7 por cima, e as fotos iguais", on_top),
        ("testa o leitor nas fotos que já havia", lambda: reads(is_drawn=False)),
        ("as fotos continuam iguais", same_120),
        ("mesa clara", light),
        ("copia só a mesa clara, com o teste do leitor", lambda: packs_fresh(7, "clara")),
        ("sem queda, e a rede", quiet),
    ],
    "por-cima-6": [
        ("120 e três fotos das inéditas gravadas na versão 6", lambda: with_120(6)),
        ("a 7 por cima, e as fotos iguais", on_top),
        ("a leva 2 ao lado das antigas", second_beside),
        ("as fotos continuam iguais", same_120),
        ("sem queda, e a rede", quiet),
    ],
    # O segundo envio vai pela pasta: a cena do emulador guarda o primeiro QR.
    "enviar-leva2": [
        ("instala e abre", installs),
        ("marca, desmarca, e o registro não fala disso", marks_cards),
        ("envia no meio, com as marcas", lambda: sends(SECOND, "Enviar o que já tirei", r"Carta 2 de 40: 1 foto")),
        ("marca depois do envio", marks_after_sending),
        ("fechado ao marcar", marks_killed),
        ("revê e desmarca antes de acabar", marks_in_review),
        ("manda de novo, com as marcas novas", lambda: packs_fresh(2, "leva2")),
        ("sem queda, e a rede", quiet),
    ],
    # À parte: a cena do emulador guarda o primeiro QR, e um segundo envio leria o velho.
    "enviar-novas": [
        ("instala e abre", installs),
        ("envia as fotos novas", sends_fresh),
        ("sem queda, e a rede", quiet),
    ],
    "apagar": [
        ("instala e abre", installs),
        ("primeira metade, curta", quick_first),
        ("volta ao começo", lambda: tap("Parar por agora")),
        ("foto estragada não se copia", refuses_broken),
        ("nuvem recusada, sem um byte", refuses_cloud),
        ("prepara para copiar, com a tela acesa", quick_pack),
        ("sem espaço para começar", no_space),
        ("o espaço acaba no meio", full_during),
        ("apaga a metade copiada", erases_half),
        ("segunda metade, curta", second_half),
        ("apaga tudo", erases_all),
        ("versão menor, só sem espaço", small_version),
        ("sem queda, e a rede", quiet),
    ],
}

for name, step in STEPS[part]:
    begin = time.time()
    try:
        note = step()
        print(f"passou {name} ({time.time() - begin:.0f} s){f': {note}' if note else ''}", flush=True)
    except Exception as error:
        print(f"::error::FALHOU {name}: {error}".replace("\n", " "), flush=True)
        shot("falha")
        (out / "logcat.txt").write_text(adb("logcat", "-d", "-b", "main,system,crash", check=False), encoding="utf-8")
        sys.exit(1)
