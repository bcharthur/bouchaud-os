#!/usr/bin/env python3
"""Signe une application native (BOUCHAUD_EDITEUR_V1).

  signe_application.py --neuve CLE.pem                 # cree la cle de l'editeur (0600)
  signe_application.py --cle CLE.pem ENTREE.bo SORTIE.bo
  signe_application.py --publique CLE.pem              # ses chiffres, a publier

Bouchaud OS reconnait l'editeur a cette cle : une mise a jour signee de la meme
garde les donnees et les acces, un fichier du meme nom signe d'une autre n'en
recoit aucun. La cle reste HORS du depot. Volee ou perdue, elle se retire avec
une mise a jour du systeme, qui nomme celle qui la remplace : `system/editeurs-retires`.
Format : src/kernel/security/natif.rs, `signature`.
"""
import argparse
import hashlib
import os
import sys
from pathlib import Path

from cryptography.hazmat.primitives import serialization as s
from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey

MAGIE = b"BOUCHAUD-SIGNE1\n"
DOMAINE = b"bouchaud-application-v1\n"
OCTETS = 32 + 64 + len(MAGIE)


def signe(contenu: bytes, cle: Ed25519PrivateKey) -> bytes:
    if contenu.endswith(MAGIE):
        contenu = contenu[:-OCTETS]
    return contenu + publique(cle) + cle.sign(DOMAINE + hashlib.sha512(contenu).digest()) + MAGIE


def publique(cle: Ed25519PrivateKey) -> bytes:
    return cle.public_key().public_bytes(s.Encoding.Raw, s.PublicFormat.Raw)


def neuve(chemin: Path) -> None:
    chemin.parent.mkdir(parents=True, exist_ok=True)
    pem = Ed25519PrivateKey.generate().private_bytes(s.Encoding.PEM, s.PrivateFormat.PKCS8, s.NoEncryption())
    # O_EXCL : une cle existante ne se remplace jamais.
    with os.fdopen(os.open(chemin, os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600), "wb") as f:
        f.write(pem)


def main() -> int:
    a = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    a.add_argument("--neuve", type=Path, metavar="CLE")
    a.add_argument("--cle", type=Path)
    a.add_argument("--publique", type=Path, metavar="CLE")
    a.add_argument("entree", type=Path, nargs="?")
    a.add_argument("sortie", type=Path, nargs="?")
    o = a.parse_args()
    if o.neuve:
        neuve(o.neuve)
        print(f"EDITEUR_CLE_CREEE {o.neuve}")
        return 0
    if not o.publique and not (o.cle and o.entree and o.sortie):
        a.error("--cle CLE ENTREE SORTIE")
    cle = s.load_pem_private_key((o.publique or o.cle).read_bytes(), None)
    if not isinstance(cle, Ed25519PrivateKey):
        sys.exit("APPLICATION_REFUS cle_non_ed25519")
    if o.publique:
        print(publique(cle).hex())
        return 0
    o.sortie.write_bytes(signe(o.entree.read_bytes(), cle))
    o.sortie.chmod(0o755)
    print(f"APPLICATION_SIGNEE sortie={o.sortie}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
