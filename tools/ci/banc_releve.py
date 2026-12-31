#!/usr/bin/env python3
"""Un morceau du noyau tombe, la machine reste (BOUCHAUD_NOYAU_RELEVE_V1).

Un demarrage par bras, une application ouverte, et une vraie panique du noyau
(`panic-test LIEU`). Dans le fil du bureau :

  simple    il repart, l'application garde sa fenetre, son processus et le clavier ;
  image     pareil quand il tenait l'image de la barre ;
  protege   une session a mot de passe revient verrouillee ;
  mort      le programme du bureau est tue : il repart, l'application reste ;
  repete    la troisieme panique ferme les fenetres, la quatrieme arrete la machine ;
  verrou    un verrou tournant tenu : la machine s'arrete, comme avant.

Ailleurs :

  usb        le fil du clavier et de la souris, en tenant son controleur : ils repondent encore ;
  reseau     le veilleur du reseau ;
  wifi       le meme, en tenant les verrous de la carte : rendus, le pilote repart ;
  programme  l'appel systeme d'une application : elle seule disparait ;
  commande   une commande tapee par la personne : elle recoit une erreur, la suivante marche ;
  service    quatre fois de suite : la machine s'arrete.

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
from banc_commande import TOUCHES  # noqa: E402
import banc_permissions  # noqa: E402
from banc_permissions import RACINE  # noqa: E402

RELEVE = r"BOUCHAUD_BUREAU_RELEVE decision=(\w+) fenetres=(\d+)"
FAITE = r"BOUCHAUD_BUREAU_RELEVE_FAITE fenetres=(\d+)"
ARRET = r"BOUCHAUD_SYSTEM_EXIT raison=panique"
BRAS = {"simple": "12000 1", "image": "12000 1 image", "protege": "30000 1", "repete": "12000 4", "verrou": "12000 1 verrou", "mort": "12000 1"}
AILLEURS = {"usb": "usb-hid 12000 1", "reseau": "net-lien 12000 1", "wifi": "wifi 12000 1", "programme": "Chute.bo 12000 1", "service": "net-lien 12000 4", "commande": "aucun"}
GENERIQUE = r"BOUCHAUD_RELEVE fil=(\S+) pid=(\d+) noyau=(\w+) decision=(\w+) domaines=(\S+)"


class Banc(banc_incident.Banc):
    def construit(self):
        if self.o.bras == "usb":
            self.materiel = ("-device", "qemu-xhci,id=xhci", "-device", "usb-kbd,bus=xhci.0", "-device", "usb-mouse,bus=xhci.0")
        super().construit()
        scen = self.sortie / "scen"
        debut = (scen / "autorun").read_text()
        subprocess.run([str(RACINE / "tools/release/build_smooth.sh"), str((scen / "bin/smooth").resolve())], cwd=RACINE, check=True, stdout=subprocess.DEVNULL)
        mdp = "session pose mdp\n" if self.o.bras == "protege" else ""
        allume = "lsusb\n" if self.o.bras == "usb" else ""
        (scen / "autorun").write_text(f"{mdp}{allume}panic-test {AILLEURS.get(self.o.bras) or ("bureau-programme " if self.o.bras == "mort" else "bureau ") + BRAS[self.o.bras]}\n{debut}")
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
        if bras in AILLEURS:
            return self.ailleurs(bras)
        if bras == "verrou":
            self.exige(self.attend(ARRET, 30) is not None, "verrou tenu : la machine s'arrete")
            self.exige(re.search(RELEVE, self.texte()) is None, "sans tenter de relever le bureau")
            return
        m = self.attend(r"BOUCHAUD_BUREAU_RING3 (tombe) .*applications=(\d+)" if bras == "mort" else RELEVE, 100)
        if bras == "mort":
            self.exige(m is not None and int(m.group(2)) >= 1 and re.search(RELEVE, self.texte()) is None, "le programme tombe, le noyau n'a pas panique")
        else:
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

    def ailleurs(self, bras: str):
        if bras == "commande":
            self.clique(260, 560)
            time.sleep(1)
            self.tape(*(TOUCHES.get(c, c) for c in "panic-test"), "ret")
        # Un programme au repos n'appelle pas le systeme : une touche le reveille.
        fin = time.monotonic() + 60
        while (m := self.attend(GENERIQUE, 2)) is None and time.monotonic() < fin:
            if bras == "programme":
                self.tape("n")
        self.exige(m is not None and m.group(4) == "Garde", f"le fil tombe et se releve ({m and m.group(0)})")
        depuis = m.start() if m else 0
        if bras == "service":
            self.exige(self.attend(ARRET, 60) is not None, "la quatrieme panique arrete la machine")
            suite = [x[3] for x in re.findall(GENERIQUE, self.texte())]
            self.exige(suite == ["Garde", "Garde", "Ferme"], f"apres trois releves ({suite})")
            return
        if bras == "programme":
            self.exige(m is not None and m.group(3) == "false", "c'est un programme qui est tombe")
            self.exige(self.attend(r'BOUCHAUD_INCIDENT application="[^"]*" pid=\d+ code=134', 15, depuis) is not None, "lui seul s'arrete")
            self.exige(self.attend(r'BOUCHAUD_NOTIFICATION titre="[^"]*arr', 10, depuis) is not None, "et la personne le sait")
        else:
            self.exige(self.attend(r'BOUCHAUD_NOTIFICATION titre="[^"]*erreur du syst', 15, depuis) is not None, "et la personne le sait")
        if bras == "commande":
            self.exige(self.attend(r"BOUCHAUD_COMMANDE_FIN nom=panic-test reussi=0", 10, depuis) is not None, "la fenetre recoit l'echec")
            time.sleep(1)
            self.tape(*(TOUCHES.get(c, c) for c in "uptime"), "ret")
            self.exige(self.attend(r"BOUCHAUD_COMMANDE_FIN nom=uptime reussi=1", 10, depuis) is not None, "et la commande suivante marche")
        if bras in ("usb", "wifi"):
            self.exige(re.search(rf"BOUCHAUD_RELEVE_VERROUS domaine={bras} rendus=[12]", self.texte()) is not None, "ses verrous sont rendus")
        if bras == "wifi":
            self.exige(self.attend(r"BOUCHAUD_RADIO releve wifi etape=", 20, depuis) is not None, "le pilote repart")
        time.sleep(1.5)
        self.capture("02-apres")
        if bras not in ("programme", "commande"):
            fin = self.taille()
            self.tape("n")
            self.exige(self.attend(r"BOUCHAUD_AVIS pid=\d+ suite=devant", 10, fin) is not None, "l'application repond encore au clavier")
        self.exige(self.attend(r"PROCESSUS|BOUCHAUD_|\[kernel\]", 20, self.taille()) is not None and re.search(ARRET, self.texte()) is None, "et la machine continue")

    def bilan(self) -> int:
        print(f"BANC_RELEVE bras={self.o.bras} controles_ok={self.oks} echecs={len(self.echecs)}" + "".join(f" | {e}" for e in self.echecs))
        return bool(self.echecs)


def main(argv: list[str]) -> int:
    choisis = [a[7:] for a in argv if a.startswith("--bras=")] or [*BRAS, *AILLEURS]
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
