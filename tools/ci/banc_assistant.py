#!/usr/bin/env python3
"""L'Assistant de bout en bout dans le vrai bureau (BOUCHAUD_ASSISTANT_V1).

La fenetre s'ouvre sans modele ; un clic l'installe depuis son adresse reelle
(1,3 Go par la pile TCP et TLS du depot, empreinte verifiee) ; le moteur se
reveille ; une question recoit une reponse en francais ; une question sur la
machine recoit son releve ; « Arreter » arrete.

A la main : il faut Internet, KVM, 8 Go libres et le moteur construit
(`userland/apps/assistant/construit.sh DOSSIER`).
Niveau de preuve : QEMU/KVM, jamais PHYSICAL. Sortie : BANC_ASSISTANT_OK.
"""
from __future__ import annotations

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
from banc_bureau_ring3_entrees import FATAL, Moniteur  # noqa: E402
from banc_bureau_utilisable import Banc as BancUtilisable  # noqa: E402

RACINE = Path(__file__).resolve().parents[2]
APP = RACINE / "userland/apps/assistant"


class Banc(BancUtilisable):
    def construit(self):
        scen = self.sortie / "scen"
        for d in ("bin", "usr/share/assistant", "home/atelier"):
            (scen / d).mkdir(parents=True, exist_ok=True)
        subprocess.run(["musl-gcc", "-O2", "-static-pie", "-fPIE", "-I", str(RACINE / "userland/libs/police"),
                        "-I", str(RACINE / "userland/libs/mesures"), "-o", str(scen / "bin/assistant-gui"),
                        str(APP / "assistant-gui.c")], check=True)
        subprocess.run(["musl-gcc", "-O2", "-static-pie", "-fPIE", "-I", str(RACINE / "userland/libs/police"),
                        "-I", str(RACINE / "userland/libs/mesures"), "-o", str(scen / "bin/permissions-gui"),
                        str(RACINE / "userland/apps/permissions/permissions-gui.c")], check=True)
        shutil.copy(Path(self.o.moteur) / "assistant-moteur", scen / "bin/assistant-moteur")
        subprocess.run([str(RACINE / "tools/release/build_bo_ota.sh"), str(scen / "bin/bo-ota")], check=True, stdout=subprocess.DEVNULL)
        for f in ("assistant.liste", "consigne.txt", "fiches.txt"):
            shutil.copy(APP / f, scen / "usr/share/assistant" / f)
        (scen / "garde-vm-vivante").write_text("")
        (scen / "autorun").write_text("export BO_ATELIER_OUVRE=18\ndesktop\n")
        self.disque = self.sortie / "disque.img"
        subprocess.run(["./mkdisk.sh", str(scen)], cwd=RACINE / "tools/userland",
                       env=dict(os.environ, IMAGE=str(self.disque)), check=True, stdout=subprocess.DEVNULL)

    def demarre(self):
        self.socket = tempfile.mktemp(prefix="bo-assist-", suffix=".sock")
        self.qemu = subprocess.Popen(
            ["qemu-system-x86_64", "-enable-kvm", "-cpu", "host", "-drive", f"format=raw,file={self.o.boot}",
             "-drive", f"format=raw,file={self.disque}", "-m", "7168", "-smp", str(self.o.smp),
             "-netdev", "user,id=r", "-device", "e1000,netdev=r", "-display", "none", "-no-reboot",
             "-monitor", f"unix:{self.socket},server,nowait", "-serial", f"file:{self.log}"],
            stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        self.mon = Moniteur(self.socket)

    def reponse(self, delai: float, depuis: int) -> int:
        m = self.attend(r"ASSISTANT_REPONSE octets=(\d+)", delai, depuis)
        return int(m.group(1)) if m else -1

    def joue(self):
        g = self.attend(r"FENETRE_GEOMETRIE x=(-?\d+) y=(-?\d+) w=(\d+) h=(\d+) .*titre=Assistant", self.o.attente_boot)
        self.exige(g is not None, "la fenetre s'ouvre")
        if not g:
            return
        x, y, w, h = map(int, g.groups())
        ox, oy, l, ht = x + 1, y + 33, w - 2, h - 34
        time.sleep(2)
        self.capture("01-accueil")
        debut = time.monotonic()
        self.clique(ox + l // 2, oy + ht // 2 - 130 + 148)
        self.exige(self.attend(r"ASSISTANT_TELECHARGE", 10) is not None, "« Installer » lance le telechargement")
        time.sleep(20)
        self.capture("02-telechargement")
        fini = self.attend(r"ASSISTANT_RECUPERE_OK|ASSISTANT_PANNE.*", self.o.attente_modele)
        self.exige(fini is not None and "OK" in fini.group(0), f"le modele arrive et son empreinte est la bonne ({time.monotonic() - debut:.0f} s)")
        self.exige(self.attend(r"ASSISTANT_PRET", 90) is not None, "le moteur se reveille")
        time.sleep(1)
        self.capture("03-pret")
        for i, (nom, minimum) in enumerate((("04-chauffe", 0), ("05-mail", 40), ("06-permissions", 0))):
            depuis = self.taille()
            if i:
                self.clique(ox + l - 100, oy + 26)
                time.sleep(0.8)
            self.clique(ox + l // 2, oy + 56 + 40 + 48 + 19 + 48 * i)
            if not minimum:
                # Une fiche verifiee repond : le modele n'est pas consulte.
                mesure = int(i == 0)
                self.exige(self.attend(rf"ASSISTANT_FICHE octets=\d+ seule=0 mesure={mesure}", 5, depuis) is not None,
                           "les mesures de la machine repondent" if mesure else "la fiche des permissions repond seule")
                time.sleep(1)
                self.exige("ASSISTANT_QUESTION" not in self.texte()[depuis:], "le modele n'a rien dit")
                self.capture(nom)
                continue
            m = self.attend(r"ASSISTANT_QUESTION octets=\d+ machine=(\d) fiches=(\d) jointe=(\d)", 10, depuis)
            attendu = ("0", "0", "0")  # le releve d'avant ne suit pas dans le mail
            self.exige(m is not None and m.groups() == attendu, f"question {i + 1} envoyee ({m and m.groups()})")
            debut = time.monotonic()
            n = self.reponse(120, depuis)
            self.exige(n >= minimum, f"reponse {i + 1} : {n} octets en {time.monotonic() - debut:.1f} s")
            time.sleep(0.8)
            self.capture(nom)
        # La derniere reponse parle de Permissions : le bouton l'ouvre, et rien
        # d'autre ne s'ouvre sans clic.
        self.exige(not re.search(r"BOUCHAUD_APP_LAUNCH chemin=/bin/permissions-gui", self.texte()), "rien ne s'est ouvert tout seul")
        gestes = {n.strip(): (int(a), int(b)) for a, b, n in re.findall(r"ASSISTANT_GESTE x=(\d+) y=(\d+) nom=(.+)", self.texte()[depuis:])}
        self.exige("Copier" in gestes and "Ouvrir Permissions" in gestes, f"les gestes proposes : {sorted(gestes)}")
        if "Copier" in gestes:
            self.clique(ox + gestes["Copier"][0], oy + gestes["Copier"][1])
            time.sleep(0.5)
            self.capture("07-copie")
        if "Demander au modèle" in gestes:
            avant = self.taille()
            self.clique(ox + gestes["Demander au modèle"][0], oy + gestes["Demander au modèle"][1])
            self.exige(self.reponse(120, avant) >= 40, "« Demander au modèle » le fait repondre")
            time.sleep(1)
            self.capture("08-modele")
            gestes = {n.strip(): (int(a), int(b)) for a, b, n in re.findall(r"ASSISTANT_GESTE x=(\d+) y=(\d+) nom=(.+)", self.texte()[avant:])}
        else:
            self.exige(False, "« Demander au modèle » manque")
        if "Ouvrir Permissions" in gestes:
            avant = self.taille()
            self.clique(ox + gestes["Ouvrir Permissions"][0], oy + gestes["Ouvrir Permissions"][1])
            self.exige(self.attend(r"BOUCHAUD_ASSISTANT_OUVRE acceptee=1", 10, avant) is not None, "le bureau accepte la demande")
            self.exige(self.attend(r"BOUCHAUD_APP_LAUNCH chemin=/bin/permissions-gui", 10, avant) is not None, "Permissions s'ouvre")
            time.sleep(2)
            self.capture("09-ouvert")
        self.exige(not re.search(r"ASSISTANT_PANNE", self.texte()), "aucune panne du moteur")
        self.exige(not FATAL.search(self.texte()), "aucune panique noyau")

    def bilan(self) -> int:
        print(f"BANC_ASSISTANT controles_ok={self.oks} echecs={len(self.echecs)}")
        print("BANC_ASSISTANT_ECHEC " + " | ".join(self.echecs) if self.echecs else "BANC_ASSISTANT_OK")
        return bool(self.echecs)


def main() -> int:
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("--boot", required=True)
    p.add_argument("--sortie", required=True)
    p.add_argument("--moteur", required=True)
    p.add_argument("--smp", type=int, default=6)
    p.add_argument("--attente-boot", type=int, default=120)
    p.add_argument("--attente-modele", type=int, default=1500)
    banc = Banc(p.parse_args())
    try:
        banc.construit()
        banc.demarre()
        banc.joue()
    except Exception as exc:  # noqa: BLE001
        banc.echecs.append(f"exception {exc!r}")
    finally:
        banc.arrete()
    return banc.bilan()


if __name__ == "__main__":
    sys.exit(main())
