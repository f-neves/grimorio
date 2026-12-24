"""Procura no APK pronto quem abre conexão de rede, e recusa quem não for o envio.

    python3 conexoes.py <arquivo.apk> <dexdump>

No código Java e Kotlin, olha cada chamada; nos programas em C++ e Rust, as funções do sistema que
eles pedem. Não vê código que se monte sozinho em tempo de execução.
"""

import re
import struct
import subprocess
import sys
import tempfile
import zipfile
from pathlib import Path

OPENS = re.compile(
    r"Ljava/net/(Socket|ServerSocket|DatagramSocket|MulticastSocket);\.(<init>|connect|send)"
    r"|Ljava/net/URL;\.open|Ljava/net/InetAddress;\.(getByName|getAllByName)"
    r"|Ljava/nio/channels/(SocketChannel|DatagramChannel|ServerSocketChannel|AsynchronousSocketChannel);\.open"
    r"|Ljavax/net/(ssl/)?S\w*Factory;\.createS|Landroid/net/Network;\.(openConnection|getSocketFactory|bindSocket)"
    r"|Landroid/net/(ConnectivityManager;\.(requestNetwork|bindProcessToNetwork)|http/|SSLCertificateSocketFactory)"
    r"|Landroid/system/Os;\.(socket|connect|sendto)|Landroid/webkit/WebView;|Landroid/app/DownloadManager;\.enqueue"
    r"|Landroid/media/MediaPlayer;\.setDataSource|Lokhttp3?/|Lorg/chromium/net/"
)
OURS = ("Lcom/neves/grimorio/prova/Sender", "Lcom/neves/grimorio/prova/HomeNetwork")
# Leem arquivos de dentro do próprio APK pelo endereço deles, e não a rede.
LOCAL = {"Lkotlin/io/TextStreamsKt;", "Lkotlinx/coroutines/internal/FastServiceLoader;"}
NATIVE = {"socket", "connect", "getaddrinfo", "gethostbyname", "sendto", "sendmsg", "android_getaddrinfofornetwork"}


def imports(data):
    """As funções que um .so pede ao sistema."""
    table = struct.unpack_from("<Q", data, 40)[0]
    size, count = struct.unpack_from("<HH", data, 58)
    sections = [struct.unpack_from("<IIQQQQIIQQ", data, table + at * size) for at in range(count)]
    for section in (s for s in sections if s[1] == 11):
        names = sections[section[6]][4]
        for at in range(section[4], section[4] + section[5], 24):
            name, _, _, where = struct.unpack_from("<IBBH", data, at)
            if where == 0 and name:
                yield data[names + name:data.index(b"\0", names + name)].decode()


found, ours, libraries = [], set(), 0
with zipfile.ZipFile(sys.argv[1]) as apk, tempfile.TemporaryDirectory() as folder:
    for name in apk.namelist():
        if name.endswith(".so"):
            libraries += 1
            found += [f"{name} pede {function}" for function in set(imports(apk.read(name))) & NATIVE]
        elif re.fullmatch(r"classes\d*\.dex", name):
            file = Path(folder) / name
            file.write_bytes(apk.read(name))
            owner = None
            dump = subprocess.Popen([sys.argv[2], "-d", str(file)], stdout=subprocess.PIPE, text=True, errors="replace")
            for line in dump.stdout:
                if "Class descriptor" in line:
                    owner = line.split("'")[1]
                elif "invoke-" in line and (call := OPENS.search(line)):
                    if owner.startswith(OURS):
                        ours.add(call[0])
                    elif not (owner in LOCAL and call[0] == "Ljava/net/URL;.open"):
                        found.append(f"{owner} chama {call[0]}")
            if dump.wait():
                sys.exit("o dexdump falhou")
if not ours:
    sys.exit("não achei nem o envio: a procura não está vendo o código")
if found:
    sys.exit("\n".join(sorted(set(found))))
print(f"conexões: só o envio ({', '.join(sorted(ours))}); {libraries} bibliotecas nativas sem função de rede")
