#!/usr/bin/env bash
# Cerca a câmera do emulador com oito cartazes, um a cada 45 graus: para onde quer que ela olhe, há
# um de frente. O prova.py põe neles o QR do envio. Até lá, cada um tem a sua cor, para se saber
# pela tela qual está de frente.
set -euo pipefail

room=$ANDROID_HOME/emulator/resources
[ -f "$room/Toren1BD.posters" ] || { echo "::error::não achei a cena do emulador"; exit 1; }
python3 - "$room" << 'EOF'
import math
import struct
import sys
import zlib


def chunk(kind, data):
    return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))


# O console do emulador só troca a imagem destes dois nomes.
names = {0: "wall", 4: "table"}
lines = []
for at in range(8):
    # Vermelho, verde e azul são os três dígitos binários do número do lado.
    color = bytes(230 if at >> bit & 1 else 40 for bit in (2, 1, 0))
    image = b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", 64, 64, 8, 2, 0, 0, 0))
    image += chunk(b"IDAT", zlib.compress((b"\0" + color * 64) * 64)) + chunk(b"IEND", b"")
    open(f"{sys.argv[1]}/lado{at}.png", "wb").write(image)
    turn = math.radians(at * 45)
    lines += [f"poster {names.get(at, f'lado{at}')}", "size 0.7 0.7", f"position {1.3 * math.sin(turn):.3f} 0 {-1.3 * math.cos(turn):.3f}",
              f"rotation 0 {-at * 45} 0", f"default lado{at}.png", ""]
open(f"{sys.argv[1]}/Toren1BD.posters", "w").write("\n".join(lines))
EOF
