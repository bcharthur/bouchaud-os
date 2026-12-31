#!/usr/bin/env python3
"""Une application tombe : la personne l'apprend, et la rouvre (BOUCHAUD_INCIDENT_V1).

`userland/apps/essai-natif/src/chute.rs` panique, touche a la page zero, rend une
erreur, ou finit normalement, selon la touche. Le bureau reste debout, une
notification dit laquelle s'est arretee, un clic la rouvre, et
`diagnostic incidents` dit pourquoi, avec ses dernieres lignes. Une fermeture
voulue ne dit rien. Et une application qu'on a laissee derriere previent
(BOUCHAUD_AVIS_V1) : signee par le systeme, bornee, un clic la ramene ; Permissions
la fait taire, elle seule, et lui rend la parole.

Niveau de preuve : QEMU (TCG ou KVM), jamais PHYSICAL.
Sortie : BANC_INCIDENT_OK, ou BANC_INCIDENT_ECHEC (code 1).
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
import banc_api_native  # noqa: E402
import banc_permissions  # noqa: E402
from banc_api_native import compile_essai  # noqa: E402
from banc_permissions import FATAL, RACINE, constante  # noqa: E402

PRETE = r"CHUTE prete"


class Banc(banc_api_native.Banc):
    def construit(self):
        scen = self.sortie / "scen"
        installees = scen / "home/atelier/Applications"
        for d in (installees, scen / "bin", scen / "tmp", scen / "persist/.bouchaud"):
            d.mkdir(parents=True, exist_ok=True)
        shutil.copy(compile_essai(self.sortie / "cible", "10.0.2.2:1", "10.0.2.2:1", "10.0.2.2:1") / "essai-chute", installees / "Chute.bo")
        subprocess.run(["musl-gcc", "-O2", "-static-pie", "-fPIE", "-I", str(RACINE / "userland/libs/police"), "-I", str(RACINE / "userland/libs/mesures"),
                        "-o", str(scen / "bin/permissions-gui"), str(RACINE / "userland/apps/permissions/permissions-gui.c")], check=True)
        # Le widget des radios, sous la premiere bulle.
        subprocess.run(["sh", "userland/apps/visuels/construit.sh", str((scen / "bin/visuels-widgets").resolve())], cwd=RACINE, check=True)
        shutil.copytree(RACINE / "assets/visuels/polices", scen / "usr/share/visuels/polices", dirs_exist_ok=True)
        (scen / "garde-vm-vivante").write_text("")
        subprocess.run([str(RACINE / "tools/release/build_commande.sh"), str((scen / "bin/commande-gui").resolve())], check=True, stdout=subprocess.DEVNULL)
        (scen / "autorun").write_text("export BO_ATELIER_OUVRE=0\nexport BO_AUTOSTART_APP=/home/atelier/Applications/Chute.bo\ndesktop\n")
        self.disque = self.sortie / "disque.img"
        subprocess.run(["./mkdisk.sh", str(scen.resolve())], cwd=RACINE / "tools/userland",
                       env=dict(os.environ, IMAGE=str(self.disque.resolve())), check=True, stdout=subprocess.DEVNULL)
        lit = lambda nom: constante("src/gui/atelier/notification.rs", rf"pub const {nom}: i32 = (\d+)")  # noqa: E731
        self.bulle = (lit("LARGEUR"), lit("HAUTEUR"), lit("MARGE"), constante("src/gui/window.rs", r"const BAR_H: usize = (\d+)"))

    def tombe(self, touche: str, code: int) -> int:
        """Fait tomber l'application. Rend la position au journal d'avant sa chute."""
        time.sleep(0.8)
        avant = self.taille()
        self.tape(touche)
        self.exige(self.attend(rf'BOUCHAUD_INCIDENT application="Chute" pid=\d+ code={code} ', 20, avant) is not None, f"« {touche} » : sa fin est constatee (code {code})")
        self.exige(self.attend(r'BOUCHAUD_NOTIFICATION titre="Chute s\'est arr\S+"', 5, avant) is not None, "et annoncee")
        return avant

    def previent(self):
        avant = self.taille()
        self.tape("n")
        self.exige(self.attend(r"BOUCHAUD_AVIS pid=\d+ suite=devant", 10, avant) is not None, "devant la personne, elle ne derange pas")
        self.tape("t")
        time.sleep(1)
        self.clique(200, 560)  # le terminal, derriere
        # Ni son retournement de texte ni sa ligne cachee ; le nom vient du systeme.
        self.exige(self.attend(r'BOUCHAUD_NOTIFICATION titre="Chute" detail="Le the est pret"', 15, avant) is not None, "derriere, elle previent, sous son nom")
        time.sleep(1.2)
        self.capture("01b-avis")
        suites = re.findall(r"BOUCHAUD_AVIS pid=\d+ suite=(ok|trop)", self.texte()[avant:])
        self.exige(suites == ["ok"] * 3 + ["trop"] * 3, f"trois avis, pas davantage ({' '.join(suites)})")
        _, hauteur, marge, haut = self.bulle
        self.exige("BOUCHAUD_VISUELS_WIDGETS_AFFICHES" in self.texte(), "le widget des radios est dessous")
        self.clique(self.largeur - 246, haut + marge + hauteur // 2)  # juste au-dessus du Bluetooth
        self.exige(self.attend(r"BOUCHAUD_AVIS_OUVERT titre=Chute", 5, avant) is not None, "un clic la ramene")
        time.sleep(1.5)
        self.exige("REGLAGE " not in self.texte()[avant:], "et ne touche pas le Bluetooth, dessous")
        self.capture("01c-ramenee")
        avant = self.taille()
        self.tape("n")
        self.exige(self.attend(r"BOUCHAUD_AVIS pid=\d+ suite=devant", 10, avant) is not None, "et c'est elle qui recoit le clavier")
        time.sleep(7)  # les bulles s'en vont

    def regle_avis(self, montres: int):
        """Ouvre Permissions depuis le terminal et bascule les avis de Chute."""
        avant = self.taille()
        self.tape(*"ouvre", "spc", *"per", "semicolon", *"issions", "ret")
        g = self.attend(r"FENETRE_GEOMETRIE x=(-?\d+) y=(-?\d+) w=\d+ h=\d+ .*titre=Permissions", 20, avant)
        b = self.attend(rf"PERMISSIONS_AVIS application=\d+ montres={1 - montres} x=(\d+) y=(\d+) nom=Chute\b", 10, avant)
        self.exige(bool(g and b), "Permissions montre l'interrupteur de ses avis")
        if not (g and b):
            return
        time.sleep(1)
        self.clique(int(g.group(1)) + 1 + int(b.group(1)), int(g.group(2)) + 33 + int(b.group(2)))
        self.exige(self.attend(rf"PERMISSIONS_AVIS application=\d+ montres={montres} ", 10, avant) is not None, f"un clic le bascule (montres={montres})")
        time.sleep(0.5)
        self.capture(f"04-avis-{montres}")
        self.clique(int(g.group(1)) + 16, int(g.group(2)) + 16)  # le bouton rouge
        self.exige(self.attend(r"FENETRE_FERMEE titre=Permissions", 10, avant) is not None, "Permissions se ferme")

    def tais_toi(self):
        self.regle_avis(0)
        avant = self.taille()
        self.tape(*"ouvre", "spc", *"chute", "ret")
        self.exige(self.attend(PRETE, 20, avant) is not None, "l'application se rouvre")
        time.sleep(1)
        self.tape("t")
        time.sleep(1)
        self.clique(200, 560)
        self.exige(self.attend(r"(?:BOUCHAUD_AVIS pid=\d+ suite=muette[\s\S]*?){6}", 15, avant) is not None, "elle parle six fois")
        time.sleep(1)
        self.exige("BOUCHAUD_NOTIFICATION" not in self.texte()[avant:], "personne ne l'entend")
        self.tape(*"fer", "semicolon", "e", "spc", *"chute", "ret")
        self.exige(self.attend(r"FENETRE_FERMEE titre=Chute", 10, avant) is not None, "« ferme chute » la ferme")
        self.regle_avis(1)

    def rouvre(self, depuis: int):
        time.sleep(0.8)
        largeur, hauteur, marge, haut = self.bulle
        self.clique(self.largeur - marge - largeur // 2, haut + marge + hauteur // 2)
        self.exige(self.attend(PRETE, 20, depuis) is not None, "un clic sur la notification la rouvre")

    def joue(self):
        self.exige(self.attend(PRETE, self.o.attente_boot) is not None, "l'application est ouverte")
        time.sleep(1)
        self.capture("01-ouverte")
        self.largeur = int((self.sortie / "01-ouverte.ppm").read_bytes()[:20].split()[1])
        self.previent()
        avant = self.tombe("p", 134)
        time.sleep(0.8)
        self.capture("02-panique")
        self.rouvre(avant)
        self.rouvre(self.tombe("s", 139))
        avant = self.tombe("e", 1)
        self.exige("3 fois en un jour" in self.texte()[avant:], "a la troisieme fois, elle le dit")
        self.rouvre(avant)

        # Une fin voulue n'est pas un incident.
        time.sleep(1)
        avant = self.taille()
        self.tape("f")
        self.exige(self.attend(r"FENETRE_FERMEE titre=Chute", 10, avant) is not None, "« f » : elle finit d'elle-meme")
        time.sleep(1.5)
        self.exige("BOUCHAUD_INCIDENT" not in self.texte()[avant:] and "BOUCHAUD_NOTIFICATION" not in self.texte()[avant:], "et personne n'est derange")

        # Le terminal, reste seul, raconte.
        avant = self.taille()
        self.tape(*"diqgnostic", "spc", *"incidents", "ret")  # clavier francais : « q » donne a
        time.sleep(2)
        self.capture("03-raconte")
        self.exige(self.attend(r"BOUCHAUD_INCIDENTS_ENREGISTRES|BOUCHAUD_INCIDENTS_NON_ENREGISTRES raison=", 5) is not None, "le registre est ecrit, ou dit pourquoi non")
        self.tais_toi()
        # La seule panique attendue est la sienne, a sa ligne.
        self.exige(not FATAL.search(re.sub(r"panicked at src/chute\.rs:", "", self.texte())), "aucune panique noyau")

    def bilan(self) -> int:
        print(f"BANC_INCIDENT controles_ok={self.oks} echecs={len(self.echecs)}")
        print("BANC_INCIDENT_ECHEC " + " | ".join(self.echecs) if self.echecs else "BANC_INCIDENT_OK")
        return bool(self.echecs)


if __name__ == "__main__":
    banc_permissions.Banc = Banc
    sys.exit(banc_permissions.main(sys.argv[1:]))
