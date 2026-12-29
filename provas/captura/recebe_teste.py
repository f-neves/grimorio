"""O receptor diante de um celular que mente, corta ou cai. O envio certo, com o cliente do
aplicativo, está no SendTest.kt.

    python -m unittest recebe_teste    (nesta pasta)
"""

import collections
import errno
import hashlib
import io
import queue
import socket
import ssl
import struct
import tempfile
import threading
import time
import unittest
import zipfile
from pathlib import Path
from unittest import mock

import recebe

BASE = "teste-20261224-100000"


def packed(names=(f"{BASE}/sessao.json", f"{BASE}/001-boa/captura.json", f"{BASE}/001-boa/foto.jpg", f"{BASE}/002-boa.pulada")):
    out = io.BytesIO()
    with zipfile.ZipFile(out, "w") as copy:
        for name in names:
            copy.writestr(name, name.encode() * 5000)
    return out.getvalue()


class NamesTest(unittest.TestCase):
    def test_rounds(self):
        for name, is_known in (("ensaio", True), ("teste", True), ("novas", True), ("clara", True), ("ineditas", True), ("leva2", True), ("outra", False)):
            self.assertEqual(is_known, bool(recebe.ENTRY.fullmatch(f"{name}-20261227-100000/037-boa/ao-vivo-10.jpg")), name)
            self.assertEqual(name == "clara", bool(recebe.ENTRY.fullmatch(f"{name}-20261227-100000/leitura.txt")), name)
            self.assertEqual(name == "leva2", bool(recebe.ENTRY.fullmatch(f"{name}-20261227-100000/marcas.json")), name)


    def test_extras(self):
        for name, is_known in (("001-boa/foto.jpg", True), ("001-2-boa/foto.jpg", True), ("037-6-boa/captura.json", True), ("001-1-boa/foto.jpg", False),
                               ("001-7-boa/foto.jpg", False), ("001-22-boa/foto.jpg", False), ("apagando-1/foto.jpg", False)):
            self.assertEqual(is_known, bool(recebe.ENTRY.fullmatch(f"ineditas-20261228-100000/{name}")), name)


class ReceiverTest(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.folder = Path(folder.name)
        self.events = queue.Queue()
        self.receiver = recebe.Receiver(self.folder, "127.0.0.1", tell=lambda *event: self.events.put(event))
        self.thread = threading.Thread(target=self.receiver.run, daemon=True)
        self.thread.start()
        self.addCleanup(self.thread.join, 10)
        self.addCleanup(setattr, self.receiver, "is_closed", True)

    def event(self, kind):
        while True:
            found, text = self.events.get(timeout=15)
            if found == kind:
                return text

    def send(self, invite, data, code=None, size=None, claimed=None, digest=None, stop=None):
        """Um envio, com a mentira que o teste quiser. Devolve as respostas do computador."""
        _, _, address, port, _, right = invite.split(":")
        context = ssl.SSLContext(ssl.PROTOCOL_TLS_CLIENT)
        context.check_hostname, context.verify_mode = False, ssl.CERT_NONE
        with socket.create_connection((address, int(port)), timeout=15) as plain, context.wrap_socket(plain) as connection:
            self.assertEqual("TLSv1.3", connection.version())
            answers = connection.makefile("rb")
            connection.sendall(f"GRIMORIO1 {code or right} {size or len(data)}\n".encode())
            first = answers.readline().decode().strip()
            if first != "OK":
                return [first]
            for at in range(0, len(data), 50_000):
                if stop is not None and at >= stop:
                    return [first]
                part = data[at:at + 50_000]
                connection.sendall(struct.pack(">I", len(part)) + part)
            total = len(data) if claimed is None else claimed
            connection.sendall(struct.pack(">IQ", 0, total) + (digest or hashlib.sha256(data).digest()))
            return [first, answers.readline().decode().strip()]

    def assert_empty(self):
        self.assertEqual([], list(self.folder.iterdir()))

    def refused(self, reason, data, **lie):
        answers = self.send(self.event("CONVITE"), data, **lie)
        self.assertIn(reason, answers[-1])
        self.assertTrue(answers[-1].startswith("NO "))
        self.event("CONVITE")
        self.assert_empty()

    def test_whole(self):
        data = packed()
        answers = self.send(self.event("CONVITE"), data)
        name = self.event("GUARDADO")
        self.assertEqual(["OK", f"OK {hashlib.sha256(data).hexdigest()} {name}"], answers)
        self.assertEqual([name], [file.name for file in self.folder.iterdir()])
        self.assertEqual(data, (self.folder / name).read_bytes())
        self.thread.join(5)
        self.assertFalse(self.thread.is_alive(), "devia parar depois de um envio")

    def test_sent_again(self):
        """Um envio no meio e outro com mais fotos: os dois ficam, e o primeiro não muda."""
        base = "ineditas-20261228-100000"
        first = packed((f"{base}/sessao.json", f"{base}/001-boa/captura.json", f"{base}/001-boa/foto.jpg"))
        more = packed((f"{base}/sessao.json", f"{base}/001-boa/captura.json", f"{base}/001-boa/foto.jpg", f"{base}/001-2-boa/captura.json", f"{base}/001-2-boa/foto.jpg"))
        self.send(self.event("CONVITE"), first)
        old = self.event("GUARDADO")
        again = recebe.Receiver(self.folder, "127.0.0.1", tell=lambda *event: self.events.put(event))
        threading.Thread(target=again.run, daemon=True).start()
        self.addCleanup(setattr, again, "is_closed", True)
        self.send(self.event("CONVITE"), more)
        new = self.event("GUARDADO")
        self.assertEqual({old: first, new: more}, {file.name: file.read_bytes() for file in self.folder.iterdir()})

    def test_marks(self):
        """A Leva 2 só entra com as marcas, e nada do que o programa diz mostra o conteúdo delas."""
        base = "leva2-20261230-100000"
        names = (f"{base}/sessao.json", f"{base}/001-boa/captura.json", f"{base}/001-boa/foto.jpg")
        self.refused("faltam as marcas", packed(names))
        out = io.BytesIO()
        with zipfile.ZipFile(out, "w") as copy:
            for name in names:
                copy.writestr(name, name)
            copy.writestr(f"{base}/marcas.json", "SEGREDO")
        told = []
        again = recebe.Receiver(self.folder, "127.0.0.1", tell=lambda *event: (told.append(event), self.events.put(event)))
        threading.Thread(target=again.run, daemon=True).start()
        self.addCleanup(setattr, again, "is_closed", True)
        self.send(self.event("CONVITE"), out.getvalue())
        self.assertEqual(out.getvalue(), (self.folder / self.event("GUARDADO")).read_bytes())
        self.assertFalse([event for event in told if "SEGREDO" in str(event) or "marca" in str(event)])

    def test_wrong_code_does_not_spend_the_right_one(self):
        invite = self.event("CONVITE")
        self.assertEqual(["NO o código não é o deste QR"], self.send(invite, packed(), code="A" * 22))
        self.assert_empty()
        self.assertEqual(2, len(self.send(invite, packed())))

    def test_code_works_once(self):
        invite = self.event("CONVITE")
        self.send(invite, packed(), stop=0)
        self.assertNotEqual(invite, self.event("CONVITE"))
        with self.assertRaises(OSError):
            self.send(invite, packed())
        self.assert_empty()

    def test_drop_in_the_middle(self):
        self.send(self.event("CONVITE"), packed(), stop=100_000)
        self.assertIn("parou no meio", self.event("RECUSADO"))
        self.assertEqual(2, len(self.send(self.event("CONVITE"), packed())))

    def test_cut_file(self):
        self.refused("estragado", packed()[:-30])

    def test_wrong_sum(self):
        self.refused("não é igual", packed(), digest=bytes(32))

    def test_wrong_total(self):
        self.refused("não é igual", packed(), claimed=5)

    def test_bad_names(self):
        for name in (f"{BASE}/../../fora.txt", "C:/fora.txt", f"{BASE}\\fora.txt", "/fora.txt", f"{BASE}/001-boa/../x", f"{BASE}/001-boa/.x", f"{BASE}/sessao.json\n"):
            with self.subTest(name=name), self.assertRaises(recebe.Refused):
                file = self.folder / "mau.zip"
                file.write_bytes(packed([f"{BASE}/sessao.json", name]))
                recebe.check_zip(file)
        (self.folder / "mau.zip").unlink()
        self.refused("não é do Prova Captura", packed([f"{BASE}/sessao.json", f"{BASE}/../../fora.txt"]))

    def test_broken_photo(self):
        data = bytearray(packed())
        data[data.index(b"foto.jpg") + 100] ^= 1
        self.refused("estragada", bytes(data))

    def test_too_big(self):
        self.refused("4 GB", packed(), size=recebe.LIMIT + 1)

    def test_bigger_than_it_said(self):
        self.refused("tamanho que o celular disse", bytes(11_000_000), size=10)

    def test_too_many_entries(self):
        with mock.patch.object(recebe, "INDEX_LIMIT", 100):
            self.refused("arquivos demais", packed())

    def test_slow_send_ends(self):
        with mock.patch.object(recebe, "SEND_S", 2):
            invite = self.event("CONVITE")
            _, _, address, port, _, code = invite.split(":")
            context = ssl.SSLContext(ssl.PROTOCOL_TLS_CLIENT)
            context.check_hostname, context.verify_mode = False, ssl.CERT_NONE
            with socket.create_connection((address, int(port))) as plain, context.wrap_socket(plain) as connection:
                connection.sendall(f"GRIMORIO1 {code} 1000\n".encode())
                start = time.monotonic()
                try:
                    while time.monotonic() - start < 15:
                        connection.sendall(struct.pack(">IB", 1, 65))
                        time.sleep(0.2)
                except OSError:
                    pass
                self.assertLess(time.monotonic() - start, 10)
        self.event("CONVITE")
        self.assert_empty()

    def test_big_format(self):
        data = packed()
        with self.assertRaises(recebe.Refused):
            file = self.folder / "grande.zip"
            file.write_bytes(data[:-22] + b"PK\x06\x07" + bytes(16) + data[-22:])
            recebe.check_zip(file)
        file.unlink()

    def test_slow_knock_does_not_hold_the_door(self):
        with mock.patch.object(recebe, "KNOCK_S", 1):
            invite = self.event("CONVITE")
            _, _, address, port, _, _ = invite.split(":")
            context = ssl.SSLContext(ssl.PROTOCOL_TLS_CLIENT)
            context.check_hostname, context.verify_mode = False, ssl.CERT_NONE
            with socket.create_connection((address, int(port))) as plain, context.wrap_socket(plain) as connection:
                start = time.monotonic()
                try:
                    for _ in range(50):
                        connection.sendall(b"G")
                        time.sleep(0.1)
                except OSError:
                    pass
                self.assertIn("demorou demais", self.event("RECUSADO"))
                self.assertLess(time.monotonic() - start, 7)
        self.assertEqual(2, len(self.send(invite, packed())))

    def test_no_space(self):
        usage = collections.namedtuple("usage", "total used free")(1, 1, 1000)
        with mock.patch.object(recebe.shutil, "disk_usage", return_value=usage):
            self.refused("falta espaço", packed())

    def test_disk_fills_up(self):
        with mock.patch.object(recebe.os, "fsync", side_effect=OSError(errno.ENOSPC, "disco cheio")):
            self.refused("disco cheio", packed())

    def test_never_replaces(self):
        with mock.patch.object(recebe.os, "link", side_effect=FileExistsError(errno.EEXIST, "já existe")):
            self.refused("já existe", packed())

    def test_expires(self):
        events = queue.Queue()
        receiver = recebe.Receiver(self.folder, "127.0.0.1", minutes=0, tell=lambda *event: events.put(event))
        threading.Thread(target=receiver.run, daemon=True).start()
        (_, first), (_, second) = events.get(timeout=15), events.get(timeout=15)
        receiver.is_closed = True
        self.assertNotEqual(first, second)
        with self.assertRaises(OSError):
            self.send(first, packed())

    def test_home_addresses(self):
        for address in ("10.0.0.1", "172.16.0.1", "172.31.255.1", "192.168.1.9"):
            self.assertTrue(recebe.is_home(address))
        for address in ("8.8.8.8", "172.32.0.1", "192.169.0.1", "100.64.0.1", "169.254.1.1", "127.0.0.1"):
            self.assertFalse(recebe.is_home(address))


if __name__ == "__main__":
    unittest.main()
