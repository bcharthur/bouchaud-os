#!/usr/bin/env python3
"""Remplace hors ligne l'archive applicative d'une image hdb de mkdisk.sh.

L'image candidate doit venir d'une source de confiance. La vérification du
format et la relecture des deux régions ne prouvent pas son authenticité.
"""
import argparse
import fcntl
import hashlib
import os
from pathlib import Path
import stat
import tarfile
import tempfile

SECTEUR = 512
ZONE = 262144 * SECTEUR
MAX_ARCHIVE = 2048 * 1024**2
PLANCHER = 1026 * SECTEUR
RECORD = 20 * SECTEUR


def ouvre(path, cible):
    # Refus avant ouverture (périphérique, tube) et après (substitution).
    info = path.lstat()
    if not stat.S_ISREG(info.st_mode) or info.st_nlink != 1:
        raise ValueError(f"{path} doit être un fichier ordinaire sans lien")
    mode = os.O_RDWR if cible else os.O_RDONLY
    fichier = os.fdopen(os.open(path, mode | os.O_NOFOLLOW | os.O_NONBLOCK),
                        "r+b" if cible else "rb")
    try:
        if not os.path.samestat(info, os.fstat(fichier.fileno())):
            raise ValueError(f"{path} remplacé pendant l'ouverture")
        # Verrou POSIX sur toute l'image, y compris les octets réservés par QEMU.
        fcntl.lockf(fichier, (fcntl.LOCK_EX if cible else fcntl.LOCK_SH) | fcntl.LOCK_NB)
        return fichier
    except BaseException:
        fichier.close()
        raise


def taille_archive(fichier):
    """Retrouve la fin du tar sans jamais empiéter sur les demi-zones A/B."""
    limite = os.fstat(fichier.fileno()).st_size - ZONE
    if not PLANCHER <= limite <= MAX_ARCHIVE or limite % SECTEUR:
        raise ValueError("taille hdb incompatible")
    fichiers = set()
    fichier.seek(0)
    while fichier.tell() + 2 * SECTEUR <= limite:
        debut = fichier.tell()
        bloc = fichier.read(SECTEUR)
        if bloc == bytes(SECTEUR):
            fin = ((debut + 2 * SECTEUR + RECORD - 1) // RECORD) * RECORD
            if (not fichiers or limite != max(fin, PLANCHER)
                    or fichier.read(limite - fichier.tell()) != bytes(limite - debut - SECTEUR)):
                raise ValueError("fin USTAR incompatible avec mkdisk.sh")
            return limite
        if bloc[257:263] != b"ustar\0" or bloc[124] & 128:
            raise ValueError("en-tête USTAR attendu")
        entree = tarfile.TarInfo.frombuf(bloc, "utf-8", "strict")
        nom = entree.name.removeprefix("./")
        if entree.isdir() and nom == ".":
            nom = ""
        if (entree.type not in (b"0", b"\0", b"1", b"5") or entree.size < 0
                or (not nom and not entree.isdir())
                or (nom and any(c in ("", ".", "..") for c in nom.split("/")))
                or nom.split("/")[0] == "persist"):
            raise ValueError(f"entrée incompatible : {nom!r}")
        if entree.islnk() and entree.linkname.removeprefix("./") not in fichiers:
            raise ValueError(f"cible de lien absente : {nom!r}")
        if not entree.isdir():
            fichiers.add(nom)
        fichier.seek(((entree.size + SECTEUR - 1) // SECTEUR) * SECTEUR, os.SEEK_CUR)
    raise ValueError("archive tronquée ou chevauchement avec /persist")


def transfere(source, taille, sortie=None, vierge=False):
    """Hash borné en mémoire, avec copie éventuelle dans un fichier neuf."""
    somme = hashlib.sha256()
    zeros = bytes(1024**2)
    while taille:
        bloc = source.read(min(taille, len(zeros)))
        if not bloc:
            raise ValueError("image tronquée en cours de lecture")
        somme.update(bloc)
        if bloc == zeros[:len(bloc)]:
            if sortie:
                sortie.seek(len(bloc), os.SEEK_CUR)
        elif vierge:
            raise ValueError("la candidate porte déjà des données persistantes")
        elif sortie:
            sortie.write(bloc)
        taille -= len(bloc)
    return somme.hexdigest()


def actualise(image, candidate):
    if image.samefile(candidate):
        raise ValueError("deux images distinctes requises")
    with ouvre(image, True) as ancienne, ouvre(candidate, False) as neuve:
        base = taille_archive(ancienne)
        taille = taille_archive(neuve)
        transfere(neuve, ZONE, vierge=True)
        neuve.seek(0)
        ancienne.seek(base)
        # Même répertoire pour garantir une bascule atomique par rename.
        with tempfile.TemporaryDirectory(dir=image.parent, prefix=".hdb-") as tmp:
            chemin = Path(tmp) / "disque.img"
            with chemin.open("x+b") as sortie:
                os.fchmod(sortie.fileno(), 0o600)
                archive = transfere(neuve, taille, sortie)
                etat = transfere(ancienne, ZONE, sortie)
                sortie.truncate(taille + ZONE)
                sortie.flush()
                os.fsync(sortie.fileno())
                sortie.seek(0)
                if transfere(sortie, taille) != archive or transfere(sortie, ZONE) != etat:
                    raise ValueError("échec de relecture de l'image assemblée")
                if not os.path.samestat(image.lstat(), os.fstat(ancienne.fileno())):
                    raise ValueError("image remplacée pendant l'assemblage")
                os.replace(chemin, image)
            dossier = os.open(image.parent, os.O_RDONLY | os.O_DIRECTORY)
            try:
                os.fsync(dossier)
            finally:
                os.close(dossier)
    return taille, archive, etat


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("image", type=Path, help="image hdb à actualiser, VM arrêtée")
    parser.add_argument("candidate", type=Path, help="image mkdisk.sh neuve, lue seulement")
    args = parser.parse_args()
    try:
        n, a, p = actualise(args.image, args.candidate)
    except (OSError, ValueError, tarfile.TarError) as erreur:
        parser.exit(1, f"HDB_ECHEC {erreur}\n")
    print(f"HDB_OK octets_archive={n} sha256_archive={a} sha256_persist={p}")
