#!/usr/bin/env python3
"""Fabrique un index de depot `.bidx` signe (format : system/pkg-core/src/catalogue.rs).

  fabrique-index.py --cle cle.pem|--graine-test --sequence N -o index.bidx \
      --paquet fichier.bpkg URL "resume" [icone.png URL_ICONE]   (repetable)

Le nom, la version et la taille viennent du manifeste du .bpkg (jamais ressaisis).
"""
import argparse, hashlib, re, struct, sys
from cryptography.hazmat.primitives import serialization
from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey

GRAINE_TEST = b"bouchaud-pkg-test-seed-0000-0000"


def champs(bpkg):
    n = struct.unpack("<I", bpkg[6:10])[0]
    m = bpkg[10:10 + n].decode()
    return {k: v for k, v in (l.split("=", 1) for l in m.splitlines()[1:] if "=" in l and not l.startswith("depend"))}


def main():
    a = argparse.ArgumentParser()
    a.add_argument("--cle"); a.add_argument("--graine-test", action="store_true")
    a.add_argument("--sequence", type=int, required=True)
    a.add_argument("-o", required=True)
    a.add_argument("--paquet", nargs="+", action="append", default=[])
    r = a.parse_args()
    k = Ed25519PrivateKey.from_private_bytes(GRAINE_TEST) if r.graine_test else serialization.load_pem_private_key(open(r.cle, "rb").read(), None)
    lignes = []
    for p in r.paquet:
        fichier, url, resume = p[0], p[1], p[2]
        icone = ("-", "-")
        if len(p) >= 5:
            d = open(p[3], "rb").read()
            icone = (p[4], hashlib.sha256(d).hexdigest())
        b = open(fichier, "rb").read()
        c = champs(b)
        lignes.append((c["id"], f"paquet={c['id']}|{c['nom']}|{c['version']}|{c['taille']}|{len(b)}|{hashlib.sha256(b).hexdigest()}|{url}|{icone[0]}|{icone[1]}|{resume}"))
    idx = f"bouchaud-index-v1\nsequence={r.sequence}\n" + "".join(l + "\n" for _, l in sorted(lignes))
    ib = idx.encode()
    open(r.o, "wb").write(b"BIDX1\n" + struct.pack("<I", len(ib)) + ib + k.sign(ib))


main()
