#!/usr/bin/env python3
"""Bouchaud Commande (/bin/commande-gui, anneau 3), dans QEMU : taper comme
quelqu'un, regarder ce qui se passe.

Une phrase devient une commande, « / » montre la palette, une action demande un
accord, un programme tourne sans arreter le bureau, une application s'ouvre.
Avec `--modele` (et le moteur), une question libre recoit sa reponse ici.

  tools/ci/banc_commande.py --boot BOOT --sortie DOSSIER [--moteur D --modele F.gguf]

Les captures sont a REGARDER : le banc juge le journal, pas l'image.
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
from banc_assistant import APP, RACINE, Banc as BancAssistant  # noqa: E402
from banc_bureau_ring3_entrees import FATAL  # noqa: E402

# Le clavier du systeme est francais ; `sendkey` nomme les touches americaines.
TOUCHES = {"a": "q", "q": "a", "z": "w", "w": "z", "m": "semicolon", " ": "spc", "/": "shift-dot", "*": "backslash", "<": "less", ".": "shift-comma",
           "?": "shift-m", ",": "m", "'": "4", "-": "6", "é": "2", "è": "7", "à": "0", "!": "slash", "\n": "ret",
           ";": "comma", "&": "1", "|": "alt_r-6", '"': "3", ">": "shift-less"}
TOUCHES |= {str(n): f"shift-{n}" for n in range(10)}
PROGRAMME = r"""
#include <stdio.h>
#include <unistd.h>
#include <string.h>
#define BRUT 100000
static unsigned char o(int i) { return (unsigned char)(i * 167 + i / 256); }
int main(int n, char **v) {
  if (n == 2 && !strcmp(v[1], "brut")) { for (int i = 0; i < BRUT; i++) putchar(o(i)); return 0; }
  if (n == 2 && !strcmp(v[1], "passe")) { int c; while ((c = getchar()) != EOF) putchar(c); return 0; }
  if (n == 2 && !strcmp(v[1], "peste")) { fputs("il dit\n", stdout); fflush(stdout); fputs("il rale\n", stderr); return 0; }
  if (n == 2 && !strcmp(v[1], "deluge")) { static char b[65536]; for (int i = 0; i < 160; i++) fwrite(b, 1, sizeof b, stdout); return 0; }
  if (n == 4 && !strcmp(v[1], "juge")) { FILE *f = fopen(v[2], "rb"); int c, i = 0, k = v[3][0] - '0';
    if (!f) return 1; while ((c = getc(f)) != EOF) { if (c != o(i % BRUT)) { printf("octet %d\n", i); return 1; } i++; }
    printf("%d octets justes\n", i); return i != k * BRUT; }
  if (n == 1) { char l[256]; while (fgets(l, sizeof l, stdin)) printf("lu %s", l); return 0; }
  for (int i = 1; i <= 3; i++) { printf("ligne %d %s\n", i, n > 1 ? v[1] : ""); fflush(stdout); sleep(1); }
  return 3; }
"""
# Un programme a cote, qui ecrit ses traces sans cesse : detache de la ligne qui
# le lance (double fork), sans fenetre qui prendrait le clavier.
VOISIN = r"""
#include <stdio.h>
#include <sys/wait.h>
#include <unistd.h>
int main(void) {
  pid_t p = fork();
  if (p) { waitpid(p, 0, 0); return 0; }
  if (fork()) _exit(0);
  for (;;) { fputs("trace du voisin\n", stderr); usleep(1000); }
}
"""
# Un programme lance d'ici cherche le canal et la surface de la fenetre : ils
# lui permettraient de parler au bureau en son nom.
INTRUS = r"""
#include <stdio.h>
#include <stdlib.h>
#include <fcntl.h>
int main(void) {
  int n = 0;
  for (int i = 3; i < 256; i++) if (fcntl(i, F_GETFD) >= 0) { printf("ouvert %d\n", i); n++; }
  if (getenv("BO_GUI_FD") || getenv("BO_SURFACE_FD")) { puts("canal nomme"); n++; }
  return n != 0; }
"""


class Banc(BancAssistant):
    def construit(self):
        scen = self.sortie / "scen"
        shutil.rmtree(scen, ignore_errors=True)
        for d in ("bin", "usr/share/assistant", "home/atelier/.assistant"):
            (scen / d).mkdir(parents=True, exist_ok=True)
        polices = ["-I", str(RACINE / "userland/libs/police"), "-I", str(RACINE / "userland/libs/mesures")]
        for nom, source in (("assistant-gui", APP / "assistant-gui.c"),
                            ("permissions-gui", RACINE / "userland/apps/permissions/permissions-gui.c")):
            subprocess.run(["musl-gcc", "-O2", "-static-pie", "-fPIE", *polices, "-o", str(scen / "bin" / nom), str(source)], check=True)
        subprocess.run([str(RACINE / "tools/release/build_commande.sh"), str((scen / "bin/commande-gui").resolve())], check=True)
        (scen / "intrus.c").write_text(INTRUS)
        subprocess.run(["musl-gcc", "-O2", "-static-pie", "-fPIE", "-o", str(scen / "bin/intrus"), str(scen / "intrus.c")], check=True)
        (scen / "parle.c").write_text(PROGRAMME)
        subprocess.run(["musl-gcc", "-O2", "-static-pie", "-fPIE", "-o", str(scen / "bin/parle"), str(scen / "parle.c")], check=True)
        (scen / "voisin.c").write_text(VOISIN)
        subprocess.run(["musl-gcc", "-O2", "-static-pie", "-fPIE", "-o", str(scen / "bin/voisin"), str(scen / "voisin.c")], check=True)
        for f in ("assistant.liste", "consigne.txt", "fiches.txt"):
            shutil.copy(APP / f, scen / "usr/share/assistant" / f)
        if self.o.modele:
            shutil.copy(Path(self.o.moteur) / "assistant-moteur", scen / "bin/assistant-moteur")
            os.link(self.o.modele, scen / "home/atelier/.assistant/luth-2-2b-q4km.gguf")
        (scen / "garde-vm-vivante").write_text("")
        (scen / "autorun").write_text("/bin/voisin\nexport BO_ATELIER_OUVRE=0\ndesktop\n")
        self.disque = self.sortie / "disque.img"
        subprocess.run(["./mkdisk.sh", str(scen)], cwd=RACINE / "tools/userland",
                       env=dict(os.environ, IMAGE=str(self.disque)), check=True, stdout=subprocess.DEVNULL)

    def tape(self, texte: str, pause: float = 0.09):
        for c in texte:
            self.mon.cmd(f"sendkey {TOUCHES.get(c, c)} 40")
            time.sleep(pause)

    def touche(self, nom: str):
        self.mon.cmd(f"sendkey {nom} 40")
        time.sleep(0.25)

    def commande(self, phrase: str, nom: str, reussi: int, capture: str | None = None, delai: float = 25):
        depuis = self.taille()
        self.tape(phrase + "\n")
        m = self.attend(rf"BOUCHAUD_COMMANDE_FIN nom={re.escape(nom)} reussi=(\d) ms=(\d+)", delai, depuis)
        self.exige(m is not None and int(m.group(1)) == reussi, f"« {phrase} » lance {nom} ({m and m.group(0)})")
        time.sleep(0.8)
        if capture:
            self.capture(capture)

    def joue(self):
        g = self.attend(r"FENETRE_GEOMETRIE x=(-?\d+) y=(-?\d+) w=(\d+) h=(\d+) .*titre=Bouchaud Commande", self.o.attente_boot)
        self.exige(g is not None, "la fenetre s'ouvre sous son nom")
        if not g:
            return
        time.sleep(3)
        self.capture("01-accueil")
        self.commande("c'est quoi mon ip", "ip", 1, "02-ip")
        self.commande("est ce que le systeme va bien", "diagnostic", 1, "03-diagnostic")

        # BOUCHAUD_COMMANDE_RING3_V1 : c'est un programme ordinaire, pas le bureau.
        self.exige(self.attend(r"BOUCHAUD_APP_LAUNCH chemin=/bin/commande-gui", 5) is not None, "c'est le processus /bin/commande-gui")
        self.commande("intrus", "intrus", 1, "03b-intrus")
        self.commande("export BONJOUR=toi", "export", 1)
        self.commande("env | grep BONJOUR=toi", "env", 1)
        self.commande("cd /tmp", "cd", 1)
        self.commande("pwd | grep /tmp", "pwd", 1, "03c-dossier")
        self.commande("cd /", "cd", 1)

        # La palette : filtrer, descendre, lancer.
        self.tape("/")
        time.sleep(0.6)
        self.capture("04-palette")
        self.tape("upt")
        time.sleep(0.5)
        self.capture("05-palette-filtree")
        depuis = self.taille()
        self.touche("ret")
        self.exige(self.attend(r"BOUCHAUD_COMMANDE_FIN nom=uptime reussi=1", 10, depuis) is not None, "la palette lance l'option visee")

        # Une action demande un accord ; « non » est vise d'abord quand c'est grave.
        depuis = self.taille()
        self.tape("eteins la machine\n")
        time.sleep(1)
        self.capture("06-accord")
        self.touche("ret")
        time.sleep(1.5)
        self.exige("nom=poweroff" not in self.texte()[depuis:] and self.qemu.poll() is None, "Entrée sur un accord grave n'eteint pas")
        depuis = self.taille()
        self.tape("passe en mode clair\n")
        time.sleep(0.8)
        self.tape("o")
        self.exige(self.attend(r"theme=clair", 10, depuis) is not None, "« passe en mode clair » puis « o » change l'apparence")
        time.sleep(1)
        self.capture("07-clair")
        self.tape("apparence sombre\n")
        time.sleep(1.5)

        # Un programme tourne ; le bureau reste vivant pendant ce temps.
        depuis = self.taille()
        self.tape("parle bonjour\n")
        time.sleep(1.5)
        self.capture("08-programme")
        self.exige(self.attend(r"TERMINAL_EXEC_FIN pid=\d+ code=3", 15, depuis) is not None, "le programme de l'anneau 3 finit avec son code")
        self.exige(self.attend(r"BOUCHAUD_COMMANDE_FIN nom=parle reussi=0", 5, depuis) is not None, "un code non nul est un echec")
        # Echap interrompt, et ne ferme pas la fenetre.
        depuis = self.taille()
        self.tape("parle encore\n")
        time.sleep(1)
        self.touche("esc")
        self.exige(self.attend(r"BOUCHAUD_COMMANDE_FIN nom=parle reussi=0 ms=(\d+)", 5, depuis) is not None, "Échap interrompt")
        self.touche("esc")
        self.commande("pwd", "pwd", 1)
        # Un programme au milieu d'une ligne : enchaine, entre des tubes, interrompu.
        self.commande("parle un ; pwd", "parle", 1, "08b-enchaine")
        self.commande("pwd ; parle deux", "pwd", 0)
        self.commande('parle "a;b" | grep "3 a;b"', "parle", 1)
        self.commande("echo bonjour | parle | grep \"lu bonjour\"", "echo", 1, "08c-tubes")
        # Des octets, pas du texte : tubes, `>`, `>>` et `cat` n'en changent aucun.
        self.commande("parle brut > /tmp/a ; cat /tmp/a > /tmp/b ; parle brut | parle passe > /tmp/c ; parle brut >> /tmp/c", "parle", 1)
        self.commande("parle juge /tmp/a 1 && parle juge /tmp/b 1 && parle juge /tmp/c 2", "parle", 1, "08e-octets")
        self.commande("cat /tmp/a | parle passe | cat > /tmp/d ; parle juge /tmp/d 1", "cat", 1)
        # Trop pour un tube : la ligne echoue, l'etage suivant ne part pas.
        self.commande("parle deluge | mkdir /tmp/apres", "parle", 0, "08f-trop")
        # BOUCHAUD_SORTIES_SEPAREES_V1 : ses erreurs n'entrent pas dans sa sortie, sauf si on le demande.
        self.commande("parle peste > /tmp/o", "parle", 1, "08h-erreur-vue")
        self.commande("cat < /tmp/o | grep dit", "cat", 1)
        self.commande("grep rale /tmp/o", "grep", 0)
        self.commande("parle peste 2> /tmp/e ; grep rale /tmp/e", "parle", 1)
        self.commande("grep dit /tmp/e", "grep", 0)
        self.commande("parle peste > /tmp/m 2>&1 ; grep rale /tmp/m", "parle", 1)
        self.commande("parle peste 2>/dev/null | grep rale", "parle", 0)
        self.commande("parle peste 2>&1 | grep rale", "parle", 1)
        self.commande("parle peste 2>", "parle", 0, "08i-sans-nom")
        # Un fichier qui existe n'est pas remplace par l'excuse d'un etage deborde.
        self.commande("echo garde > /tmp/resultat", "echo", 1)
        self.commande("parle deluge | parle > /tmp/resultat", "parle", 0)
        self.commande("grep garde /tmp/resultat", "grep", 1, "08g-garde")
        self.commande("mkdir /tmp/apres", "mkdir", 1)
        depuis = self.taille()
        self.tape("parle long ; mkdir /tmp/trop\n")
        time.sleep(1)
        self.touche("esc")
        self.exige(self.attend(r"BOUCHAUD_COMMANDE_FIN nom=parle reussi=0", 3, depuis) is not None, "Échap interrompt le programme d'une ligne")
        # La suite de la ligne n'a pas eu lieu : le dossier n'existe pas encore.
        self.commande("mkdir /tmp/trop", "mkdir", 1)
        self.commande("mkdir /tmp/trop", "mkdir", 0, "08d-interrompu")
        # Une commande lente sur son fil : le bureau continue de composer.
        self.commande("ping 10.0.2.2", "ping", 1, "09-ping")
        # BOUCHAUD_CAPTURE_A_SOI_V1 : ce qu'ecrit un autre programme n'y entre pas.
        self.exige("trace du voisin" in self.texte(), "un programme voisin ecrit pendant ce temps")
        self.commande("ping 10.0.2.2 > /tmp/p", "ping", 1)
        self.commande("grep 10.0.2.2 /tmp/p", "grep", 1)
        self.commande("grep voisin /tmp/p", "grep", 0, "09b-voisin")
        # BOUCHAUD_CHAQUE_NOM_V1 : chaque nom de la ligne compte.
        self.commande("touch /tmp/n1 /tmp/n2 /tmp/n3", "touch", 1)
        self.commande("stat /tmp/n3", "stat", 1)
        self.commande("touch /tmp/n2", "touch", 1)
        self.commande("rm /tmp/n1 /tmp/n2", "rm", 1)
        # BOUCHAUD_NOMS_EN_ETOILE_V1 : une etoile vaut tous les noms qui la suivent.
        self.commande("touch /tmp/e1 /tmp/e2 \"/tmp/e 3\" /tmp/f1", "touch", 1)
        self.commande("ls /tmp/e*", "ls", 1, "09c-etoile")
        self.commande("rm /tmp/e*", "rm", 1)
        self.commande("stat /tmp/e2", "stat", 0)
        self.commande("stat \"/tmp/e 3\"", "stat", 0)
        self.commande("stat /tmp/f1", "stat", 1)
        self.commande("rm /tmp/e*", "rm", 0, "09d-aucun")
        self.commande("stat /tmp/n2", "stat", 0)
        self.commande("rm /tmp/absent /tmp/n3", "rm", 0)
        self.commande("stat /tmp/n3", "stat", 0, "09c-noms")
        self.commande("help chown", "help", 1, "10-help")
        depuis = self.taille()
        self.commande("ouvre permissions", "ouvre", 1)
        self.exige(self.attend(r"BOUCHAUD_APP_LAUNCH chemin=/bin/permissions-gui", 10, depuis) is not None, "« ouvre permissions » l'ouvre")
        time.sleep(2)
        self.capture("11-ouvert")
        x, y = int(g.group(1)), int(g.group(2))
        self.clique(x + 10, y + 300)  # a cote de Permissions, qui recouvre le reste
        time.sleep(0.5)
        self.commande("ferme permissions", "ferme", 1, "11b-ferme")
        if self.o.modele:
            self.commande("ecris une phrase sur la mer", "Assistant", 1, "12-assistant", 240)
            self.commande("et maintenant sur la montagne", "Assistant", 1, "13-assistant-suite", 120)
        else:
            self.commande("ecris une phrase sur la mer", "Assistant", 1, "12-assistant-sans-modele", 30)
        # Fermee pendant une commande : la fenetre part, le bureau et la suite restent.
        depuis = self.taille()
        self.tape("exit\n")
        self.exige(self.attend(r"client pid=\d+ termine \(code 0\)|BOUCHAUD_FENETRE_FERMEE", 10, depuis) is not None or
                   self.attend(r"GUI_SURFACE_BILAN", 5, depuis) is not None, "« exit » ferme la fenetre")
        self.exige("BOUCHAUD_COMMANDE_REFUS" not in self.texte(), "le bureau n'a refuse aucune demande de la fenetre")
        self.exige(not FATAL.search(self.texte()), "aucune panique noyau")

    def bilan(self) -> int:
        print(f"BANC_COMMANDE controles_ok={self.oks} echecs={len(self.echecs)}")
        print("BANC_COMMANDE_ECHEC " + " | ".join(self.echecs) if self.echecs else "BANC_COMMANDE_OK")
        return bool(self.echecs)


def main() -> int:
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("--boot", required=True)
    p.add_argument("--sortie", required=True)
    p.add_argument("--moteur")
    p.add_argument("--modele")
    p.add_argument("--smp", type=int, default=6)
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
