"""Recebe, pelo Wi-Fi de casa, as fotos que o Prova Captura envia. Mostra um QR, guarda um envio e fecha.

    python recebe.py <pasta> [--ip <endereço deste computador>]

Só escuta no endereço da rede de casa. A conversa é TLS 1.3, com um certificado criado agora, e o QR
leva a impressão digital dele e um código que vale uma vez. Se o envio cair no meio, nada fica na
pasta, e aparece um QR novo.

Pede `cryptography` e `segno`. O envio:

    celular:    GRIMORIO1 <código> <tamanho aproximado>\\n
    computador: OK\\n, ou NO <motivo>\\n. Antes do OK não vai um byte de foto.
    celular:    pedaços [4 bytes de tamanho][conteúdo], um tamanho 0, o total (8 bytes) e o SHA-256
    computador: OK <SHA-256 do que recebeu> <nome do arquivo>\\n, só depois de conferir tudo e guardar
"""

import argparse
import datetime
import hashlib
import hmac
import ipaddress
import os
import queue
import re
import secrets
import shutil
import socket
import ssl
import struct
import tempfile
import threading
import time
import zipfile
from base64 import urlsafe_b64encode
from pathlib import Path

LIMIT = 4_000_000_000  # o índice do zip do aplicativo não passa disso
INDEX_LIMIT = 5_000_000  # o de 120 cartas tem uns 150 kB
KNOCK_S = 15  # quanto uma conexão pode levar até mostrar o código
STALL_S = 30  # e quanto o envio pode ficar parado
SEND_S = 3600
CHUNK = 1 << 20
SPARE = 500_000_000
HOME = [ipaddress.ip_network(n) for n in ("10.0.0.0/8", "172.16.0.0/12", "192.168.0.0/16")]
ENTRY = re.compile(r"((?:ensaio|teste|novas|clara|ineditas|leva2)-\d{8}-\d{6})/(sessao\.json|tempos\.txt|(?<=clara-.{15}/)leitura\.txt|(?<=leva2-.{15}/)marcas\.json|\d{3}(?:-[2-6])?-[a-z]+(?:\.pulada|/\w[\w-]*(?:\.\w+)?))")


class Refused(Exception):
    """O envio não serve. O motivo vai para o celular."""


def is_home(address):
    return any(ipaddress.ip_address(address) in network for network in HOME)


def home_address():
    """O endereço por onde este computador sai para a rede. Só pergunta ao Windows: nada é enviado."""
    with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as probe:
        try:
            probe.connect(("192.0.2.1", 9))
        except OSError:
            raise SystemExit("Este computador está sem rede. Ligue o Wi-Fi ou o cabo de rede e abra de novo.")
        address = probe.getsockname()[0]
    if not is_home(address):
        raise SystemExit(f"O endereço deste computador ({address}) não é de rede de casa. Desligue a VPN, se houver, e abra de novo.")
    return address


class Invite:
    """Um certificado, um código e uma porta, que só servem a um envio."""

    def __init__(self, address, shown):
        self.code = secrets.token_urlsafe(16)
        context, seal = self.certificate()
        self.context = context
        self.listener = socket.create_server((address, 0), backlog=4)
        self.listener.settimeout(0.5)
        self.text = f"PROVA-CAPTURA:1:{shown or address}:{self.listener.getsockname()[1]}:{seal}:{self.code}"

    @staticmethod
    def certificate():
        from cryptography import x509
        from cryptography.hazmat.primitives import hashes, serialization
        from cryptography.hazmat.primitives.asymmetric import ec

        key = ec.generate_private_key(ec.SECP256R1())
        name = x509.Name([x509.NameAttribute(x509.NameOID.COMMON_NAME, "Prova Captura")])
        now = datetime.datetime.now(datetime.timezone.utc)
        certificate = (
            x509.CertificateBuilder().subject_name(name).issuer_name(name).public_key(key.public_key())
            .serial_number(x509.random_serial_number())
            .not_valid_before(now - datetime.timedelta(days=1)).not_valid_after(now + datetime.timedelta(days=1))
            .sign(key, hashes.SHA256())
        )
        context = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
        context.minimum_version = ssl.TLSVersion.TLSv1_3
        context.num_tickets = 0
        # O Python só lê a chave de um arquivo: ele existe por um instante, e cifrado.
        password = secrets.token_bytes(32)
        with tempfile.TemporaryDirectory() as folder:
            file = Path(folder) / "chave.pem"
            file.write_bytes(
                key.private_bytes(serialization.Encoding.PEM, serialization.PrivateFormat.PKCS8, serialization.BestAvailableEncryption(password))
                + certificate.public_bytes(serialization.Encoding.PEM)
            )
            context.load_cert_chain(file, password=password)
        digest = hashlib.sha256(certificate.public_bytes(serialization.Encoding.DER)).digest()
        return context, urlsafe_b64encode(digest).decode().rstrip("=")


def read(connection, count, end):
    """`count` bytes, até a hora `end`. O prazo de cada leitura não basta: um byte por vez prenderia o programa."""
    data = bytearray()
    while len(data) < count:
        left = end - time.monotonic()
        if left <= 0:
            raise Refused("o envio demorou demais")
        connection.settimeout(min(left, STALL_S))
        try:
            part = connection.recv(count - len(data))
        except TimeoutError:
            raise Refused("o envio demorou demais")
        if not part:
            raise Refused("o envio parou no meio")
        data += part
    return bytes(data)


def read_line(connection, end):
    line = bytearray()
    while not line.endswith(b"\n"):
        if len(line) > 100:
            raise Refused("não entendi o pedido")
        line += read(connection, 1, end)
    return line.decode("ascii", "replace").strip()


def check_zip(file):
    """O arquivo abre inteiro e só tem o que o aplicativo põe nele."""
    try:
        # O Python lê o índice inteiro para a memória: antes, olha o tamanho que o fim do arquivo diz.
        with open(file, "rb") as raw:
            raw.seek(max(0, os.path.getsize(file) - 42))
            tail = raw.read()
        if len(tail) < 22 or tail[-22:-18] != b"PK\x05\x06":
            raise Refused("o arquivo chegou estragado")
        # O formato grande tem outro índice, com outro tamanho. O aplicativo não o usa.
        if tail[:4] == b"PK\x06\x07" or struct.unpack_from("<I", tail, len(tail) - 10)[0] > INDEX_LIMIT:
            raise Refused("há arquivos demais no envio")
        with zipfile.ZipFile(file) as copy:
            entries = copy.infolist()
            found = [ENTRY.fullmatch(entry.filename) for entry in entries]
            if not all(found) or len({match[1] for match in found}) != 1 or len({entry.filename for entry in entries}) != len(entries):
                raise Refused("há no arquivo algo que não é do Prova Captura")
            if not any(match[2] == "sessao.json" for match in found):
                raise Refused("falta o registro da gravação")
            # As marcas dizem a resposta de uma medida: só se confere que vieram, sem abrir nem mostrar.
            if found[0][1].startswith("leva2-") and not any(match[2] == "marcas.json" for match in found):
                raise Refused("faltam as marcas das cartas")
            if sum(entry.file_size for entry in entries) > LIMIT:
                raise Refused("o conteúdo passa do limite")
            if copy.testzip():
                raise Refused("há uma foto estragada no arquivo")
    except (zipfile.BadZipFile, NotImplementedError, RuntimeError, EOFError):
        raise Refused("o arquivo chegou estragado")


class Receiver:
    def __init__(self, folder, address, shown=None, minutes=10, tell=lambda kind, text: None):
        self.folder = Path(folder)
        self.address, self.shown, self.minutes, self.tell = address, shown, minutes, tell
        self.is_closed = False

    def run(self):
        """Um convite por vez, até um envio chegar inteiro. Devolve o nome do arquivo."""
        while not self.is_closed:
            invite = Invite(self.address, self.shown)
            self.tell("CONVITE", invite.text)
            with invite.listener:
                name = self.attend(invite)
            if name:
                self.tell("GUARDADO", name)
                return name
        return None

    def attend(self, invite):
        """Atende até o código ser usado ou vencer."""
        limit = time.monotonic() + self.minutes * 60
        while not self.is_closed and time.monotonic() < limit:
            try:
                plain, (peer, _) = invite.listener.accept()
            except TimeoutError:
                continue
            with plain:
                if not (is_home(peer) or ipaddress.ip_address(peer).is_loopback):
                    continue
                # Vale para o começo inteiro do TLS, e não para cada pedaço dele.
                plain.settimeout(10)
                with invite.context.wrap_socket(plain, server_side=True, do_handshake_on_connect=False) as connection:
                    try:
                        connection.do_handshake()
                    except (OSError, ValueError):
                        self.tell("RECUSADO", "uma conexão que não começou certo")
                        continue
                    is_used, name = self.serve(invite, connection)
                if is_used:
                    return name
        return None

    def serve(self, invite, connection):
        """Um pedido. Devolve se o código foi gasto e o nome do que ficou guardado."""
        is_used, name = False, None
        try:
            words = read_line(connection, time.monotonic() + KNOCK_S).split(" ")
            if len(words) != 3 or words[0] != "GRIMORIO1" or not re.fullmatch(r"\d{1,12}", words[2]):
                raise Refused("não entendi o pedido")
            if not hmac.compare_digest(words[1].encode(), invite.code.encode()):
                raise Refused("o código não é o deste QR")
            is_used = True
            size = int(words[2])
            if size > LIMIT:
                raise Refused("o envio passa do limite de 4 GB")
            # O celular diz o tamanho das fotos; o arquivo tem ainda os nomes e o índice.
            ceiling = min(LIMIT, size + size // 50 + 10_000_000)
            if shutil.disk_usage(self.folder).free < ceiling + SPARE:
                raise Refused("falta espaço no computador")
            connection.sendall(b"OK\n")
            self.tell("RECEBENDO", "0")
            name, digest = self.store(connection, size, ceiling)
            connection.sendall(f"OK {digest} {name}\n".encode())
        except Refused as error:
            self.tell("RECUSADO", str(error))
            self.refuse(connection, str(error))
        except OSError as error:
            # Depois de guardado, a queda é só da resposta: o arquivo está inteiro e fica.
            if not name:
                self.tell("RECUSADO", f"a conexão caiu ({error})")
        return is_used, name

    @staticmethod
    def refuse(connection, reason):
        """Diz o motivo e deixa o celular lê-lo: fechar com dados a caminho o apagaria."""
        try:
            connection.sendall(f"NO {reason}\n".encode())
            connection.settimeout(1)
            limit = time.monotonic() + 3
            while time.monotonic() < limit and connection.recv(CHUNK):
                pass
        except OSError:
            pass

    def store(self, connection, expected, ceiling):
        """Grava com nome provisório, e só dá o nome definitivo ao que está inteiro."""
        end = time.monotonic() + SEND_S
        draft = self.folder / f".recebendo-{secrets.token_hex(8)}.parte"
        try:
            with open(draft, "xb") as file:
                digest, total, shown = hashlib.sha256(), 0, 0
                while length := struct.unpack(">I", read(connection, 4, end))[0]:
                    if length > CHUNK or total + length > ceiling:
                        raise Refused("o envio passa do tamanho que o celular disse")
                    data = read(connection, length, end)
                    file.write(data)
                    digest.update(data)
                    total += length
                    percent = min(99, total * 100 // max(expected, 1))
                    if percent != shown:
                        shown = percent
                        self.tell("RECEBENDO", str(percent))
                claimed, seal = struct.unpack(">Q32s", read(connection, 40, end))
                if claimed != total or not hmac.compare_digest(seal, digest.digest()):
                    raise Refused("o que chegou não é igual ao que saiu do celular")
                file.flush()
                os.fsync(file.fileno())
            self.tell("CONFERINDO", str(total))
            check_zip(draft)
            name = f"prova-captura-wifi-{datetime.datetime.now():%Y%m%d-%H%M%S}-{secrets.token_hex(3)}.zip"
            # O link falha se o nome já existir: nada na pasta é substituído.
            os.link(draft, self.folder / name)
            return name, digest.hexdigest()
        except OSError as error:
            if isinstance(error, (TimeoutError, ConnectionError, ssl.SSLError)):
                raise
            raise Refused(f"o computador não conseguiu gravar ({error.strerror or error})")
        finally:
            draft.unlink(missing_ok=True)


def window(receiver, events):
    """O QR numa janela, e embaixo o que está acontecendo."""
    import tkinter

    import segno

    root = tkinter.Tk()
    root.title("Receber fotos do Prova Captura")
    root.configure(background="white")
    canvas = tkinter.Canvas(root, width=560, height=560, background="white", highlightthickness=0)
    canvas.pack(padx=20, pady=(20, 0))
    status = tkinter.Label(root, background="white", foreground="black", font=("Segoe UI", 14), wraplength=560, justify="center")
    status.pack(padx=20, pady=20)

    def draw(text):
        canvas.delete("all")
        rows = [list(row) for row in segno.make(text, error="m", micro=False).matrix_iter(border=4)]
        side = 560 // len(rows)
        edge = (560 - side * len(rows)) // 2
        for y, row in enumerate(rows):
            for x, dark in enumerate(row):
                if dark:
                    canvas.create_rectangle(edge + x * side, edge + y * side, edge + (x + 1) * side, edge + (y + 1) * side, fill="black", width=0)

    trouble = ""

    def follow():
        nonlocal trouble
        while not events.empty():
            kind, text = events.get()
            if kind == "CONVITE":
                draw(text)
                status["text"] = trouble + "No celular, toque em Enviar pelo Wi-Fi e aponte a câmera para este quadrado."
                trouble = ""
            elif kind == "RECUSADO":
                trouble = f"Não deu certo: {text}. "
                status["text"] = trouble + "Tente de novo no celular."
            elif kind == "RECEBENDO":
                canvas.delete("all")
                status["text"] = f"Recebendo: {text}%. Não feche esta janela."
            elif kind == "CONFERINDO":
                status["text"] = "Conferindo o que chegou. Não feche esta janela."
            elif kind == "GUARDADO":
                status["text"] = f"Pronto. As fotos chegaram inteiras:\n{text}\nPode fechar esta janela."
            elif kind == "PAROU":
                status["text"] = f"O programa parou: {text}"
        root.after(150, follow)

    follow()
    root.mainloop()
    receiver.is_closed = True


def main():
    parser = argparse.ArgumentParser(description="Recebe as fotos do Prova Captura pelo Wi-Fi de casa.")
    parser.add_argument("pasta", type=Path)
    parser.add_argument("--ip", help="o endereço deste computador na rede de casa, se ele tiver mais de um")
    parser.add_argument("--linhas", action="store_true", help="para os testes: em vez da janela, uma linha por acontecimento")
    parser.add_argument("--anuncia", help="para os testes: o endereço que vai no convite")
    options = parser.parse_args()
    if not options.pasta.is_dir():
        raise SystemExit(f"Não achei a pasta {options.pasta}")
    address = options.ip or home_address()
    if options.linhas:
        Receiver(options.pasta, address, options.anuncia, tell=lambda kind, text: print(kind, text, flush=True)).run()
        return
    if not is_home(address):
        raise SystemExit(f"{address} não é endereço de rede de casa")
    events = queue.Queue()
    receiver = Receiver(options.pasta, address, tell=lambda kind, text: events.put((kind, text)))

    def work():
        try:
            receiver.run()
        except Exception as error:
            events.put(("PAROU", str(error)))

    threading.Thread(target=work, daemon=True).start()
    window(receiver, events)


if __name__ == "__main__":
    main()
