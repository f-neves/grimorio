"""O QR do computador de mentira: python send-code.py <pasta do send-code.sh>

O emulador vê esta máquina em 10.0.2.2, e o app-send.mjs atende na porta 53124.
"""
import base64
import hashlib
import pathlib
import sys

import segno

folder = pathlib.Path(sys.argv[1])
digest = hashlib.sha256((folder / "certificado.der").read_bytes()).digest()
seal = base64.urlsafe_b64encode(digest).decode().rstrip("=")
code = (folder / "codigo.txt").read_text()
segno.make(f"GRIMORIO:1:10.0.2.2:53124:{seal}:{code}", error="m", micro=False).save(
    str(folder / "codigo.png"), scale=20, border=4
)
