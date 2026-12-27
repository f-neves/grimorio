"""As letras do leitor, uma por linha, tiradas do inference.yml que vem com a rede.

    python3 letras.py <inference.yml> <letras.txt>
"""
import json
import sys
from pathlib import Path


def plain(text):
    if text[:1] == "'":
        return text[1:-1].replace("''", "'")
    return json.loads(text) if text[:1] == '"' else text


# Só pelo \n: a lista tem letras que o splitlines tomaria por fim de linha.
lines = Path(sys.argv[1]).read_text(encoding="utf-8").split("\n")
letters = []
for line in lines[[line.strip() for line in lines].index("character_dict:") + 1:]:
    if not line.lstrip(" ").startswith("- "):
        break
    letters.append(plain(line.lstrip(" ")[2:]))
Path(sys.argv[2]).write_bytes("\n".join(letters).encode())
