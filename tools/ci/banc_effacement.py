#!/usr/bin/env python3
"""« Supprimer toutes mes donnees », de la souris jusqu'aux octets du disque
(BOUCHAUD_EFFACEMENT_V1).

  1. un programme laisse des documents sur un NVMe virtuel, dont un supprime ;
  2. les Reglages demandent, la personne annule : rien ne part ;
  3. elle confirme : la machine redemarre ;
  4. QEMU est TUE pendant l'effacement ;
  5. au demarrage suivant, le disque refuse d'ecrire : rien n'est ouvert ;
  6. au suivant, la demande elle-meme est illisible : rien n'est ouvert ;
  7. le demarrage d'apres termine : la machine est comme neuve.

Le juge est EXTERIEUR : les octets des documents sont cherches dans l'image du
disque, avant et apres. Niveau de preuve : QEMU, jamais PHYSICAL.
Sortie : BANC_EFFACEMENT_OK, ou BANC_EFFACEMENT_ECHEC (code 1).
"""
import argparse
import os
import re
import shutil
import subprocess
import sys
import tempfile
import time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from banc_assistant import RACINE, Banc as BancAssistant  # noqa: E402
from banc_bureau_ring3_entrees import FATAL, Moniteur  # noqa: E402
from run_atelier_durable import disque  # noqa: E402

SECRET = b"SECRET-DE-LA-PERSONNE"
# Les boutons de `page_donnees`, dans la fenetre des Reglages (800x540).
DEMANDE, ANNULER, PAS = (722, 439), (722, 439), 51


ACCELERE = ("-enable-kvm", "-cpu", "host") if os.access("/dev/kvm", os.W_OK) and not os.environ.get("BANC_TCG") else ("-accel", "tcg", "-cpu", "max")


class Banc(BancAssistant):
    def construit(self):
        scen = self.sortie / "scen"
        shutil.rmtree(scen, ignore_errors=True)
        (scen / "bin").mkdir(parents=True)
        subprocess.run(["sh", "userland/apps/visuels/construit_reglages.sh", str(scen / "bin/visuels-reglages")], cwd=RACINE, check=True)
        subprocess.run(["musl-gcc", "-O2", "-static-pie", "-fPIE", "-o", str(scen / "bin/temoin-donnees"),
                        str(RACINE / "tools/userland/temoin-donnees.c")], check=True)
        shutil.copytree(RACINE / "assets/visuels/polices", scen / "usr/share/visuels/polices")
        (scen / "garde-vm-vivante").write_text("")
        (scen / "autorun").write_text("export BO_ATELIER_OUVRE=8\nexport BO_AUTOSTART_APP=/bin/temoin-donnees\nexport VISUELS_PAGE=donnees\ndesktop\n")
        self.disque = self.sortie / "disque.img"
        subprocess.run(["./mkdisk.sh", str(scen)], cwd=RACINE / "tools/userland",
                       env=dict(os.environ, IMAGE=str(self.disque)), check=True, stdout=subprocess.DEVNULL)
        self.nvme = self.sortie / "nvme.img"
        self.nvme.unlink(missing_ok=True)
        disque(self.nvme)

    def marques(self) -> list:
        """Les secteurs qui portent la demande, dans l'image."""
        marque, taille = b"BOUCHAUD-EFFACE1", self.nvme.stat().st_size
        with self.nvme.open("rb") as f:
            debut = taille - (300 << 20)
            f.seek(debut)
            octets = f.read()
        return [(debut + i) // 512 for i in range(0, len(octets), 512) if octets.startswith(marque, i)]

    PERIPHERIQUES: tuple = ()

    def demarre(self, refuse="", secteurs=()):
        """`refuse` : ce que le disque rate, `write` ou `read` ; `secteurs` : la seulement."""
        nvme = f"format=raw,if=none,id=n,cache=writeback,file={self.nvme}"
        if refuse:
            regle = self.sortie / "refuse.conf"
            regle.write_text("".join(f'[inject-error]\nevent = "none"\niotype = "{refuse}"\nerrno = "5"\nonce = "off"\n{ou}'
                                     for ou in [f'sector = "{s}"\n' for s in secteurs] or [""]))
            nvme = ("driver=raw,if=none,id=n,cache=writeback,werror=report,rerror=report,file.driver=blkdebug,"
                    f"file.config={regle},file.image.driver=file,file.image.filename={self.nvme}")
        self.tour = getattr(self, "tour", 0) + 1
        self.log = self.sortie / f"serie-{self.tour}.log"
        self.socket = tempfile.mktemp(prefix="bo-eff-", suffix=".sock")
        self.qemu = subprocess.Popen(
            ["qemu-system-x86_64", *ACCELERE, "-smp", str(self.o.smp), "-m", "3072", "-nic", "none",
             "-drive", f"format=raw,snapshot=on,file={self.o.boot}", "-drive", f"format=raw,snapshot=on,file={self.disque}",
             "-drive", nvme, "-device", "nvme,drive=n,serial=EFFACE", *self.PERIPHERIQUES,
             "-display", "none", "-no-reboot", "-monitor", f"unix:{self.socket},server,nowait", "-serial", f"file:{self.log}"],
            stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        self.mon = Moniteur(self.socket)

    def secrets(self) -> int:
        """Combien de fois le document est dans l'image, trous sautes."""
        n, taille = 0, self.nvme.stat().st_size
        with self.nvme.open("rb") as f:
            ou = 0
            while ou < taille:
                try:
                    debut = os.lseek(f.fileno(), ou, os.SEEK_DATA)
                except OSError:
                    break
                ou = os.lseek(f.fileno(), debut, os.SEEK_HOLE)
                f.seek(debut)
                while f.tell() < ou:
                    n += f.read(min(1 << 24, ou - f.tell())).count(SECRET)
        return n

    def joue(self):
        m = self.attend(r"TEMOIN_(ECRIT|RESTE) (\d)", self.o.attente_boot)
        self.exige(self.attend(r"TEMOIN_ECRIT 1", 60) is not None, "une personne a laisse des documents")
        self.exige(self.attend(r"FENETRE_GEOMETRIE .*titre=R\S+glages", 60) is not None, "les Reglages s'ouvrent")
        time.sleep(3)
        self.exige(self.secrets() > 1000, "ses documents sont dans l'image du disque")
        self.capture("01-page")
        g = re.findall(r"FENETRE_GEOMETRIE x=(-?\d+) y=(-?\d+) w=\d+ h=\d+ .*titre=R\S+glages", self.texte())[-1]
        ox, oy = int(g[0]), int(g[1])
        demande, x, y = (ox + DEMANDE[0], oy + DEMANDE[1]), ox + ANNULER[0], oy + ANNULER[1]
        self.clique(*demande)
        time.sleep(1)
        self.capture("02-confirmation")
        self.clique(x, y)
        time.sleep(1)
        self.capture("03-annule")
        self.exige("BOUCHAUD_EFFACEMENT" not in self.texte(), "annuler n'efface rien")
        self.clique(*demande)
        time.sleep(1)
        self.clique(x, y + PAS)
        self.exige(self.attend(r"BOUCHAUD_EFFACEMENT demande=1", 15) is not None, "confirmer est entendu")
        for _ in range(300):
            if self.qemu.poll() is not None:
                break
            time.sleep(0.2)
        self.exige(self.qemu.poll() is not None, "la machine redemarre")
        self.exige("Sauvegarde incomplete" not in self.texte() and not FATAL.search(self.texte()), "sans erreur")
        self.arrete()

        self.demarre()
        self.exige(self.attend(r"BOUCHAUD_EFFACEMENT debut", self.o.attente_boot) is not None, "l'effacement commence avant tout montage")
        self.qemu.kill()
        self.qemu.wait()
        self.exige("BOUCHAUD_EFFACEMENT fin" not in self.texte() and "TEMOIN_RESTE" not in self.texte(), "coupee en plein effacement")
        self.arrete()

        self.demarre(refuse="write")
        self.exige(self.attend(r"BOUCHAUD_EFFACEMENT fin=0", self.o.attente_boot) is not None, "un disque qui refuse d'ecrire est dit")
        self.exige(self.attend(r"PERSIST_MONTAGE etat=echec raison=effacement_incomplet", 30) is not None, "la suppression reste due")
        time.sleep(10)
        self.exige("ATELIER_MONTE" not in self.texte() and not FATAL.search(self.texte()), "et rien de la personne n'est ouvert")
        self.qemu.kill()
        self.qemu.wait()
        self.arrete()

        marques = self.marques()
        self.exige(len(marques) == 2, f"la demande est sur deux secteurs ({len(marques)})")
        self.demarre(refuse="read", secteurs=marques)
        self.exige(self.attend(r"PERSIST_MONTAGE etat=echec", self.o.attente_boot) is not None, "une demande illisible n'est pas une absence de demande")
        time.sleep(10)
        self.exige("ATELIER_MONTE" not in self.texte() and not FATAL.search(self.texte()), "et rien de la personne n'est ouvert")
        self.qemu.kill()
        self.qemu.wait()
        self.arrete()

        self.demarre()
        m = self.attend(r"BOUCHAUD_EFFACEMENT fin=1 octets=(\d+) ms=(\d+)", self.o.attente_boot + 120)
        self.exige(m is not None, f"le demarrage suivant termine ({m and m.group(0)})")
        self.exige(self.attend(r"BOUCHAUD_PERSIST_MONTAGE etat=neuf", 30) is not None, "la machine est comme neuve")
        self.exige(self.attend(r"BOUCHAUD_PERSIST_DEMARRAGES n=1 ", 30) is not None, "et se remet a compter")
        m = self.attend(r"TEMOIN_RESTE (\d)", 60)
        self.exige(m is not None and m.group(1) == "0", "aucun document ne revient")
        self.qemu.kill()
        self.qemu.wait()
        self.exige(not FATAL.search(self.texte()), "aucune panique noyau")

    def bilan(self) -> int:
        print(f"BANC_EFFACEMENT controles_ok={self.oks} echecs={len(self.echecs)}")
        print("BANC_EFFACEMENT_ECHEC " + " | ".join(self.echecs) if self.echecs else "BANC_EFFACEMENT_OK")
        return bool(self.echecs)


def main() -> int:
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("--boot", required=True)
    p.add_argument("--sortie", required=True)
    p.add_argument("--smp", type=int, default=4)
    p.add_argument("--attente-boot", type=int, default=120)
    o = p.parse_args()
    b = Banc(o)
    b.construit()
    b.demarre()
    try:
        b.joue()
    finally:
        b.arrete()
    return b.bilan()


if __name__ == "__main__":
    sys.exit(main())
