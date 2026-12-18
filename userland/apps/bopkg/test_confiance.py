"""HOST. python3 test_confiance.py BOPKG [APKINDEX.tar.gz zlib-1.3.2-r0.apk]

Le miroir HTTP est local. Sans fichiers fournis, on récupère les deux archives
Alpine signées par HTTPS. Aucune clé de test ni dérogation dans le binaire.
"""
import gzip
import http.server
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import threading
import urllib.request
import zlib


def segments(raw):
    while raw:
        z = zlib.decompressobj(31)
        z.decompress(raw)
        assert z.eof
        yield raw[:len(raw) - len(z.unused_data)]
        raw = z.unused_data


def corrompt(segment):
    # CRC gzip encore valide. Seule la chaîne de confiance doit refuser.
    data = bytearray(gzip.decompress(segment))
    data[-1] ^= 1
    return gzip.compress(data)


def essai(bopkg, index, paquet, dossier):
    nom = "zlib-1.3.2-r0.apk"
    miroir = {"/APKINDEX.tar.gz": index, "/" + nom: paquet}

    class Miroir(http.server.BaseHTTPRequestHandler):
        def do_GET(self):
            if self.path not in miroir:
                self.send_error(404)
                return
            self.send_response(200)
            self.end_headers()
            self.wfile.write(miroir[self.path])

        def log_message(self, *args):
            pass

    with http.server.HTTPServer(("127.0.0.1", 0), Miroir) as serveur:
        threading.Thread(target=serveur.serve_forever, daemon=True).start()
        etat, root, cache = (dossier / x for x in ("etat", "root", "cache"))
        env = dict(os.environ, BOPKG_RACINE=str(root), BOPKG_ETAT=str(etat),
                   BOPKG_TELECHARGEMENTS=str(cache),
                   BOPKG_MIROIR=f"http://127.0.0.1:{serveur.server_port}")

        def lance(*args, refus=None):
            p = subprocess.run([bopkg, *args], env=env, capture_output=True,
                               timeout=15, text=True)
            assert p.returncode == (1 if refus else 0), (args, p)
            if refus:
                assert refus in p.stderr, p

        lance("update")
        local = etat / "APKINDEX.0"
        assert local.read_bytes() == index
        sig, corps = segments(index)
        for mauvais in (corps, corrompt(sig) + corps, sig + corrompt(corps), index + corps):
            miroir["/APKINDEX.tar.gz"] = mauvais
            lance("update", refus="INDEX_REFUSE")
            assert local.read_bytes() == index
            local.write_bytes(mauvais)
            lance("get", "zlib", refus="INDEX_REFUSE")
            local.write_bytes(index)

        sig, ctrl, data = segments(paquet)
        fichier = dossier / "test.apk"
        for mauvais in (ctrl + data, corrompt(sig) + ctrl + data,
                        sig + corrompt(ctrl) + data, sig + ctrl + corrompt(data),
                        paquet + data, paquet[:-1]):
            fichier.write_bytes(mauvais)
            lance("install-file", fichier, refus="AUTHENTIFICATION_REFUSEE")
            assert not root.exists() and not (etat / "zlib.files").exists()

        miroir["/" + nom] = sig + ctrl + corrompt(data)
        lance("install", "zlib", refus="AUTHENTIFICATION_REFUSEE")
        assert not (cache / nom).exists()
        miroir["/" + nom] = paquet
        lance("install", "zlib")
        lance("remove", "zlib")
        (cache / nom).write_bytes(paquet[:-1])
        lance("install", "zlib")
        assert (cache / nom).read_bytes() == paquet
        assert (root / "lib/libz.so.1").is_file()
        lance("remove", "zlib")
        assert not (root / "lib/libz.so.1").exists()
        lance("install-file", cache / nom)
        assert (root / "lib/libz.so.1").is_file()
        temoin = dossier / "temoin"
        temoin.touch()
        (etat / "zlib.files").write_text("lib/libz.so.1\n../temoin\n")
        lance("remove", "zlib", refus="MANIFESTE_REFUSE")
        assert temoin.exists() and (root / "lib/libz.so.1").is_file()
        serveur.shutdown()


if __name__ == "__main__":
    if len(sys.argv) == 4:
        index, paquet = (Path(f).read_bytes() for f in sys.argv[2:])
    elif len(sys.argv) == 2:
        base = "https://dl-cdn.alpinelinux.org/alpine/v3.20/main/x86_64/"
        index, paquet = (urllib.request.urlopen(base + nom, timeout=30).read()
                         for nom in ("APKINDEX.tar.gz", "zlib-1.3.2-r0.apk"))
    else:
        sys.exit(__doc__)
    with tempfile.TemporaryDirectory() as dossier:
        essai(sys.argv[1], index, paquet, Path(dossier))
    print("BOPKG_CONFIANCE_HOST_OK")
