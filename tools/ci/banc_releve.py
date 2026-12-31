#!/usr/bin/env python3
"""Le bureau tombe, la machine reste (BOUCHAUD_BUREAU_RELEVE_V1).

Cinq demarrages, une application ouverte, et une vraie panique dans le fil du
bureau (`panic-test bureau`) :

  simple    il repart, l'application garde sa fenetre, son processus et le clavier ;
  image     pareil quand il tenait l'image de la barre ;
  protege   une session a mot de passe revient verrouillee ;
  repete    la troisieme panique ferme les fenetres, la quatrieme arrete la machine ;
  verrou    un verrou tournant tenu : la machine s'arrete, comme avant.

Niveau de preuve : QEMU (TCG ou KVM), jamais PHYSICAL.
Sortie : BANC_RELEVE_OK, ou BANC_RELEVE_ECHEC (code 1).
"""
from __future__ import annotations

import copy
import os
import re
import subprocess
import sys
import time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import banc_incident  # noqa: E402
import banc_permissions  # noqa: E402
from banc_permissions import RACINE  # noqa: E402

RELEVE = r"BOUCHAUD_BUREAU_RELEVE decision=(\w+) fenetres=(\d+)"
FAITE = r"BOUCHAUD_BUREAU_RELEVE_FAITE fenetres=(\d+)"
ARRET = r"BOUCHAUD_SYSTEM_EXIT raison=panique"
BRAS = {"simple": "12000 1", "image": "12000 1 image", "protege": "30000 1", "repete": "12000 4", "verrou": "12000 1 verrou"}


class Banc(banc_incident.Banc):
    def construit(self):
        super().construit()
        scen = self.sortie / "scen"
        debut = (scen / "autorun").read_text()
        subprocess.run([str(RACINE / "tools/release/build_smooth.sh"), str((scen / "bin/smooth").resolve())], cwd=RACINE, check=True, stdout=subprocess.DEVNULL)
        mdp = "session pose mdp\n" if self.o.bras == "protege" else ""
        (scen / "autorun").write_text(f"{mdp}panic-test bureau {BRAS[self.o.bras]}\n{debut}")
        subprocess.run(["./mkdisk.sh", str(scen.resolve())], cwd=RACINE / "tools/userland",
                       env=dict(os.environ, IMAGE=str(self.disque.resolve())), check=True, stdout=subprocess.DEVNULL)

    def ouvre_session(self, depuis: int):
        self.exige(self.attend(r"BOUCHAUD_SESSION_ECRAN raison=\w+", self.o.attente_boot, depuis) is not None, "le mot de passe est demande")
        time.sleep(1)
        self.tape(*"bonjourbleu", "ret")

    def joue(self):
        bras = self.o.bras
        if bras == "protege":
            for question in ("Nouveau secret", "Confirmez"):
                self.exige(self.attend(question, self.o.attente_boot) is not None, question)
                time.sleep(0.5)
                self.tape(*"bonjourbleu", "ret")
            self.ouvre_session(0)
        self.exige(self.attend(banc_incident.PRETE, self.o.attente_boot) is not None, "l'application est ouverte")
        time.sleep(1.5)
        self.capture("01-avant")
        if bras == "verrou":
            self.exige(self.attend(ARRET, 30) is not None, "verrou tenu : la machine s'arrete")
            self.exige(re.search(RELEVE, self.texte()) is None, "sans tenter de relever le bureau")
            return
        m = self.attend(RELEVE, 100)
        self.exige(m is not None and m.group(1) == "Garde" and int(m.group(2)) >= 1, "le bureau tombe et garde ses fenetres")
        if bras == "repete":
            self.exige(self.attend(ARRET, 40) is not None, "la quatrieme panique arrete la machine")
            suite = re.findall(RELEVE, self.texte())
            self.exige([d for d, _ in suite] == ["Garde", "Garde", "Ferme"], f"et la troisieme a ferme les fenetres ({suite})")
            return
        depuis = m.start() if m else 0
        if bras == "protege":
            self.exige(self.attend(r"BOUCHAUD_SESSION_ECRAN raison=verrouillage", 10, depuis) is not None, "la session revient verrouillee")
            time.sleep(1)
            self.capture("02-verrouillee")
            self.exige(re.search(FAITE, self.texte()) is None, "et le bureau attend le mot de passe")
            self.ouvre_session(depuis)
        self.exige(self.attend(FAITE, 20, depuis) is not None, "le bureau est revenu")
        self.exige(self.attend(r'BOUCHAUD_NOTIFICATION titre="Le bureau s\'est relanc', 5, depuis) is not None, "et il le dit")
        time.sleep(0.8)
        self.capture("03-relance")
        self.exige(self.attend(r"BOUCHAUD_SMOOTH_PRETE pid=\d+", 15, depuis) is not None, "la barre aussi")
        time.sleep(1.5)
        self.capture("04-apres")
        avant = self.taille()
        self.tape("n")
        self.exige(self.attend(r"BOUCHAUD_AVIS pid=\d+ suite=devant", 10, avant) is not None, "la meme application recoit encore le clavier")
        time.sleep(3)
        fin = self.taille()
        self.tape("n")
        self.exige("BOUCHAUD_INCIDENT application" not in self.texte()[depuis:], "aucune application n'est tombee")
        self.exige(self.attend(r"BOUCHAUD_AVIS pid=\d+ suite=devant", 10, fin) is not None and re.search(ARRET, self.texte()) is None, "et la machine continue")

    def bilan(self) -> int:
        print(f"BANC_RELEVE bras={self.o.bras} controles_ok={self.oks} echecs={len(self.echecs)}" + "".join(f" | {e}" for e in self.echecs))
        return bool(self.echecs)


def main(argv: list[str]) -> int:
    choisis = [a[7:] for a in argv if a.startswith("--bras=")] or list(BRAS)
    argv = [a for a in argv if not a.startswith("--bras=")]
    i = argv.index("--sortie") + 1
    faux = 0
    for bras in choisis:
        print(f"--- {bras}", flush=True)

        class DuBras(Banc):
            def __init__(self, o, *a, **k):
                o = copy.copy(o)
                o.bras = bras
                super().__init__(o, *a, **k)

        banc_permissions.Banc = DuBras
        ici = list(argv)
        ici[i] = str(Path(argv[i]) / bras)
        faux += bool(banc_permissions.main(ici))
    print("BANC_RELEVE_ECHEC" if faux else "BANC_RELEVE_OK")
    return int(faux != 0)


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
