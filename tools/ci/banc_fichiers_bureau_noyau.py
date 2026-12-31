#!/usr/bin/env python3
"""Fichiers est l'application ring 3 /bin/fichiers-gui (BOUCHAUD_FICHIERS_RING3_V1).

Ce banc joue une vraie session dans QEMU, au clavier et a la souris, et juge
sur le DISQUE -- un temoin independant relit les dossiers -- jamais sur ce que
l'application affiche :

  1. le bureau noyau ouvre Fichiers par son chemin reel, et elle peint ;
  2. la barre laterale mene a /tmp ;
  3. un fichier ecrit par un AUTRE programme apparait sans geste (inotify) ;
  4. copier, coller, renommer, jeter a la corbeille ;
  5. le menu du clic droit cree un dossier ;
  6. ouvrir un texte lance Notes sur ce fichier ;
  7. Fichiers tuee net, le bureau continue et la rouvre ;
  8. aucune panique.

Sortie : BANC_FICHIERS_OK, ou BANC_FICHIERS_ECHEC (code 1).
"""
from __future__ import annotations

import argparse
import os
import shutil
import subprocess
import sys
import time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from banc_bureau_ring3_entrees import FATAL  # noqa: E402
from banc_bureau_utilisable import Banc as BancUtilisable  # noqa: E402

RACINE = Path(__file__).resolve().parents[2]
ZONE = (774, 440)

# Relit les dossiers et dit ce qui a change. `ecris` et `tue` sont ses deux
# seules actions, a des dates fixes apres l'ouverture de Fichiers.
TEMOIN = r"""
#include <dirent.h>
#include <glob.h>
#include <signal.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>
#include <unistd.h>
static int compare(const void *a, const void *b) { return strcmp(*(char *const *)a, *(char *const *)b); }
static void montre(const char *nom, const char *d, char *avant) {
    char t[4096] = ""; char *noms[256]; int n = 0;
    DIR *r = opendir(d);
    if (!r) return;
    for (struct dirent *e; (e = readdir(r)) && n < 256;) if (strcmp(e->d_name, ".") && strcmp(e->d_name, "..")) noms[n++] = strdup(e->d_name);
    closedir(r);
    qsort(noms, n, sizeof *noms, compare);
    for (int i = 0; i < n; i++) {
        char p[600]; struct stat s; snprintf(p, sizeof p, "%s/%s", d, noms[i]);
        long o = stat(p, &s) ? -1 : (long)s.st_size;
        size_t l = strlen(t); snprintf(t + l, sizeof t - l, "[%s%s %ld]", noms[i], S_ISDIR(s.st_mode) ? "/" : "", S_ISDIR(s.st_mode) ? 0 : o);
        free(noms[i]);
    }
    if (strcmp(t, avant)) { fprintf(stderr, "TEMOIN %s %s\n", nom, t); fflush(stdout); strcpy(avant, t); }
}
static int fichiers(void) {
    DIR *r = opendir("/proc"); int trouve = 0;
    for (struct dirent *e; r && (e = readdir(r));) {
        char p[300], c[64] = ""; if (!atoi(e->d_name)) continue;
        snprintf(p, sizeof p, "/proc/%s/cmdline", e->d_name);
        FILE *f = fopen(p, "r"); if (!f) continue;
        if (fgets(c, sizeof c, f) && strstr(c, "fichiers-gui")) trouve = atoi(e->d_name);
        fclose(f);
    }
    if (r) closedir(r);
    return trouve;
}
int main(void) {
    static char a[4096], b[4096];
    int ecrit = 0, tue = 0;
    for (;;) {
        glob_t g; char dit[600] = "";
        montre("/tmp", "/tmp", a);
        if (!glob("/persist/home/*/.corbeille", GLOB_PERIOD, 0, &g)) {
            montre("corbeille", g.gl_pathv[0], b);
            snprintf(dit, sizeof dit, "%s/dis-tue", g.gl_pathv[0]);
        }
        globfree(&g);
        if (!ecrit && !access("/tmp/dis-ecris", F_OK)) {
            ecrit = 1; FILE *f = fopen("/tmp/venu.txt", "w"); if (f) { fputs("d'ailleurs", f); fclose(f); }
        }
        if (!tue && *dit && !access(dit, F_OK)) {
            tue = 1; int p = fichiers(); fprintf(stderr, "TEMOIN_TUE pid=%d r=%d\n", p, p ? kill(p, SIGKILL) : -1); fflush(stdout);
        }
        usleep(200000);
    }
}
"""


class Banc(BancUtilisable):
    def construit(self):
        b = self.sortie / "bin"
        cc = ["musl-gcc", "-O2", "-static-pie", "-fPIE"]
        police = ["-I", str(RACINE / "userland/libs/police")]
        subprocess.run([str(RACINE / "tools/release/build_fichiers.sh"), str(b / "fichiers-gui")], check=True)
        subprocess.run([*cc, *police, "-o", str(b / "notes-gui"), str(RACINE / "userland/apps/notes/notes-gui.c")], check=True)
        (self.sortie / "temoin.c").write_text(TEMOIN)
        subprocess.run([*cc, "-w", "-o", str(b / "temoin"), str(self.sortie / "temoin.c")], check=True)
        scen = self.sortie / "scen"
        (scen / "bin").mkdir(parents=True)
        (scen / "tmp").mkdir()
        for nom in ("fichiers-gui", "notes-gui", "temoin"):
            shutil.copy(b / nom, scen / "bin" / nom)
            (scen / "bin" / nom).chmod(0o755)
        (scen / "garde-vm-vivante").write_text("")
        (scen / "autorun").write_text("export BO_ATELIER_OUVRE=1\nexport BO_AUTOSTART_APP=/bin/temoin\ndesktop\n")
        self.disque = self.sortie / "disque.img"
        subprocess.run(["./mkdisk.sh", str(scen)], cwd=RACINE / "tools/userland",
                       env=dict(os.environ, IMAGE=str(self.disque)), check=True, stdout=subprocess.DEVNULL)

    def tape(self, *touches: str):
        for t in touches:
            self.mon.cmd(f"sendkey {t}")
            time.sleep(0.35)

    def dossier(self, chemin: str, attendu: str, libelle: str, depuis: int = 0, delai: float = 20) -> bool:
        """Le temoin a-t-il vu `attendu` (motif) dans `chemin` ?"""
        m = self.attend(rf"TEMOIN {chemin} .*{attendu}", delai, depuis)
        self.exige(m is not None, libelle)
        return m is not None

    def clique_zone(self, x: int, y: int, bouton: int = 1):
        self.mon.va(self.x0 + x, self.y0 + y)
        time.sleep(0.3)
        self.mon.cmd(f"mouse_button {bouton}")
        time.sleep(0.15)
        self.mon.cmd("mouse_button 0")
        time.sleep(0.4)

    def ouverte(self, depuis: int, delai: float, libelle: str) -> bool:
        prete = self.attend(r"APP_GUI_PRETE titre=Fichiers pid=(\d+) police=1", delai, depuis)
        g = self.attend(r"FENETRE_GEOMETRIE x=(-?\d+) y=(-?\d+) w=(\d+) h=(\d+) .*titre=Fichiers", 20, depuis)
        self.exige(prete is not None and g is not None, libelle)
        if not prete or not g:
            return False
        x, y, w, h = map(int, g.groups())
        self.x0, self.y0 = x + (w - ZONE[0]) // 2, y + h - ZONE[1] - 2
        time.sleep(2)
        return True

    def joue(self):
        if not self.ouverte(0, self.o.attente_boot, "le bureau noyau ouvre Fichiers : le processus /bin/fichiers-gui, avec la police d'Atelier"):
            return
        # Le temoin, lance par le bureau (BO_AUTOSTART_APP), a une fenetre vide
        # devant : le bord gauche de Fichiers depasse, un clic le ramene.
        self.clique_zone(30, 400)
        self.capture("1-ouverture")
        self.clique_zone(88, 402)  # barre laterale : Temporaire, sous Applications
        time.sleep(1)
        self.capture("2-tmp")
        # Clic droit dans le vide : « Nouveau fichier » est la 2e entree.
        self.clique_zone(500, 150, 2)
        self.capture("3-menu")
        self.clique_zone(540, 150 + 6 + 30 + 15)
        self.capture("3b-apres-le-menu")
        if not self.dossier("/tmp", r"\[Nouveau fichier 0\]", "le menu du clic droit cree un fichier"):
            return
        # Il est choisi : F2, nouveau nom. « dis-ecris » fait ecrire le temoin.
        self.tape("f2", *["backspace"] * len("Nouveau fichier"), "d", "i", "s", "6", "e", "c", "r", "i", "s", "ret")
        self.dossier("/tmp", r"\[dis-ecris 0\]", "F2 renomme l'element choisi")
        self.dossier("/tmp", r"\[venu.txt 10\]", "un autre programme ecrit dans le dossier")
        time.sleep(1.5)
        self.capture("4-venu-tout-seul")
        # Du dernier choisi vers « venu.txt », le seul apres lui dans l'ordre.
        self.tape("right", "right", "right", "ctrl-c", "ctrl-v")
        self.dossier("/tmp", r"\[venu.txt \(copie\) 10\]", "Ctrl+C, Ctrl+V : la copie a le meme contenu")
        # La copie est choisie : son nouveau nom, une fois a la corbeille, dit au
        # temoin de tuer Fichiers.
        self.tape("f2", *["backspace"] * len("venu.txt (copie)"), "d", "i", "s", "6", "t", "u", "e", "ret")
        self.dossier("/tmp", r"\[dis-tue 10\]", "la copie est renommee")
        depuis = self.taille()
        self.tape("delete")
        self.dossier("corbeille", r"\[dis-tue 10\]", "Suppr met a la corbeille")
        tue = self.attend(r"TEMOIN_TUE pid=(\d+) r=0", 20, depuis)
        self.exige(tue is not None and int(tue.group(1)) > 0, "Fichiers est tuee net (SIGKILL)")
        time.sleep(3)
        self.capture("5-apres-la-mort")
        depuis = self.taille()
        self.clique(910, 684)  # l'icone Fichiers de l'ilot des applications
        if not self.ouverte(depuis, 30, "le bureau est vivant et rouvre Fichiers"):
            return
        self.clique_zone(88, 402)
        time.sleep(1)
        self.tape("right", "right", "right", "ret")
        notes = self.attend(r"BOUCHAUD_APP_LAUNCH chemin=/bin/notes-gui", 20, depuis)
        self.exige(notes is not None, "Entree ouvre le texte dans Notes")
        time.sleep(2)
        self.capture("6-notes")

    def bilan(self) -> int:
        self.exige(not FATAL.search(self.texte()), "aucune panique noyau")
        print(f"BANC_FICHIERS controles_ok={self.oks} echecs={len(self.echecs)}")
        if self.echecs:
            print("BANC_FICHIERS_ECHEC " + " | ".join(self.echecs))
            return 1
        print("BANC_FICHIERS_OK")
        return 0


def main(argv):
    ap = argparse.ArgumentParser()
    ap.add_argument("--boot", required=True)
    ap.add_argument("--sortie", default="target/fichiers-bureau-noyau")
    ap.add_argument("--accel", choices=("tcg", "kvm"), default="tcg")
    ap.add_argument("--smp", type=int, default=2)
    ap.add_argument("--attente-boot", type=float, default=240)
    o = ap.parse_args(argv)
    banc = Banc(o)
    try:
        banc.construit()
        banc.demarre()
        banc.joue()
    except Exception as exc:  # noqa: BLE001
        banc.echecs.append(f"exception {exc!r}")
        print(f"BANC_FICHIERS_ECHEC raison={exc!r}")
    finally:
        banc.arrete()
    return banc.bilan()


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
