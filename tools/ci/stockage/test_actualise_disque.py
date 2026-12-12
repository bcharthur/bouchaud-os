#!/usr/bin/env python3
"""Remplacement hors ligne du hdb de développement et reprise de /persist."""
import argparse
import hashlib
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tarfile
import tempfile
import unittest
from unittest.mock import patch

from test_barrieres import ROOT, attend, lance

sys.path.insert(0, str(ROOT / "tools/userland"))
import actualise_disque as hdb


def fabrique(image, sonde=b"temoin", grande=False):
    """USTAR creuse. Dans la grande image, l'exécutable suit 1152 Mio."""
    with image.open("xb") as f:
        def ajoute(nom, contenu, taille=None):
            membre = tarfile.TarInfo(nom)
            membre.mode = 0o755
            membre.size = taille or len(contenu)
            f.write(membre.tobuf(format=tarfile.USTAR_FORMAT))
            f.write(contenu)
            f.seek((-len(contenu) + ((membre.size + 511) // 512) * 512), 1)
        if grande:
            for i in range(3):
                ajoute(f"./charge-{i}", bytes([i + 1]), 384 * 1024**2)
        ajoute("./autorun", b"console-async off\n/sonde\n")
        ajoute("./sonde", sonde)
        limite = max(1026 * 512, (f.tell() + 1024 + 10239) // 10240 * 10240)
        f.truncate(limite + 128 * 1024**2)


class TestImage(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.image = Path(tmp.name) / "dev.img"
        self.neuve = Path(tmp.name) / "neuve.img"
        fabrique(self.image)
        fabrique(self.neuve, b"nouvelle version" * 80000)
        with self.image.open("r+b") as f:
            for offset in (0, 512, hdb.ZONE // 2, hdb.ZONE - 16):
                f.seek(offset - hdb.ZONE, 2)
                f.write(b"persist" + bytes([offset % 255]))
        self.etat = self.empreinte()

    def empreinte(self):
        with self.image.open("rb") as f:
            f.seek(-hdb.ZONE, 2)
            return hashlib.file_digest(f, "sha256").hexdigest()

    def test_remplacement(self):
        taille, _, etat = hdb.actualise(self.image, self.neuve)
        self.assertEqual(self.etat, etat)
        self.assertEqual(self.empreinte(), self.etat)
        self.assertEqual(self.neuve.stat().st_size, taille + hdb.ZONE)
        with tarfile.open(self.image) as t:
            self.assertEqual(t.extractfile("./sonde").read(), b"nouvelle version" * 80000)

    def test_coupure_avant_bascule(self):
        for operation in ("fsync", "replace"):
            with self.subTest(operation), patch.object(os, operation, side_effect=OSError):
                with self.assertRaises(OSError):
                    hdb.actualise(self.image, self.neuve)
                self.assertEqual(self.empreinte(), self.etat)
                with tarfile.open(self.image) as t:
                    self.assertEqual(t.extractfile("./sonde").read(), b"temoin")

    def test_troncature(self):
        os.truncate(self.image, self.image.stat().st_size - 512)
        with self.assertRaises(ValueError):
            hdb.actualise(self.image, self.neuve)

    def test_candidate_non_vierge(self):
        with self.neuve.open("r+b") as f:
            f.seek(-1, 2)
            f.write(b"x")
        with self.assertRaises(ValueError):
            hdb.actualise(self.image, self.neuve)

    def test_lien(self):
        lien = self.image.with_suffix(".lien")
        lien.symlink_to(self.image)
        with self.assertRaises(ValueError):
            hdb.actualise(lien, self.neuve)

    def test_archive_sur_persist(self):
        for nom in ("./persist/conf", ".//persist/conf", "././persist/conf", "./../conf"):
            with self.subTest(nom):
                with self.neuve.open("r+b") as f:
                    f.write(tarfile.TarInfo(nom).tobuf(format=tarfile.USTAR_FORMAT))
                with self.assertRaisesRegex(ValueError, "entrée incompatible"):
                    hdb.actualise(self.image, self.neuve)

    def test_verrou(self):
        with hdb.ouvre(self.image, True):
            proc = subprocess.run([sys.executable, hdb.__file__, self.image, self.neuve],
                                  capture_output=True)
            self.assertNotEqual(proc.returncode, 0)
            self.assertIn(b"HDB_ECHEC", proc.stderr)


def reprise(boot, out, accel):
    out.mkdir(parents=True, exist_ok=False)
    noyau = out / "noyau.bin"
    shutil.copyfile(boot, noyau)
    sonde = out / "sonde"
    subprocess.run(["musl-gcc", "-O2", "-Wall", "-Werror", "-static-pie",
                    ROOT / "tools/userland/persist-barrieres-probe.c", "-o", sonde], check=True)
    image = out / "dev.img"
    candidate = out / "candidate.img"
    fabrique(image, sonde.read_bytes())
    fabrique(candidate, sonde.read_bytes(), grande=True)

    def demarre(nom, attendu):
        serie = out / (nom + ".serial")
        serie.touch(exist_ok=False)

        def verdict():
            log = serie.read_bytes()
            if any(s in log for s in (b"KERNEL PANIC", b"BARRIERE_ECHEC", b"panicked at")):
                raise RuntimeError(f"échec invité dans {serie}")
            return attendu + b"\n" in log.replace(b"\r\n", b"\n")

        with lance(["qemu-system-x86_64", "-accel", accel, "-cpu", "host" if accel == "kvm" else "max",
                    "-smp", "2", "-m", "1024", "-display", "none", "-no-reboot",
                    "-serial", f"file:{serie}", "-drive", f"format=raw,file={noyau}",
                    "-drive", f"format=raw,file={image},werror=report,rerror=report"],
                   out / (nom + ".qemu")) as qemu:
            attend(qemu, verdict)
        print(nom, attendu.decode(), flush=True)

    demarre("avant", b"BARRIERE_FSYNC version=0 rc=0 errno=0")
    taille, archive, etat = hdb.actualise(image, candidate)
    print(f"HDB_OK octets_archive={taille} sha256_archive={archive} sha256_persist={etat}", flush=True)
    demarre("apres", b"BARRIERE_FSYNC version=1 rc=0 errno=0")
    if b"BARRIERE_RELUE version=0 octets=8197" not in (out / "apres.serial").read_bytes():
        raise RuntimeError("état initial absent")
    demarre("reprise", b"BARRIERE_RELUE version=1 octets=8197")
    for nom in ("apres", "reprise"):
        log = (out / (nom + ".serial")).read_bytes()
        if b"3 fichiers paresseux, 1179648 Kio non copies" not in log:
            raise RuntimeError(f"les trois étendues de 384 Mio ne sont pas indexées ({nom})")
    print(f"HDB_REPRISE_OK accel={accel}")


if __name__ == "__main__":
    if len(sys.argv) == 1:
        unittest.main()
    else:
        parser = argparse.ArgumentParser(description=__doc__)
        parser.add_argument("bootimage", type=Path)
        parser.add_argument("sortie", type=Path)
        parser.add_argument("--accel", choices=["tcg", "kvm"], default="tcg")
        args = parser.parse_args()
        reprise(args.bootimage, args.sortie, args.accel)
