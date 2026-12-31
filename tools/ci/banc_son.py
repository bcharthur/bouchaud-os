#!/usr/bin/env python3
"""Le son d'une application native (BOUCHAUD_SON_NATIF_V1).

L'emulateur enregistre ce que sa carte joue ; ce banc l'ecoute. Une note est juste,
des deux cotes, sans trou, et dure ce qu'elle doit ; deux a la fois s'entendent
toutes les deux ; par-dessus un programme qui joue par /dev/dsp aussi, sans le
deranger ; fermer la fenetre coupe le son ; faire taire l'application dans
Permissions aussi, sans qu'elle le sache.

Niveau de preuve : QEMU (TCG ou KVM), jamais PHYSICAL.
Sortie : BANC_SON_OK, ou BANC_SON_ECHEC (code 1).
"""
from __future__ import annotations

import array
import math
import os
import re
import shutil
import subprocess
import sys
import time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import banc_api_native  # noqa: E402
import banc_permissions  # noqa: E402
from banc_api_native import compile_essai  # noqa: E402
from banc_permissions import FATAL, RACINE, constante  # noqa: E402

HZ = 48_000
PAS = HZ // 20  # 50 ms
CARTES = {"ac97": ["-device", "AC97,audiodev=s"], "hda": ["-device", "intel-hda", "-device", "hda-output,audiodev=s"]}


class Banc(banc_api_native.Banc):
    def construit(self):
        scen = self.sortie / "scen"
        installees = scen / "home/atelier/Applications"
        for d in (installees, scen / "bin", scen / "tmp", scen / "persist/.bouchaud"):
            d.mkdir(parents=True, exist_ok=True)
        shutil.copy(compile_essai(self.sortie / "cible", "10.0.2.2:1", "10.0.2.2:1", "10.0.2.2:1") / "essai-son", installees / "Son.bo")
        cc = ["musl-gcc", "-O2", "-static-pie", "-fPIE"]
        subprocess.run(cc + ["-I", str(RACINE / "userland/libs/police"), "-I", str(RACINE / "userland/libs/mesures"),
                             "-o", str(scen / "bin/permissions-gui"), str(RACINE / "userland/apps/permissions/permissions-gui.c")], check=True)
        subprocess.run(cc + ["-o", str(scen / "bin/dspton"), str(RACINE / "tools/userland/dsp-ton.c"), "-lm"], check=True)
        (scen / "garde-vm-vivante").write_text("")
        subprocess.run([str(RACINE / "tools/release/build_commande.sh"), str((scen / "bin/commande-gui").resolve())], check=True, stdout=subprocess.DEVNULL)
        (scen / "autorun").write_text("export BO_ATELIER_OUVRE=0\nexport BO_AUTOSTART_APP=/home/atelier/Applications/Son.bo\ndesktop\n")
        self.disque = self.sortie / "disque.img"
        subprocess.run(["./mkdisk.sh", str(scen.resolve())], cwd=RACINE / "tools/userland",
                       env=dict(os.environ, IMAGE=str(self.disque.resolve())), check=True, stdout=subprocess.DEVNULL)
        self.haut = constante("src/gui/window.rs", r"const BAR_H: usize = (\d+)")
        self.garde = constante("src/gui/atelier/question.rs", r"GARDE_MS: u64 = (\d+)") / 1000

    def demarre(self):
        self.wav = self.sortie / "carte.wav"
        ancien = subprocess.Popen
        carte = ["-audiodev", f"wav,id=s,path={self.wav},out.frequency={HZ},out.channels=2,out.format=s16", *CARTES[self.CARTE]]
        subprocess.Popen = lambda c, *a, **k: ancien([*c, *carte] if c and "qemu" in c[0] else c, *a, **k)
        try:
            super().demarre()
        finally:
            subprocess.Popen = ancien

    # --- ecouter ---------------------------------------------------------------
    def entendu(self, depuis: int = 0) -> array.array:
        """Les echantillons enregistres depuis cet octet, gauche et droite meles.
        Un programme a fini d'ecrire avant que la carte ait fini de jouer."""
        time.sleep(1.5)
        o = self.wav.read_bytes()[max(44, depuis):]
        return array.array("h", o[:len(o) // 4 * 4])

    def ici(self) -> int:
        """Ou en est l'enregistrement. L'emulateur l'ecrit par blocs de 4096 octets :
        le dernier d'avant arrive apres."""
        time.sleep(0.3)
        n = self.wav.stat().st_size if self.wav.exists() else 44
        return n - (n - 44) % 4 + 4096

    @staticmethod
    def force(x, hertz: float) -> float:
        """Part de cette frequence dans la tranche (Goertzel), en amplitude."""
        c = 2 * math.cos(2 * math.pi * hertz / HZ)
        a = b = 0.0
        for v in x:
            a, b = v + c * a - b, a
        return 2 * math.sqrt(max(a * a + b * b - c * a * b, 0)) / len(x)

    def duree(self, son, hertz: float, cote: int = 0, seuil: float = 3000) -> tuple[float, int]:
        """Combien de temps on l'entend, et en combien de morceaux."""
        x = son[cote::2]
        vus = [self.force(x[i:i + PAS], hertz) > seuil for i in range(0, len(x) - PAS + 1, PAS)]
        return sum(vus) / 20, sum(v and not (i and vus[i - 1]) for i, v in enumerate(vus))

    def presse(self, touche: str, fins: int = 1, delai: float = 30):
        avant = self.taille()
        self.tape(touche)
        m = self.attend(rf"(?s)(?:SON fini=\S+.*?){{{fins}}}", delai, avant)
        self.exige(m is not None and m.group(0).count("SON fini=Some(Ok(()))") == fins, f"« {touche} » : l'application a tout joue")

    # --- scenario ----------------------------------------------------------------
    def joue(self):
        self.exige(self.attend(r"SON pret", self.o.attente_boot) is not None, "l'application est ouverte")
        time.sleep(1.5)
        ou = self.ici()
        self.presse("u")
        son = self.entendu(ou)
        for cote, nom in ((0, "gauche"), (1, "droite")):
            d, morceaux = self.duree(son, 440, cote)
            self.exige(0.8 <= d <= 1.1 and morceaux == 1, f"440 Hz a {nom}, une seconde, sans trou ({d:.2f} s, {morceaux} morceau)")
        self.exige(self.duree(son, 523)[0] == 0, "et rien a cote")

        ou = self.ici()
        self.presse("d", 2)
        son = self.entendu(ou)
        d6, m6 = self.duree(son, 600)
        d15, m15 = self.duree(son, 1500)
        self.exige(min(d6, d15) >= 1.3 and m6 == m15 == 1, f"deux notes a la fois, entieres ({d6:.2f} s, {d15:.2f} s)")

        # Un programme joue par /dev/dsp pendant ce temps.
        ou, avant = self.ici(), self.taille()
        self.ouvre("c", "o", "semicolon", "semicolon", "q", "n", "d", "e")
        self.exige(self.attend(r"FENETRE_GEOMETRIE .*titre=Bouchaud Commande", 15, avant) is not None, "Commande s'ouvre")
        time.sleep(1.5)
        self.tape(*"dspton", "ret")
        time.sleep(2)
        self.mon.cmd("sendkey alt-tab")  # Commande recouvre toute la fenetre Son
        time.sleep(0.6)
        self.presse("u")
        self.exige(self.attend(r"BOUCHAUD_COMMANDE_FIN nom=dspton reussi=1", 25, avant) is not None, "le programme finit sans erreur")
        son = self.entendu(ou)
        d3, m3 = self.duree(son, 300)
        d4, m4 = self.duree(son, 440)
        self.exige(7.6 <= d3 <= 8.3 and m3 == 1, f"le programme s'entend sans trou ({d3:.2f} s, {m3} morceau)")
        self.exige(0.8 <= d4 <= 1.1 and m4 == 1, f"et la note de l'application par-dessus ({d4:.2f} s, {m4} morceau)")

        ou, avant = self.ici(), self.taille()
        self.tape("l")
        time.sleep(3)
        g = re.findall(r"FENETRE_GEOMETRIE x=-?\d+ y=-?\d+ w=\d+ h=\d+ fermer_x=(\d+) fermer_y=(\d+) titre=Son\b", self.texte())[-1]
        self.clique(*map(int, g))
        self.exige(self.attend(r"FENETRE_FERMEE titre=Son\b", 10, avant) is not None, "fermee pendant une longue note")
        fin = self.ici()
        time.sleep(2)
        d8, m8 = self.duree(self.entendu(ou), 800)
        apres = self.duree(self.entendu(fin), 800)[0]
        self.exige(1.5 <= d8 <= 6 and m8 == 1 and apres <= 0.25, f"le son s'arrete avec elle ({d8:.2f} s, puis {apres:.2f} s)")

        # La faire taire.
        avant = self.taille()
        self.ouvre("p", "e", "r", "semicolon", "i", "s", "s")
        p = self.attend(r"FENETRE_GEOMETRIE x=(-?\d+) y=(-?\d+) w=\d+ h=\d+ fermer_x=(\d+) fermer_y=(\d+) titre=Permissions", 20, avant)
        b = self.attend(r"PERMISSIONS_AVIS application=(\d+) montres=1 x=(\d+) y=(\d+) nom=Son\b", 10, avant)
        self.exige(p is not None and b is not None, "Permissions montre l'interrupteur")
        time.sleep(0.8)
        self.capture("01-permissions")
        self.clique(int(p.group(1)) + 1 + int(b.group(2)), int(p.group(2)) + 33 + int(b.group(3)))
        self.exige(self.attend(r"BOUCHAUD_AVIS_REGLES application=\d+ montres=0", 10, avant) is not None, "la personne la fait taire")
        self.clique(int(p.group(3)), int(p.group(4)))
        time.sleep(1)
        avant = self.taille()
        # Le reglage « Son » du systeme passe devant une application du meme nom.
        self.ouvre("s", "o", "n", "down")
        self.exige(self.attend(r"SON pret", 20, avant) is not None, "rouverte")
        time.sleep(1.5)
        ou = self.ici()
        self.presse("u")
        # L'emulateur garde la fin du son d'avant tant que la carte HDA est arretee.
        son = self.entendu(ou + 28_800)
        self.exige(len(son) > HZ and self.duree(son, 440, seuil=30)[0] == 0, "elle joue sans le savoir ; on n'entend rien")
        self.exige(not FATAL.search(self.texte()), "aucune panique noyau")

    def ouvre(self, *touches: str):
        """Par le lanceur, au clavier."""
        x, y, l, h = map(int, re.findall(r"BOUCHAUD_ATELIER_DEMARRER fenetres=\d+ x=(-?\d+) y=(-?\d+) w=(\d+) h=(\d+)", self.texte())[-1])
        self.clique(x + l // 2, y + h // 2)
        time.sleep(1.2)
        self.tape(*touches)
        time.sleep(0.8)
        self.tape("ret")

    def bilan(self) -> int:
        print(f"BANC_SON controles_ok={self.oks} echecs={len(self.echecs)}")
        print("BANC_SON_ECHEC " + " | ".join(self.echecs) if self.echecs else "BANC_SON_OK")
        return bool(self.echecs)


if __name__ == "__main__":
    choisie = sys.argv.index("--carte-son") if "--carte-son" in sys.argv else None
    Banc.CARTE = sys.argv[choisie + 1] if choisie else "ac97"
    if choisie:
        del sys.argv[choisie:choisie + 2]
    banc_permissions.Banc = Banc
    sys.exit(banc_permissions.main(sys.argv[1:]))
