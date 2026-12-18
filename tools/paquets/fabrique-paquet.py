#!/usr/bin/env python3
"""Fabrique un paquet `.bpkg` signe (format : system/pkg-core/src/paquet.rs).

  fabrique-paquet.py --cle cle.pem|--graine-test --id ID --nom NOM --version V
      [--icone chemin] [--lance chemin] [--depend ID[>=V]]...
      --fichier SOURCE:CHEMIN[:x]... -o sortie.bpkg
  fabrique-paquet.py --cle cle.pem --publique        # moitie publique en hex

La cle privee (PEM Ed25519) reste hors du depot. `--graine-test` : cle de TEST
publique, jamais une cle de confiance d'un systeme livre.
"""
import argparse, hashlib, struct, sys
from cryptography.hazmat.primitives import serialization
from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey

GRAINE_TEST = b"bouchaud-pkg-test-seed-0000-0000"  # 32 octets


def charge(fichiers):
    out = b""
    for src, chemin, exe in fichiers:
        data = open(src, "rb").read()
        out += (b"X" if exe else b"F") + bytes([len(chemin)]) + chemin.encode() + struct.pack("<I", len(data)) + data
    return out


def main():
    a = argparse.ArgumentParser()
    a.add_argument("--cle")
    a.add_argument("--graine-test", action="store_true")
    a.add_argument("--publique", action="store_true")
    a.add_argument("--id"); a.add_argument("--nom"); a.add_argument("--version")
    a.add_argument("--icone", default="-"); a.add_argument("--lance", default="-")
    a.add_argument("--depend", action="append", default=[])
    a.add_argument("--fichier", action="append", default=[])
    a.add_argument("-o")
    r = a.parse_args()
    if r.graine_test:
        k = Ed25519PrivateKey.from_private_bytes(GRAINE_TEST)
    elif r.cle:
        k = serialization.load_pem_private_key(open(r.cle, "rb").read(), None)
    else:
        sys.exit("--cle ou --graine-test requis")
    pub = k.public_key().public_bytes(serialization.Encoding.Raw, serialization.PublicFormat.Raw)
    if r.publique:
        print(pub.hex()); return
    fichiers = []
    for f in r.fichier:
        p = f.split(":")
        fichiers.append((p[0], p[1], len(p) > 2 and p[2] == "x"))
    c = charge(fichiers)
    taille = sum(len(open(s, "rb").read()) for s, _, _ in fichiers)
    m = f"bouchaud-paquet-v1\nid={r.id}\nnom={r.nom}\nversion={r.version}\ntaille={taille}\n"
    m += f"charge_sha256={hashlib.sha256(c).hexdigest()}\ncharge_octets={len(c)}\nicone={r.icone}\nlance={r.lance}\n"
    for d in sorted(r.depend):
        m += f"depend={d}\n"
    mb = m.encode()
    out = b"BPKG1\n" + struct.pack("<I", len(mb)) + mb + k.sign(mb) + c
    open(r.o, "wb").write(out)


main()
