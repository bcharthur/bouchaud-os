#!/usr/bin/env python3
"""La veille dans le vrai bureau (BOUCHAUD_VEILLE_V1).

  tools/ci/banc_veille.py --boot BOOT --sortie DOSSIER [--delai]

Une sonde cachee dans une application ouverte compte sans jamais appeler le
noyau : elle doit s'arreter net pendant la veille et repartir la ou elle en
etait. `--delai` attend en plus les cinq vraies minutes de la veille automatique.
Niveau de preuve : QEMU (KVM). L'extinction de la sortie video ne se prouve que
sur la machine : ici `sortie=materiel-absent` est attendu, l'image est noire.
"""
import argparse
import os
import re
import shutil
import subprocess
import sys
import time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from banc_bureau_ring3_entrees import FATAL  # noqa: E402
from banc_personnalisation import RACINE, Banc as BancPerso  # noqa: E402

# Un fils de l'application calcule sans appel systeme ; un autre dit son compte.
SONDE = r"""
#include <stdint.h>
#include <stdio.h>
#include <sys/mman.h>
#include <time.h>
#include <unistd.h>
__attribute__((constructor)) static void sonde_gel(void)
{
    volatile uint64_t *n = mmap(0, 4096, PROT_READ | PROT_WRITE, MAP_SHARED | MAP_ANONYMOUS, -1, 0);
    if (n == MAP_FAILED) return;
    if (!fork()) for (;;) ++*n;
    if (!fork()) for (;;) {
        struct timespec t = { 0, 200000000 };
        char s[64];
        nanosleep(&t, 0);
        int l = snprintf(s, sizeof s, "SONDE_GEL n=%llu\n", (unsigned long long)*n);
        (void)!write(1, s, l);
    }
}
"""


# Bureau 1280x720 : l'ilot d'etat, puis le deuxieme bouton du pied du centre.
ILOT_ETAT = (369, 686)
# Des lettres au meme endroit sur les claviers francais et americain.
MOT = "bonjourbleu"
BOUTON_VEILLE = (575, 606)


class Banc(BancPerso):
    def construit(self):
        super().construit()
        # La meme application, avec la sonde a son bord.
        scen, sonde = self.sortie / "scen", self.sortie / "sonde.c"
        if self.o.delai:
            debut = (scen / "autorun").read_text()
            (scen / "autorun").write_text("session pose mdp\n" + debut)
        sonde.write_text(SONDE)
        subprocess.run(["musl-gcc", "-O1", "-static-pie", "-fPIE", "-I", "userland/libs/police", "-I", "userland/libs/mesures",
                        "-o", str(scen / "bin/personnalisation-gui"), "userland/apps/personnalisation/personnalisation-gui.c",
                        str(sonde)], cwd=RACINE, check=True)
        subprocess.run(["./mkdisk.sh", str(scen)], cwd=RACINE / "tools/userland",
                       env=dict(os.environ, IMAGE=str(self.disque)), check=True, stdout=subprocess.DEVNULL)

    def compte(self, depuis: int = 0) -> list[int]:
        return [int(n) for n in re.findall(r"SONDE_GEL n=(\d+)", self.texte()[depuis:])]

    def noire(self, nom: str) -> bool:
        self.capture(nom)
        ppm = (self.sortie / f"{nom}.ppm").read_bytes()
        return not any(ppm[ppm.index(b"255\n") + 4:])

    def endort(self, geste) -> int:
        """Endort par `geste` et controle tout ce qui doit s'etre arrete."""
        depuis = self.taille()
        geste()
        m = self.attend(r"BOUCHAUD_VEILLE entree clients=(\d+) processus_geles=(\d+) sortie=(\S+)", 8, depuis)
        self.exige(m is not None and int(m.group(2)) >= 3, "l'application et ses deux fils sont geles")
        time.sleep(1)
        fige = self.taille()
        time.sleep(4)
        self.exige(not self.compte(fige), "plus aucun signe de l'application pendant quatre secondes")
        return depuis

    def reveille(self, depuis: int, geste, cause: str, ouvre: bool = True):
        avant = self.compte()
        reprise = self.taille()
        geste()
        self.exige(self.attend(rf"BOUCHAUD_VEILLE sortie cause={cause} ", 5, depuis) is not None, f"reveil par {cause}")
        self.exige(self.attend(r"SONDE_GEL n=\d+[\s\S]*SONDE_GEL n=\d+", 8, reprise) is not None, "l'application repart")
        apres = self.compte(reprise)
        # Rythme eveille : l'ecart entre deux lignes. Une sonde restee eveillee
        # aurait compte pendant toute la veille.
        pas = max(b - a for a, b in zip(avant, avant[1:]))
        self.exige(bool(apres) and apres[0] - avant[-1] < 6 * pas, "elle n'a rien calcule pendant la veille")
        if self.o.delai and ouvre:
            self.rouvre("au reveil, le mot de passe est demande")

    def tape(self, texte: str):
        for t in texte:
            self.mon.cmd(f"sendkey {t} 40")
            time.sleep(0.12)
        self.mon.cmd("sendkey ret 40")

    def reveille_sur_un_bouton(self, tenu: float):
        """Le clic qui reveille tombe sur un reglage : il ne doit rien regler."""
        depuis = self.endort(self.par_le_centre)
        _, _, x, y, l, h = self.zone("veille", 0)

        def clic():
            self.mon.va(self.ox + x + l // 2, self.oy + y + h // 2)
            self.mon.bouton(True)
            time.sleep(tenu)
            self.mon.bouton(False)
        self.reveille(depuis, clic, "clic")
        time.sleep(1.5)
        self.exige("BOUCHAUD_PERSONNALISATION" not in self.texte()[depuis:], f"le clic du reveil, tenu {tenu} s, ne regle rien")

    def par_le_centre(self):
        self.clique(*ILOT_ETAT)
        time.sleep(1)
        self.clique(*BOUTON_VEILLE)

    def joue(self):
        if self.o.delai:
            for question in ("Nouveau secret", "Confirmez"):
                self.exige(self.attend(question, self.o.attente_boot) is not None, question)
                time.sleep(0.5)
                self.tape(MOT)
            self.exige(self.attend(r"BOUCHAUD_SESSION_ECRAN raison=demarrage", 30) is not None, "le bureau le demande")
            self.rouvre("le mot de passe ouvre la session")
        if not self.ouverte():
            return
        self.exige(self.attend(r"SONDE_GEL n=[1-9]\d*[\s\S]*SONDE_GEL", 10) is not None, "la sonde compte")
        self.page(5)
        time.sleep(0.5)
        self.capture("01-reglage")
        self.choisit("veille", 1, "veille=1")

        def lanceur():
            self.mon.cmd("sendkey meta_l")
            time.sleep(1)
            for t in "veille":
                self.mon.cmd(f"sendkey {t} 40")
                time.sleep(0.12)
            time.sleep(0.5)
            self.capture("02-lanceur")
            self.mon.cmd("sendkey ret 40")

        depuis = self.endort(lanceur)
        self.exige(self.noire("03-veille"), "l'ecran est entierement noir")
        self.mon.va(500, 400)
        time.sleep(1.5)
        self.exige("BOUCHAUD_VEILLE sortie" not in self.texte()[depuis:], "bouger la souris ne reveille pas")
        self.reveille(depuis, lambda: self.mon.cmd("sendkey x 40"), "touche")
        time.sleep(1.5)
        self.exige(not self.noire("04-reveil"), "le bureau est revenu")

        # Le bouton du centre de controle, a cote de Reglages.
        self.clique(*ILOT_ETAT)
        time.sleep(1)
        self.capture("05-centre")
        depuis = self.endort(lambda: self.clique(*BOUTON_VEILLE))
        self.reveille(depuis, lambda: self.clique(300, 300), "clic")
        time.sleep(1)
        if not self.o.delai:
            for tenu in (0.05, 1.5):
                self.reveille_sur_un_bouton(tenu)
        self.choisit("veille", 0, "veille=0")
        if self.o.delai:
            self.mon.cmd("sendkey ctrl-alt-l")
            self.exige(self.attend(r"BOUCHAUD_SESSION_ECRAN raison=verrouillage", 5) is not None, "la session se verrouille")
            self.rouvre("le mot de passe la rouvre")
            self.choisit("veille", 1, "veille=1")
            depuis = self.taille()
            self.exige(self.attend(r"BOUCHAUD_VEILLE entree", 330, depuis) is not None, "cinq minutes sans rien toucher : elle dort seule")
            self.reveille(depuis, lambda: self.mon.cmd("sendkey x 40"), "touche")

            depuis = self.taille()
            self.mon.cmd("sendkey ctrl-alt-l")
            self.exige(self.attend(r"BOUCHAUD_VEILLE entree clients=1", 330, depuis) is not None, "verrouillee, elle dort aussi")
            self.reveille(depuis, lambda: self.mon.cmd("sendkey x 40"), "touche", ouvre=False)
            self.exige("BOUCHAUD_SESSION_OUVERTE" not in self.texte()[depuis:], "et reste verrouillee")
            self.capture("06-verrouillee")
            self.rouvre("le mot de passe la rouvre")
        self.exige(not FATAL.search(self.texte()), "aucune panique noyau")

    def rouvre(self, quoi: str):
        time.sleep(1)
        depuis = self.taille()
        self.tape(MOT)
        self.exige(self.attend(r"BOUCHAUD_SESSION_OUVERTE", 15, depuis) is not None, quoi)
        time.sleep(1)

    def bilan(self) -> int:
        print(f"BANC_VEILLE controles_ok={self.oks} echecs={len(self.echecs)}")
        print("BANC_VEILLE_ECHEC " + " | ".join(self.echecs) if self.echecs else "BANC_VEILLE_OK")
        return bool(self.echecs)


def main() -> int:
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("--boot", required=True)
    p.add_argument("--sortie", required=True)
    p.add_argument("--smp", type=int, default=4)
    p.add_argument("--attente-boot", type=int, default=90)
    p.add_argument("--delai", action="store_true", help="session protegee, et deux veilles automatiques de cinq minutes")
    o = p.parse_args()
    b = Banc(o)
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
