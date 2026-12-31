#!/usr/bin/env python3
"""Sauvegarder ses documents sur une cle USB, depuis Fichiers (BOUCHAUD_SAUVEGARDE_V1).

Dans le vrai bureau : une cle FAT32 du commerce est branchee, ouverte, et le
bouton « Sauvegarder Documents et Images » est clique quatre fois.

  1. tout est copie, au contenu exact ;
  2. sans changement, rien n'est recopie ;
  3. un fichier change, un autre est efface : la cle recoit la nouvelle version,
     garde l'ancienne et garde le fichier efface ;
  4. plus que la cle ne peut contenir : refuse, et la cle n'a pas change.

Le juge est EXTERIEUR (`fsck.fat`, `mtype`, `mdir` sur l'image). Niveau de
preuve : QEMU, jamais PHYSICAL. Sortie : BANC_SAUVEGARDE_OK, ou _ECHEC (code 1).
"""
from __future__ import annotations

import os
import re
import shutil
import subprocess
import sys
import time

import banc_usb_bureau as usb

D = "::/Sauvegarde Bouchaud"


class Banc(usb.Banc):
    def construit(self):
        super().construit()
        scen = self.sortie / "scen"
        subprocess.run(["musl-gcc", "-O2", "-static-pie", "-fPIE", "-o", str(scen / "bin/temoin-sauvegarde"),
                        str(usb.RACINE / "tools/userland/temoin-sauvegarde.c")], check=True)
        (scen / "autorun").write_text("lsusb\nexport BO_ATELIER_OUVRE=15\nexport BO_AUTOSTART_APP=/bin/temoin-sauvegarde\ndesktop\n")
        # Il reste 32 Mio sur la cle : le 4e clic demande plus.
        plein = self.sortie / "plein.bin"
        plein.write_bytes(b"p" * (220 << 20))
        subprocess.run(["mcopy", "-i", str(self.cle), str(plein), "::/deja-la.bin"], check=True)
        plein.unlink()
        subprocess.run(["./mkdisk.sh", str(scen)], cwd=usb.RACINE / "tools/userland",
                       env=dict(os.environ, IMAGE=str(self.disque)), check=True, stdout=subprocess.DEVNULL)

    def lu(self, chemin: str) -> bytes:
        code, contenu = self.outil("mtype", "-i", str(self.cle), f"{D}/{chemin}")
        return contenu if code == 0 else b"ABSENT"

    def liste(self) -> list[str]:
        _, l = self.outil("mdir", "-i", str(self.cle), "-b", "-/", D)
        return sorted(x for x in l.decode(errors="replace").split("\n") if x)

    def sauvegarde(self, nom: str):
        """Clique le bouton et attend que la cle se taise."""
        self.clique(*self.bouton_sauve)
        avant, calme = -1, 0
        for _ in range(120):
            time.sleep(1)
            n = len(re.findall(r"BOUCHAUD_CLE_ECRITE ", self.texte()))
            calme = calme + 1 if n == avant else 0
            avant = n
            if calme >= 5:
                break
        self.capture(nom)

    def joue(self):
        pret = self.attend(r"USB_RELEVE ports=([1-9]\d*) appareils=0 cles=0", self.o.attente_boot)
        g = self.attend(r"FENETRE_GEOMETRIE x=(-?\d+) y=(-?\d+) w=\d+ h=\d+ .*titre=P\S+ USB", 10)
        m = self.attend(r"SAUVE_PRETE (-?\d+) (\S+)", 60)
        self.exige(bool(pret and g and m and m.group(1) == "0"), f"les documents sont la ({m and m.group(2)})")
        if not (pret and g and m):
            return
        self.ox, self.oy = int(g.group(1)) + 1, int(g.group(2)) + 33
        self.branche(self.cle)
        self.exige(self.attend(r"BOUCHAUD_CLE_MONTEE .*lecture_seule=0", 25) is not None, "la cle est montee")
        avant = self.taille()
        self.bouton("ouvrir")
        g = self.attend(r"FENETRE_GEOMETRIE x=(-?\d+) y=(-?\d+) w=(\d+) h=(\d+) .*titre=(Fichiers|Explorateur)", 20, avant)
        self.exige(g is not None, "Fichiers s'ouvre sur la cle")
        if not g:
            return
        x, y, l, h = (int(v) for v in g.groups()[:4])
        self.bouton_sauve = (x + l - 120, y + h - 14)
        time.sleep(3)

        self.sauvegarde("01-premiere")
        gros = b"".join(bytes([i & 0xFF]) * 4096 for i in range(20 * 256))
        self.exige((self.lu("Documents/lettre.txt"), self.lu("Documents/Projet/plan.txt"), self.lu("Images/photo.txt"))
                   == (b"un\n", b"plan\n", b"photo\n"), "les documents et les images sont sur la cle")
        self.exige(self.lu("Images/gros.bin") == gros, "un fichier de 20 Mio y est au contenu exact")
        self.exige(not any("partiel" in n for n in self.liste()), "aucun nom provisoire n'y reste")

        self.exige(self.attend(r"SAUVE_CHANGEE 0", 30) is not None, "la personne change un fichier et en efface un")
        self.sauvegarde("02-suite")
        noms = self.liste()
        self.exige(self.lu("Documents/lettre.txt") == b"deux, plus long\n", "la nouvelle version est sur la cle")
        anciennes = [n for n in noms if "Rempla" in n and n.endswith("lettre.txt")]
        self.exige(len(anciennes) == 1 and self.outil("mtype", "-i", str(self.cle), anciennes[0])[1] == b"un\n", "l'ancienne y est gardee")
        self.exige(self.lu("Images/photo.txt") == b"photo\n", "le fichier efface ici y est encore")
        self.exige(not any("bouchaud-ancien" in n for n in noms), "aucun nom d'attente n'y reste")

        self.exige(self.attend(r"SAUVE_ENORME 0", 30) is not None, "la personne ajoute 20 Mio, plus que la cle")
        avant = self.liste()
        self.sauvegarde("03-trop-gros")
        self.exige(self.liste() == avant and self.lu("Documents/lettre.txt") == b"deux, plus long\n", "refuse avant d'ecrire : la cle n'a pas change")

        avant = self.taille()
        self.retire()
        self.exige(self.attend(r"BOUCHAUD_CLE_RETIREE numero=\d+ ejectee=0 perdu=0", 15, avant) is not None, "retiree : rien n'attendait")
        time.sleep(1)
        with (self.sortie / "copie.img").open("wb") as f, self.cle.open("rb") as c:
            shutil.copyfileobj(c, f)
        code, sortie = self.outil("fsck.fat", "-n", str(self.sortie / "copie.img"))
        self.exige(code == 0, f"fsck.fat : la cle est saine {'' if code == 0 else sortie.decode(errors='replace')[-300:]}")
        self.exige(not usb.FATAL.search(self.texte()), "aucune panique noyau")

    def bilan(self) -> int:
        print(f"BANC_SAUVEGARDE controles_ok={self.oks} echecs={len(self.echecs)}")
        print("BANC_SAUVEGARDE_ECHEC " + " | ".join(self.echecs) if self.echecs else "BANC_SAUVEGARDE_OK")
        return bool(self.echecs)


if __name__ == "__main__":
    usb.Banc = Banc
    sys.exit(usb.main(sys.argv[1:]))
