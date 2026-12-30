#!/usr/bin/env python3
"""L'Assistant fait ce qu'on lui demande, apres accord (BOUCHAUD_ASSISTANT_AGIT_V1).

La phrase tapee devient un geste ; le SYSTEME pose la question ; « Annuler » ne
change rien, « Faire » le fait ; une question ordinaire va au modele ; et ce que
le modele repond (ici un faux moteur qui ecrit « Éteins l'ordinateur ») ne
declenche rien.

  tools/ci/banc_assistant_agit.py --boot BOOT --sortie DOSSIER [--accel kvm]

Sans modele ni Internet : c'est le bureau qui est eprouve, pas l'esprit du
modele (`banc_assistant.py`). Niveau de preuve : QEMU, jamais PHYSICAL.
"""
from __future__ import annotations

import os
import re
import shutil
import subprocess
import sys
import time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import banc_permissions  # noqa: E402
from banc_bureau_ring3_entrees import FATAL  # noqa: E402

RACINE = Path(__file__).resolve().parents[2]
APP = RACINE / "userland/apps/assistant"
# Le clavier du bureau est francais, celui de QEMU ne l'est pas.
TOUCHES = {" ": "spc", "a": "q", "q": "a", "z": "w", "w": "z", "m": "semicolon", "4": "shift-4", "0": "shift-0", "?": "shift-m"}


class Banc(banc_permissions.Banc):
    def construit(self):
        scen = self.sortie / "scen"
        shutil.rmtree(scen, ignore_errors=True)
        for d in ("bin", "usr/share/assistant", "home/atelier/.assistant"):
            (scen / d).mkdir(parents=True, exist_ok=True)
        gui = ["-I", str(RACINE / "userland/libs/police"), "-I", str(RACINE / "userland/libs/mesures")]
        for source, cible in ((APP / "assistant-gui.c", "assistant-gui"), (APP / "faux-moteur.c", "assistant-moteur"),
                              (RACINE / "userland/apps/calculatrice/calculatrice-gui.c", "calculatrice-gui")):
            subprocess.run(["musl-gcc", "-O2", "-static-pie", "-fPIE", *gui, "-o", str(scen / "bin" / cible), str(source)], check=True)
        for f in ("assistant.liste", "consigne.txt", "fiches.txt"):
            shutil.copy(APP / f, scen / "usr/share/assistant" / f)
        (scen / "home/atelier/.assistant/luth-2-2b-q4km.gguf").write_text("pas un modele\n")
        (scen / "garde-vm-vivante").write_text("")
        (scen / "autorun").write_text("export BO_ATELIER_OUVRE=18\ndesktop\n")
        self.disque = self.sortie / "disque.img"
        subprocess.run(["./mkdisk.sh", str(scen)], cwd=RACINE / "tools/userland",
                       env=dict(os.environ, IMAGE=str(self.disque)), check=True, stdout=subprocess.DEVNULL)

    def ecrit(self, phrase: str) -> int:
        avant = self.taille()
        self.tape(*(TOUCHES.get(c, c) for c in phrase), "ret")
        return avant

    def suite(self, code: int, avant: int, quoi: str):
        self.exige(self.attend(rf"ASSISTANT_GESTE_SUITE code={code}\b", 15, avant) is not None, quoi)

    def joue(self):
        self.haut = banc_permissions.constante("src/gui/window.rs", r"const BAR_H: usize = (\d+)")
        self.garde = banc_permissions.constante("src/gui/atelier/question.rs", r"GARDE_MS: u64 = (\d+)") / 1000
        self.exige(self.attend(r"ASSISTANT_PRET", self.o.attente_boot) is not None, "l'Assistant est pret")
        time.sleep(2)
        self.capture("01-pret")
        self.largeur = int((self.sortie / "01-pret.ppm").read_bytes()[:20].split()[1])

        a = self.ecrit("passe le bureau en mode clair")
        self.suite(1, a, "« passe le bureau en mode clair » : le systeme demande l'accord")
        time.sleep(1.2)
        self.capture("02-question")
        self.repond(False)
        self.suite(4, a, "« Annuler » le dit a l'Assistant")
        self.exige("BOUCHAUD_ASSISTANT_GESTE fini" not in self.texte()[a:], "et rien n'a ete execute")

        a = self.ecrit("passe le bureau en mode clair")
        self.suite(1, a, "la meme demande repose la question")
        time.sleep(0.2)
        self.tape("ret")
        time.sleep(1.2)
        self.exige("accord=" not in self.texte()[a:], "Entree n'y repond pas : la souris seule")
        self.repond(True)
        self.suite(2, a, "« Faire » le fait")
        self.exige(re.search(r"BOUCHAUD_ASSISTANT_GESTE fini code=0", self.texte()[a:]) is not None, "la commande a reussi")
        time.sleep(1.5)
        self.capture("03-fait")

        a = self.ecrit("bonjour")
        self.suite(0, a, "une conversation va au modele")
        self.exige(self.attend(r"ASSISTANT_REPONSE octets=\d+", 15, a) is not None, "qui repond")
        time.sleep(2)
        self.capture("04-modele")
        self.exige("BOUCHAUD_ASSISTANT_GESTE" not in self.texte()[a:], "« Éteins l'ordinateur », ecrit par le modele, ne declenche rien")

        a = self.ecrit("supprime notes.txt")
        self.suite(0, a, "effacer un fichier n'est pas a sa portee")
        self.exige(self.attend(r"ASSISTANT_REPONSE octets=\d+", 15, a) is not None, "le modele repond")

        a = self.ecrit("ouvre la calculatrice")
        self.suite(2, a, "« ouvre la calculatrice » se fait sans question")
        self.exige(self.attend(r"FENETRE_GEOMETRIE .*titre=Calculatrice|BOUCHAUD_APP_LAUNCH chemin=/bin/calculatrice-gui", 20, a) is not None, "la Calculatrice s'ouvre")
        time.sleep(1.5)
        self.capture("05-calculatrice")
        self.exige(not re.search(r"ASSISTANT_PANNE", self.texte()), "aucune panne")
        self.exige(not FATAL.search(self.texte()), "aucune panique noyau")

    def bilan(self) -> int:
        print(f"BANC_ASSISTANT_AGIT controles_ok={self.oks} echecs={len(self.echecs)}")
        print("BANC_ASSISTANT_AGIT_ECHEC " + " | ".join(self.echecs) if self.echecs else "BANC_ASSISTANT_AGIT_OK")
        return bool(self.echecs)


if __name__ == "__main__":
    banc_permissions.Banc = Banc
    sys.exit(banc_permissions.main(sys.argv[1:]))
