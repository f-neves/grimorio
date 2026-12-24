#!/usr/bin/env bash
# Cerca a câmera do emulador com oito cartazes, um a cada 45 graus: para onde quer que ela olhe, há
# um de frente. O prova.py põe neles o QR do envio.
set -euo pipefail

file=$ANDROID_HOME/emulator/resources/Toren1BD.posters
[ -f "$file" ] || { echo "::error::não achei a cena do emulador"; exit 1; }
python3 - "$file" << 'EOF'
import math
import sys

lines = []
for at in range(8):
    turn = math.radians(at * 45)
    lines += [f"poster lado{at}", "size 0.7 0.7", f"position {1.3 * math.sin(turn):.3f} 0 {-1.3 * math.cos(turn):.3f}",
              f"rotation 0 {-at * 45} 0", "default poster.png", ""]
open(sys.argv[1], "w").write("\n".join(lines))
EOF
