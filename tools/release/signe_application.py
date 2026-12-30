#!/usr/bin/env python3
"""Signe une application native (BOUCHAUD_EDITEUR_V1).

  signe_application.py --neuve CLE.pem                 # cree les cles de l'editeur (0600)
  signe_application.py --cle CLE.pem ENTREE.bo SORTIE.bo
  signe_application.py --publique CLE.pem              # ses chiffres, a publier

Bouchaud OS reconnait l'editeur a cette cle : une mise a jour signee de la meme
garde les donnees et les acces, un fichier du meme nom signe d'une autre n'en
recoit aucun. La cle reste HORS du depot. Volee ou perdue, elle se retire avec
une mise a jour du systeme, qui nomme celle qui la remplace : `system/editeurs-retires`.

BOUCHAUD_EDITEUR_PQ_V1 : a cote de CLE.pem (Ed25519), CLE.pq.pem (ML-DSA-65)
resiste a un ordinateur quantique ; presente, elle signe aussi, et le systeme
exige alors les deux pour toujours. `--neuve` la cree si OpenSSL sait (>= 3.5).
Format : system/update-core/src/editeur.rs.
"""
import argparse
import hashlib
import os
import subprocess
import sys
from pathlib import Path

from cryptography.hazmat.primitives import serialization as s
from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey

sys.path.insert(0, str(Path(__file__).resolve().parent))
from fabrique_release import openssl_sait_mldsa, publique_pq_de, signe_pq  # noqa: E402

MAGIE = b"BOUCHAUD-SIGNE1\n"
MAGIE_PQ = b"BOUCHAUD-SIGNE2\n"
DOMAINE = b"bouchaud-application-v1\n"
DOMAINE_PQ = b"bouchaud-application-v2\n"
OCTETS = {MAGIE: 32 + 64 + 16, MAGIE_PQ: 32 + 64 + 1952 + 3309 + 16}


def signe(contenu: bytes, cle: Ed25519PrivateKey, pq: Path | None = None) -> bytes:
    contenu = contenu[:-OCTETS.get(contenu[-16:], 0) or None]
    empreinte = hashlib.sha512(contenu).digest()
    if not pq:
        return contenu + publique(cle) + cle.sign(DOMAINE + empreinte) + MAGIE
    seconde = publique_pq_de(pq)
    message = DOMAINE_PQ + hashlib.sha512(empreinte + publique(cle) + seconde).digest()
    return contenu + publique(cle) + cle.sign(message) + seconde + signe_pq(pq, message, "bouchaud-application") + MAGIE_PQ


def cle_pq(cle: Path) -> Path:
    return cle.with_suffix(".pq.pem")


def neuve_pq(chemin: Path) -> None:
    ancien = os.umask(0o077)
    try:
        subprocess.run(["openssl", "genpkey", "-algorithm", "ML-DSA-65", "-out", str(chemin)], check=True, capture_output=True)
    finally:
        os.umask(ancien)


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
        double = openssl_sait_mldsa() and not cle_pq(o.neuve).exists()
        if double:
            neuve_pq(cle_pq(o.neuve))
        print(f"EDITEUR_CLE_CREEE {o.neuve}" + (f" {cle_pq(o.neuve)}" if double else " (sans cle post-quantique : OpenSSL >= 3.5 requis)"))
        return 0
    if not o.publique and not (o.cle and o.entree and o.sortie):
        a.error("--cle CLE ENTREE SORTIE")
    cle = s.load_pem_private_key((o.publique or o.cle).read_bytes(), None)
    if not isinstance(cle, Ed25519PrivateKey):
        sys.exit("APPLICATION_REFUS cle_non_ed25519")
    if o.publique:
        print(publique(cle).hex())
        return 0
    o.sortie.write_bytes(signe(o.entree.read_bytes(), cle, cle_pq(o.cle) if cle_pq(o.cle).exists() else None))
    o.sortie.chmod(0o755)
    print(f"APPLICATION_SIGNEE sortie={o.sortie}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
