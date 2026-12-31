#!/usr/bin/env python3
"""Installer une application d'un double-clic (BOUCHAUD_INSTALLATION_V1).

    banc_installation.py --boot BIN --sortie DIR [--accel kvm]

Le vrai bureau et le vrai Fichiers, a la souris : un `.bo` telecharge propose de
s'installer, « Annuler » n'installe rien, la mise a jour du meme editeur garde
les donnees, un autre editeur est refuse, et la version deja la s'ouvre.
Sortie : BANC_INSTALLATION_OK, ou BANC_INSTALLATION_ECHEC (code 1).
"""
import os
import re
import shutil
import subprocess
import sys
import time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import banc_permissions  # noqa: E402
from banc_permissions import FATAL, QUESTION, RACINE, constante  # noqa: E402

sys.path.insert(0, str(RACINE / "tools/release"))
from signe_application import Ed25519PrivateKey, signe  # noqa: E402

CIBLE = "x86_64-unknown-linux-musl"
ZONE = (774, 440)
# Apres les trois dossiers personnels, dans l'ordre des noms.
PREMIERE, SUIVANTE, AUTRE, RATEE = 3, 4, 5, 6
COLONNES = 5


LANCEMENT = re.compile(r"BOUCHAUD_APP_LAUNCH chemin=/persist/Applications/Outil\.bo pid=(\d+)\b")


def motif_trame(pid: str) -> str:
    return rf"BOUCHAUD_ATELIER_CLIENT_PREMIERE_TRAME pid={pid} titre=(?:Outil)? [1-9]\d*x[1-9]\d*\b"


class Banc(banc_permissions.Banc):
    def construit(self):
        scen = self.sortie / "scen"
        personnel = scen / "persist/home/root"
        for d in (scen / "bin", scen / "tmp", personnel, scen / "persist/.bouchaud"):
            d.mkdir(parents=True, exist_ok=True)
        subprocess.run([str(RACINE / "tools/release/build_fichiers.sh"), str((scen / "bin/fichiers-gui").resolve())], check=True)
        subprocess.run([str(RACINE / "tools/release/build_commande.sh"), str((scen / "bin/commande-gui").resolve())], check=True)
        chaine = re.search(r'^channel *= *"(.*)"', (RACINE / "rust-toolchain.toml").read_text(), re.M).group(1)
        cible = (self.sortie / "cible").resolve()
        subprocess.run(["cargo", f"+{chaine}", "build", "--release", "-q", "--locked", "--target", CIBLE, "--bin", "outil1", "--bin", "outil2", "--bin", "outil3",
                        "--manifest-path", str(RACINE / "userland/apps/essai-natif/Cargo.toml")], check=True, cwd="/",
                       env=dict(os.environ, CARGO_TARGET_DIR=str(cible)))
        un, deux, self.trois = ((cible / CIBLE / "release" / n).read_bytes() for n in ("outil1", "outil2", "outil3"))
        autorun = self.prepare(scen, un, deux)
        subprocess.run(["musl-gcc", "-O2", "-static-pie", "-fPIE", "-I", str(RACINE / "userland/libs/police"), "-I", str(RACINE / "userland/libs/mesures"),
                        "-o", str(scen / "bin/permissions-gui"), str(RACINE / "userland/apps/permissions/permissions-gui.c")], check=True)
        (scen / "garde-vm-vivante").write_text("")
        (scen / "autorun").write_text("export BO_ATELIER_OUVRE=1\n" + autorun)
        self.disque = self.sortie / "disque.img"
        subprocess.run(["./mkdisk.sh", str(scen.resolve())], cwd=RACINE / "tools/userland",
                       env=dict(os.environ, IMAGE=str(self.disque.resolve())), check=True, stdout=subprocess.DEVNULL)
        lit = lambda nom: constante("src/gui/atelier/notification.rs", rf"pub const {nom}: i32 = (\d+)")  # noqa: E731
        self.bulle = lit("LARGEUR"), lit("HAUTEUR"), lit("MARGE")
        self.haut = constante("src/gui/window.rs", r"const BAR_H: usize = (\d+)")
        self.garde = constante("src/gui/atelier/question.rs", r"GARDE_MS: u64 = (\d+)") / 1000

    def geometrie(self, titre: str) -> list[int]:
        g = re.findall(rf"FENETRE_GEOMETRIE x=(-?\d+) y=(-?\d+) w=(\d+) h=(\d+) fermer_x=(\d+) fermer_y=(\d+) titre={titre}\b", self.texte())
        return list(map(int, g[-1]))

    def double(self, rang: int) -> int:
        """Double-clic sur le fichier `rang` de la grille de Fichiers."""
        x, y, w, h, _, _ = self.geometrie("Fichiers")
        x0, y0 = x + (w - ZONE[0]) // 2, y + h - ZONE[1] - 2
        self.clique(x0 + 10, y0 + ZONE[1] - 10)  # la barre d'etat : la ramene devant, et rien d'autre
        time.sleep(0.5)
        self.mon.va(x0 + 240 + 104 * (rang % COLONNES), y0 + 91 + 100 * (rang // COLONNES))
        time.sleep(0.4)
        avant = self.taille()
        for bouton in (1, 0, 1, 0):
            self.mon.cmd(f"mouse_button {bouton}")
            time.sleep(0.06)
        return avant

    def proposee(self, depuis: int, version: str, remplace: str, quoi: str):
        self.exige(self.attend(rf'BOUCHAUD_INSTALLATION_PROPOSEE nom="Outil" version={re.escape(version)} editeur="sign.e [0-9a-f]{{4}}" remplace={re.escape(remplace)}', 10, depuis) is not None, quoi)
        time.sleep(self.garde + 0.5)

    def ferme(self, dessous: bool = False):
        if dessous:  # Fichiers, clique en dernier, la recouvre
            self.mon.cmd("sendkey alt-tab")
            time.sleep(1)
        # Elle ecrit sa ligne de console AVANT de dessiner : fermee la, elle n'aurait
        # rien prouve, et le systeme garderait la version d'avant (avec raison).
        # Le titre modifiable peut etre vide pendant la livraison. Relier
        # le chemin, le titre annonce a l'ouverture et la trame au MEME pid.
        debut = getattr(self, "fin_precedente", 0)
        lancement = list(LANCEMENT.finditer(self.texte(), debut))[-1]
        pid = lancement[1]
        trame = self.attend(motif_trame(pid), 20, lancement.end())
        prete = re.search(rf"APP_GUI_PRETE titre=Outil pid={pid}\b", self.texte()[debut:])
        self.exige(trame is not None and prete is not None,
                   "sa premiere image est a l'ecran")
        self.fin_precedente = self.taille()
        g = self.geometrie("Outil")
        self.clique(g[4], g[5])
        time.sleep(1.5)

    def prepare(self, scen, un: bytes, deux: bytes) -> str:
        """Pose les fichiers du scenario ; rend la fin de l'autorun."""
        personnel = scen / "persist/home/root"
        editeur, autre = Ed25519PrivateKey.generate(), Ed25519PrivateKey.generate()
        # Comme un telechargement : sans bit d'execution.
        for nom, octets in (("Outil (1).bo", signe(un, editeur)), ("Outil (2).bo", signe(deux, editeur)), ("Outil (3).bo", signe(deux, autre)),
                            ("Outil (4).bo", signe(self.trois, editeur))):
            (personnel / nom).write_bytes(octets)
            (personnel / nom).chmod(0o644)
        # « Telechargements » est un lien sur une machine installee : le suivre.
        (personnel / "Outil (1).bo").rename(scen / "tmp/un.bo")
        # L'archive de demarrage ignore les liens : un programme le pose.
        source = self.sortie / "lie.c"
        source.write_text('#include <unistd.h>\nint main(void) { return symlink("/tmp/un.bo", "/persist/home/root/Outil (1).bo"); }\n')
        subprocess.run(["musl-gcc", "-O2", "-static-pie", "-fPIE", "-o", str(scen / "bin/lie"), str(source)], check=True)
        return "/bin/lie\ndesktop\n"

    def joue(self):
        self.exige(self.attend(r"APP_GUI_PRETE titre=Fichiers", self.o.attente_boot) is not None, "Fichiers s'ouvre sur le dossier personnel")
        time.sleep(2.5)
        self.capture("1-fichiers")
        self.largeur = int((self.sortie / "1-fichiers.ppm").read_bytes()[:20].split()[1])
        avant = self.double(PREMIERE)
        self.proposee(avant, "1.0", "-", "un double-clic propose d'installer, en disant l'editeur")
        self.capture("2-installer")
        self.repond(False)
        time.sleep(1.5)
        self.exige("BOUCHAUD_INSTALLATION nom" not in self.texte()[avant:] and "BOUCHAUD_NATIF" not in self.texte()[avant:], "« Annuler » : rien d'installe, rien de lance")
        avant = self.double(PREMIERE)
        self.proposee(avant, "1.0", "-", "la proposition revient")
        self.repond(True)
        self.exige(self.attend(r'BOUCHAUD_INSTALLATION nom="Outil" version=1\.0 remplace=- resultat=ok', 20, avant) is not None, "installee, et sur le disque")
        self.exige(self.attend(r"BOUCHAUD_NATIF .*version=1\.0 .*image=\S*/Applications/Outil\.bo", 10, avant) is not None
                   and self.attend(r"SONDE_NATIF outil=1\.0 passages=1 ecrit=true", 10, avant) is not None, "elle s'ouvre, confinee, avec un dossier a elle")
        time.sleep(1)
        self.capture("3-installee")
        avant = self.double(SUIVANTE)
        self.proposee(avant, "1.1", "1.0", "la version suivante se propose en mise a jour")
        self.capture("4-mettre-a-jour")
        self.repond(True)
        self.exige(self.attend(r"BOUCHAUD_NOTIFICATION titre=.Fermez d'abord Outil", 10, avant) is not None, "ouverte, elle ne se remplace pas")
        self.ferme(dessous=True)
        avant = self.double(SUIVANTE)
        self.proposee(avant, "1.1", "1.0", "fermee, la mise a jour revient")
        self.repond(True)
        self.exige(self.attend(r"SONDE_NATIF outil=1\.1 passages=2 ecrit=true", 20, avant) is not None, "a jour, elle retrouve ses donnees")
        self.exige('BOUCHAUD_EPREUVE fichier="Outil.bo" suite=commence' in self.texte()[avant:], "la version d'avant est gardee")
        avant = self.taille()
        self.ferme()
        self.exige(self.attend(r'BOUCHAUD_EPREUVE fichier="Outil.bo" suite=reussie', 10, avant) is not None, "elle a marche : la copie s'en va")
        avant = self.double(AUTRE)
        self.exige(self.attend(r"BOUCHAUD_NOTIFICATION titre=.* detail=.Une autre application s'appelle d", 10, avant) is not None, "un autre editeur ne la remplace pas")
        self.capture("5-autre-editeur")
        avant = self.double(SUIVANTE)
        self.exige(self.attend(r"SONDE_NATIF outil=1\.1 passages=3", 15, avant) is not None
                   and "INSTALLATION_PROPOSEE" not in self.texte()[avant:], "deja installee, elle s'ouvre sans rien demander")
        avant = self.double(SUIVANTE)
        self.exige(self.attend(r"BOUCHAUD_NATIF_DEJA_OUVERTE chemin=\S*/Outil\.bo", 10, avant) is not None
                   and "BOUCHAUD_APP_LAUNCH" not in self.texte()[avant:], "deja ouverte, elle revient devant au lieu de se dedoubler")
        self.ferme()
        self.ratee()
        self.desinstalle()

    def ratee(self):
        """BOUCHAUD_EPREUVE_V1 : la mise a jour tombe, la version d'avant revient avec ses donnees."""
        avant = self.double(RATEE)
        self.proposee(avant, "1.2", "1.1", "une version 1.2 se propose")
        self.repond(True)
        self.exige(self.attend(r"SONDE_NATIF outil=1\.2 gache=true", 20, avant) is not None, "elle s'ouvre et reecrit ses donnees")
        # Revue de #632 : un reste de copie, et le retour arriere figeait le systeme.
        self.reste_de_copie()
        self.exige(self.attend(r'BOUCHAUD_INCIDENT application="Outil" .*code=134', 15, avant) is not None, "puis tombe")
        self.exige(self.attend(r'BOUCHAUD_EPREUVE fichier="Outil.bo" suite=annulee resultat=1\.1', 15, avant) is not None, "la 1.1 reprend sa place")
        self.exige(self.attend(r'BOUCHAUD_NOTIFICATION titre="Outil : mise', 5, avant) is not None
                   and len(re.findall(r'BOUCHAUD_NOTIFICATION titre="Outil', self.texte()[avant:].split("suite=annulee")[1])) == 1, "la personne le lit, une seule fois")
        time.sleep(1)
        self.capture("5b-annulee")
        largeur, hauteur, marge = self.bulle
        avant = self.taille()
        self.clique(self.largeur - marge - largeur // 2, self.haut + marge + hauteur // 2)
        self.exige(self.attend(r"SONDE_NATIF outil=1\.1 passages=4 ecrit=true", 20, avant) is not None, "un clic la rouvre, avec ses donnees d'avant")
        time.sleep(1)
        self.ferme()

    def reste_de_copie(self):
        self.ouvre_par_nom("c", "o", "semicolon", "semicolon", "q", "n", "d", "e")
        time.sleep(2)
        touches = {"/": "shift-dot", ".": "shift-comma", "-": "6", "a": "q", "m": "semicolon", " ": "spc", "A": "shift-q", "O": "shift-o"}
        avant = self.taille()
        self.tape(*(touches.get(t, t) for t in "cp /tmp/un.bo /persist/Applications/.installe-Outil.bo"), "ret")
        self.exige(self.attend(r"BOUCHAUD_COMMANDE_FIN nom=cp reussi=1", 15, avant) is not None, "une copie inachevee traine a cote d'elle")
        g = self.geometrie("Bouchaud Commande")
        self.clique(g[4], g[5])
        time.sleep(1)
        g = self.geometrie("Outil")
        self.clique(g[0] + g[2] // 2, g[1] + g[3] - 30)
        time.sleep(0.5)
        self.tape("x")

    def ouvre_par_nom(self, *touches: str):
        x, y, l, h = map(int, re.findall(r"BOUCHAUD_ATELIER_DEMARRER fenetres=\d+ x=(-?\d+) y=(-?\d+) w=(\d+) h=(\d+)", self.texte())[-1])
        self.clique(x + l // 2, y + h // 2)
        time.sleep(1.2)
        self.tape(*touches)
        time.sleep(0.8)
        self.tape("ret")

    def desinstalle(self):
        """BOUCHAUD_DESINSTALLATION_V1 : application, donnees et acces partent ensemble, sur confirmation."""
        x, y, l, h = map(int, re.findall(r"BOUCHAUD_ATELIER_DEMARRER fenetres=\d+ x=(-?\d+) y=(-?\d+) w=(\d+) h=(\d+)", self.texte())[-1])
        self.clique(x + l // 2, y + h // 2)
        time.sleep(1.2)
        self.tape("p", "e", "r", "semicolon", "i")  # clavier francais : « m »
        time.sleep(0.8)
        avant = self.taille()
        self.tape("ret")

        def bouton(sure: int, depuis: int):
            return self.attend(rf"PERMISSIONS_RETRAIT application=\d+ sure={sure} x=(\d+) y=(\d+) nom=Outil\b", 15, depuis)

        b = bouton(0, avant)
        self.exige(b is not None, "Permissions propose de la desinstaller")
        time.sleep(1)
        g = self.geometrie("Permissions")
        ou = g[0] + 1 + int(b.group(1)), g[1] + 33 + int(b.group(2))
        avant = self.taille()
        self.clique(*ou)
        self.exige(bouton(1, avant) is not None and "PERMISSIONS_RETRAIT_DEMANDE" not in self.texte()[avant:], "un premier clic ne fait que demander confirmation")
        time.sleep(0.7)
        self.capture("6-desinstaller")
        self.clique(*ou)
        self.exige(self.attend(r"BOUCHAUD_DESINSTALLATION application=.Outil. durable=1", 15, avant) is not None, "desinstallee, et le disque l'a note")
        time.sleep(1.5)
        self.capture("7-desinstallee")
        self.clique(g[4], g[5])
        time.sleep(1.5)
        avant = self.double(AUTRE)
        self.proposee(avant, "1.1", "-", "son nom est libre : l'autre editeur peut s'installer")
        self.repond(True)
        self.exige(self.attend(r"SONDE_NATIF outil=1\.1 passages=1 ecrit=true", 20, avant) is not None, "et ne trouve aucune donnee de la premiere")

    def bilan(self) -> int:
        # La seule panique attendue est celle de la version ratee.
        self.exige(not FATAL.search(re.sub(r"panicked at src/outil3\.rs:", "", self.texte())), "aucune panique noyau")
        print(f"BANC_INSTALLATION controles_ok={self.oks} echecs={len(self.echecs)}")
        if self.echecs:
            print("BANC_INSTALLATION_ECHEC " + " | ".join(self.echecs))
            return 1
        print("BANC_INSTALLATION_OK")
        return 0


if __name__ == "__main__":
    banc_permissions.Banc = Banc
    sys.exit(banc_permissions.main(sys.argv[1:]))
