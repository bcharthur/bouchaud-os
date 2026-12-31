#!/usr/bin/env python3
"""Un portable dans le vrai bureau : batterie, chargeur, capot, bouton (BOUCHAUD_PORTABLE_V1).

  tools/ci/banc_portable.py --boot BOOT --sortie DOSSIER

`fixtures/portable.aml` decrit un portable au systeme ; ses mesures sont dans un
fichier que ce banc change pendant la partie. Niveau de preuve : QEMU (KVM). Le
controleur embarque et le pave tactile ne sont eprouves qu'en HOST : ici, le
pave est annonce et son controleur ne repond pas.
"""
import argparse
import os
import shutil
import struct
import subprocess
import sys
import time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from banc_bureau_ring3_entrees import FATAL  # noqa: E402
from banc_personnalisation import RACINE, Banc as BancPerso  # noqa: E402

TABLE = Path(__file__).resolve().parent / "fixtures/portable.aml"


class Banc(BancPerso):
    def construit(self):
        super().construit()
        if self.o.smooth:
            scen = self.sortie / "scen"
            shutil.copy(self.o.smooth, scen / "bin/smooth")
            subprocess.run(["./mkdisk.sh", str(scen)], cwd=RACINE / "tools/userland",
                           env=dict(os.environ, IMAGE=str(self.disque)), check=True, stdout=subprocess.DEVNULL)
        self.mesures = self.sortie / "mesures.bin"
        self.mesures.write_bytes(bytes(1 << 20))
        self.dit(etat=1, debit=10000, reste=39000, secteur=0, capot=1, loge=1)
        self.materiel = ["-acpitable", f"file={TABLE}", "-object", f"memory-backend-file,id=mes,size=1M,share=on,mem-path={self.mesures}",
                         "-device", "ivshmem-plain,memdev=mes,addr=0x10"]

    def dit(self, **quoi):
        """Ce que la machine mesure a partir de maintenant."""
        self.valeurs = {**getattr(self, "valeurs", {}), **quoi}
        v = self.valeurs
        # Sur place : la memoire de la carte EST ce fichier.
        with open(self.mesures, "r+b") as f:
            f.write(struct.pack("<7I", v["etat"], v["debit"], v["reste"], 11400, v["secteur"], v["capot"], v["loge"]))

    def voit(self, motif: str, quoi: str, depuis: int = 0, delai: int = 14):
        m = self.attend(motif, delai, depuis)
        self.exige(m is not None, quoi)
        return m

    def joue(self):
        self.voit(r"BOUCHAUD_PORTABLE etat=pret batteries=1 chargeurs=1 capot=1", "les tables sont lues, les trois organes trouves", delai=60)
        self.voit(r"BOUCHAUD_BATTERIE pourcent=78 charge=0 secteur=0 minutes=234", "78 %, sur batterie, 3 h 54 devant elle")
        self.voit(r"BOUCHAUD_PAVE appareil=\S+TPD0 prise=Some\(Prise \{ base: [1-9a-f]\w*8000, adresse: 15, vitesse: 61a80, registre: 20", "le pave tactile est trouve, et son bus")
        self.voit(r"(BOUCHAUD_PAVE etat=refuse raison=Inconnu[\s\S]*){3}", "rien ne repond a cette adresse : il y renonce")
        time.sleep(3)
        self.capture("01-sur-batterie")

        depuis = self.taille()
        self.dit(etat=2, debit=20000, secteur=1)
        self.voit(r"BOUCHAUD_BATTERIE pourcent=78 charge=1 secteur=1 minutes=33", "le chargeur branche se voit", depuis)
        time.sleep(2)
        self.capture("02-en-charge")

        depuis = self.taille()
        self.dit(etat=1, debit=10000, reste=7500, secteur=0)
        self.voit(r'BOUCHAUD_NOTIFICATION titre="Batterie faible" detail="15 % restants, 45 min', "15 % : une alerte", depuis)
        time.sleep(1)
        self.capture("03-faible")
        self.dit(reste=7000)
        self.voit(r"BOUCHAUD_BATTERIE pourcent=14 ", "elle descend encore", depuis)
        self.exige(self.texte()[depuis:].count("BOUCHAUD_NOTIFICATION titre=\"Batterie") == 1, "sans repeter l'alerte")
        self.dit(reste=2000)
        self.voit(r'BOUCHAUD_NOTIFICATION titre="Batterie presque vide" detail="4 %', "5 % : la derniere", depuis)

        depuis = self.taille()
        self.dit(loge=0)
        self.voit(r"BOUCHAUD_BATTERIE absente", "la batterie retiree ne laisse pas de vieux chiffre", depuis)
        time.sleep(2)
        self.capture("04-sans-batterie")
        self.dit(loge=1, reste=39000)
        self.voit(r"BOUCHAUD_BATTERIE pourcent=78", "remise, elle revient", depuis)

        depuis = self.taille()
        self.dit(capot=0)
        self.voit(r"BOUCHAUD_CAPOT ferme=1[\s\S]*BOUCHAUD_VEILLE entree", "capot ferme : la machine s'endort", depuis, 6)
        time.sleep(3)
        self.exige("BOUCHAUD_VEILLE sortie" not in self.texte()[depuis:], "et reste endormie")
        self.dit(capot=1)
        self.voit(r"BOUCHAUD_VEILLE sortie cause=capot ", "capot ouvert : elle se reveille", depuis, 6)

        time.sleep(1)
        depuis = self.taille()
        self.mon.cmd("system_powerdown")
        self.voit(r"BOUCHAUD_BOUTON_MARCHE[\s\S]*BOUCHAUD_VEILLE entree", "le bouton de marche endort", depuis, 6)
        self.mon.cmd("sendkey x 40")
        self.voit(r"BOUCHAUD_VEILLE sortie cause=touche ", "une touche reveille", depuis, 6)

        time.sleep(1)
        depuis = self.taille()
        self.mon.cmd("system_powerdown")
        self.voit(r"BOUCHAUD_VEILLE entree", "le bouton endort encore", depuis, 6)
        self.dit(capot=0)
        self.voit(r"BOUCHAUD_CAPOT ferme=1", "capot ferme sur une machine endormie", depuis, 6)
        time.sleep(2)
        self.exige("BOUCHAUD_VEILLE sortie" not in self.texte()[depuis:], "elle ne se reveille pas")
        self.dit(capot=1)
        self.voit(r"BOUCHAUD_VEILLE sortie cause=capot ", "l'ouvrir la reveille", depuis, 6)
        time.sleep(1)
        depuis = self.taille()
        self.mon.cmd("system_powerdown")
        self.voit(r"BOUCHAUD_VEILLE entree", "le bouton endort", depuis, 6)
        time.sleep(1)
        self.mon.cmd("system_powerdown")
        self.voit(r"BOUCHAUD_VEILLE sortie cause=bouton ", "le bouton reveille aussi", depuis, 6)
        time.sleep(3)
        self.exige(self.texte()[depuis:].count("BOUCHAUD_VEILLE entree") == 1, "et ne la rendort pas")
        self.exige("BOUCHAUD_PORTABLE table=" not in self.texte(), "aucune table refusee")
        self.exige(not FATAL.search(self.texte()), "aucune panique noyau")

    def bilan(self) -> int:
        print(f"BANC_PORTABLE controles_ok={self.oks} echecs={len(self.echecs)}")
        print("BANC_PORTABLE_ECHEC " + " | ".join(self.echecs) if self.echecs else "BANC_PORTABLE_OK")
        return bool(self.echecs)


def main() -> int:
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("--boot", required=True)
    p.add_argument("--sortie", required=True)
    p.add_argument("--smp", type=int, default=4)
    p.add_argument("--attente-boot", type=int, default=90)
    p.add_argument("--smooth", help="la barre de Smooth deja construite (tools/release/build_smooth.sh)")
    b = Banc(p.parse_args())
    b.construit()
    b.demarre()
    try:
        b.joue()
    finally:
        b.arrete()
        shutil.copy(b.log, b.sortie / "serie-joue.log")
    return b.bilan()


if __name__ == "__main__":
    sys.exit(main())
