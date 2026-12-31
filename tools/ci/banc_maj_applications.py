#!/usr/bin/env python3
"""BOUCHAUD_MAJ_APPLICATIONS_V1 : les applications se tiennent a jour toutes seules.

    banc_maj_applications.py --boot BIN --sortie DIR [--accel kvm]

Un vrai serveur HTTPS, le vrai agent `/bin/bo-ota`, le vrai bureau. L'application
ouverte attend ; fermee, elle est remplacee sans question et garde ses donnees ;
la version qui tombe est annulee et ne revient plus ; celle qui demande un acces
de plus attend l'accord de la personne ; celle d'un autre editeur est jetee.
Niveau de preuve : QEMU. Sortie : BANC_MAJ_APPLICATIONS_OK, ou _ECHEC (code 1).
"""
import os
import re
import subprocess
import sys
import time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import banc_reseau_sur  # noqa: E402
from banc_api_native import CIBLE  # noqa: E402
from banc_permissions import FATAL, RACINE, constante  # noqa: E402

sys.path.insert(0, str(RACINE / "tools/release"))
from signe_application import Ed25519PrivateKey, signe  # noqa: E402

CLAVIER = {"-": "6", "a": "q", "q": "a", "z": "w", "w": "z", "m": "semicolon", " ": "spc"}


class Serveur(banc_reseau_sur.Serveur):
    offerte, octets = "1.0", b""

    def repond(self, c, chemin: str) -> bool:
        corps = {"/outil/Outil.bo.version": self.offerte.encode() + b"\n", "/outil/Outil.bo": self.octets}.get(chemin)
        if corps is None:
            return super().repond(c, chemin)
        c.sendall(b"HTTP/1.1 200 OK\r\nContent-Length: %d\r\n\r\n" % len(corps) + corps)
        return True

    def prises(self, chemin: str) -> int:
        return sum(d.startswith(f"GET {chemin} ".encode()) for d in self.recu)


class Banc(banc_reseau_sur.Banc):
    def construit(self):
        self.serveur = Serveur(*self.certificats(self.sortie / "certs")["bon"])
        chaine = re.search(r'^channel *= *"(.*)"', (RACINE / "rust-toolchain.toml").read_text(), re.M).group(1)
        subprocess.run(["rustup", "target", "add", "--toolchain", chaine, CIBLE], check=False, capture_output=True)
        cible = (self.sortie / "cible").resolve()
        editeur, autre = Ed25519PrivateKey.generate(), Ed25519PrivateKey.generate()
        self.versions = {}
        for version, plus, tombe, cle in (("1.0", "", 0, editeur), ("1.1", "", 0, editeur), ("1.2", "", 1, editeur),
                                          ("1.3", "acces=cles\n", 0, editeur), ("1.4", "", 0, autre),
                                          ("1.5", "acces=cles\n", 0, editeur)):
            note = f"api=1.15\nnom=Outil\nversion={version}\n{plus}maj=https://10.0.2.2:{self.serveur.port}/outil/Outil.bo\n"
            subprocess.run(["cargo", f"+{chaine}", "build", "--release", "-q", "--locked", "--target", CIBLE, "--features", "banc-maj", "--bin", "outil-maj",
                            "--manifest-path", str(RACINE / "userland/apps/essai-natif/Cargo.toml")], check=True, cwd="/",
                           env=dict(os.environ, CARGO_TARGET_DIR=str(cible), OUTIL_NOTE=note, OUTIL_VERSION=version, **({"OUTIL_TOMBE": "1"} if tombe else {})))
            self.versions[version] = signe((cible / CIBLE / "release/outil-maj").read_bytes(), cle)
        scen = self.sortie / "scen"
        installees = scen / "home/atelier/Applications"
        for d in (installees, scen / "bin", scen / "tmp", scen / "persist/.bouchaud"):
            d.mkdir(parents=True, exist_ok=True)
        (installees / "Outil.bo").write_bytes(self.versions["1.0"])
        (installees / "Outil.bo").chmod(0o755)
        subprocess.run([str(RACINE / "tools/release/build_bo_ota.sh"), str((scen / "bin/bo-ota").resolve()), "--banc"], check=True, stdout=subprocess.DEVNULL,
                       env=dict(os.environ, BO_OTA_TARGET_DIR=str(cible), BOUCHAUD_CA_BANC_DEV=str((self.sortie / "certs/ca.der").resolve())))
        subprocess.run(["musl-gcc", "-O2", "-static-pie", "-fPIE", "-I", str(RACINE / "userland/libs/police"), "-I", str(RACINE / "userland/libs/mesures"),
                        "-o", str(scen / "bin/personnalisation-gui"), str(RACINE / "userland/apps/personnalisation/personnalisation-gui.c")], check=True)
        (scen / "garde-vm-vivante").write_text("")
        subprocess.run([str(RACINE / "tools/release/build_commande.sh"), str((scen / "bin/commande-gui").resolve())], check=True, stdout=subprocess.DEVNULL)
        (scen / "autorun").write_text("export BO_ATELIER_OUVRE=0\nexport BO_AUTOSTART_APP=/home/atelier/Applications/Outil.bo\ndesktop\n")
        self.disque = self.sortie / "disque.img"
        subprocess.run(["./mkdisk.sh", str(scen.resolve())], cwd=RACINE / "tools/userland",
                       env=dict(os.environ, IMAGE=str(self.disque.resolve())), check=True, stdout=subprocess.DEVNULL)
        lit = lambda nom: constante("src/gui/atelier/notification.rs", rf"pub const {nom}: i32 = (\d+)")  # noqa: E731
        self.bulle = lit("LARGEUR"), lit("HAUTEUR"), lit("MARGE")
        self.haut = constante("src/gui/window.rs", r"const BAR_H: usize = (\d+)")
        self.garde = constante("src/gui/atelier/question.rs", r"GARDE_MS: u64 = (\d+)") / 1000

    def offre(self, version: str) -> int:
        """L'editeur publie ; l'agent, relance dans Commande, verifie en demarrant."""
        self.serveur.octets, self.serveur.offerte = self.versions[version], version
        self.clique(400, 560)
        self.tape("ctrl-c")
        time.sleep(1)
        avant, vues = self.taille(), self.serveur.prises("/outil/Outil.bo.version")
        self.tape(*(CLAVIER.get(t, t) for t in "bo-ota"), "ret")
        self.exige(self.patiente(lambda: self.serveur.prises("/outil/Outil.bo.version") > vues), f"l'agent a regarde ({version} offerte)")
        return avant

    def presse_zone(self, g, quoi: str, depuis: int):
        """Une commande de Personnalisation, la ou elle dit etre."""
        z = self.attend(rf"PERSO_ZONE cle={quoi} x=(\d+) y=(\d+) l=(\d+) h=(\d+)", 10, depuis)
        self.exige(z is not None, f"la commande {quoi.split()[0]} est la")
        x, y, l, h = map(int, z.groups())
        time.sleep(0.8)
        self.clique(int(g.group(1)) + 1 + x + l // 2, int(g.group(2)) + 33 + y + h // 2)

    def ferme(self, titre: str):
        # Commande recouvre Outil : le lanceur le ramene devant, sans le relancer.
        if titre == "Outil":
            self.lance(titre)
            time.sleep(0.8)
        super().ferme(titre)

    def patiente(self, quoi, delai: float = 40) -> bool:
        fin = time.monotonic() + delai
        while not quoi() and time.monotonic() < fin:
            time.sleep(0.5)
        return quoi()

    def installee(self, version: str, depuis: int, quoi: str):
        self.exige(self.attend(rf'BOUCHAUD_INSTALLATION nom="Outil" version={re.escape(version)} remplace=\S+ resultat=ok', 30, depuis) is not None, quoi)

    def joue(self):
        self.exige(self.attend(r"SONDE_NATIF outil=1\.0 passages=1 ecrit=true", self.o.attente_boot) is not None, "la 1.0 est ouverte")
        time.sleep(2)
        self.offre("1.0")
        self.exige(self.serveur.prises("/outil/Outil.bo") == 0, "elle est la derniere : rien n'est telecharge")
        self.capture("1-ouverte")
        self.largeur = int((self.sortie / "1-ouverte.ppm").read_bytes()[:20].split()[1])

        avant = self.offre("1.1")
        self.exige(self.patiente(lambda: self.serveur.prises("/outil/Outil.bo") == 1), "la 1.1 est telechargee")
        time.sleep(12)
        self.exige("BOUCHAUD_INSTALLATION nom" not in self.texte()[avant:], "elle attend : l'application est ouverte")
        self.ferme("Outil")
        self.installee("1.1", avant, "fermee, elle est remplacee")
        self.exige(self.attend(r'BOUCHAUD_NOTIFICATION titre="Outil est à jour"', 5, avant) is not None, "la personne le lit")
        self.exige("PROPOSEE" not in self.texte()[avant:] and "SONDE_NATIF" not in self.texte()[avant:], "sans une question, sans s'ouvrir")
        time.sleep(0.6)
        self.capture("2-a-jour")
        avant = self.lance("Outil")
        self.exige(self.attend(r"SONDE_NATIF outil=1\.1 passages=2 ecrit=true", 20, avant) is not None, "ouverte, c'est la 1.1, avec ses donnees")
        time.sleep(1)
        self.ferme("Outil")

        avant = self.offre("1.2")
        self.installee("1.2", avant, "la 1.2 s'installe")
        avant = self.lance("Outil")
        self.exige(self.attend(r'BOUCHAUD_EPREUVE fichier="Outil\.bo" suite=annulee resultat=1\.1', 30, avant) is not None, "elle tombe : la 1.1 revient")
        time.sleep(1)
        prises = self.serveur.prises("/outil/Outil.bo")
        avant = self.offre("1.2")
        time.sleep(12)
        self.exige(self.serveur.prises("/outil/Outil.bo") == prises and "BOUCHAUD_INSTALLATION nom" not in self.texte()[avant:], "la 1.2 ne revient plus")

        avant = self.offre("1.4")
        self.exige(self.attend(r'fichier="Outil\.bo" suite=jetee raison="Une autre application', 30, avant) is not None, "d'un autre editeur : jetee")

        avant = self.offre("1.3")
        self.exige(self.attend(r'BOUCHAUD_NOTIFICATION titre="Outil 1\.3 demande un nouvel accès"', 30, avant) is not None, "un acces de plus : la personne est prevenue")
        self.capture("3-nouvel-acces")
        self.exige("BOUCHAUD_INSTALLATION nom" not in self.texte()[avant:], "et rien ne change")
        self.clique(self.largeur - self.bulle[2] - self.bulle[0] // 2, self.haut + self.bulle[2] + self.bulle[1] // 2)
        self.exige(self.attend(r'BOUCHAUD_INSTALLATION_PROPOSEE nom="Outil" version=1\.3 .*remplace=1\.1', 10, avant) is not None, "un clic montre ce qu'elle demandera")
        time.sleep(self.garde + 0.5)
        self.capture("4-proposition")
        self.repond(True)
        self.installee("1.3", avant, "la personne accepte")
        self.exige(self.attend(r"SONDE_NATIF outil=1\.3 passages=3 ecrit=true", 20, avant) is not None, "elle s'ouvre, avec ses donnees d'avant la chute")
        self.exige(self.texte()[avant:].count("demande un nouvel accès") == 1, "elle n'a ete prevenue qu'une fois")

        # La personne n'en veut plus : ni ce qui attend la fermeture, ni l'editeur interroge.
        prises, tard = self.serveur.prises("/outil/Outil.bo"), self.offre("1.5")
        self.exige(self.patiente(lambda: self.serveur.prises("/outil/Outil.bo") == prises + 1), "la 1.5 est telechargee, l'application ouverte")
        x, y, l, h = map(int, re.findall(r"BOUCHAUD_ATELIER_DEMARRER fenetres=\d+ x=(-?\d+) y=(-?\d+) w=(\d+) h=(\d+)", self.texte())[-1])
        self.clique(x + l // 2, y + h // 2)
        time.sleep(1.2)
        avant = self.taille()
        self.tape(*"perso", "ret")
        g = self.attend(r"FENETRE_GEOMETRIE x=(-?\d+) y=(-?\d+) .*titre=Personnalisation", 20, avant)
        self.exige(g is not None, "Personnalisation s'ouvre")
        self.presse_zone(g, r"page valeur=4", avant)
        self.presse_zone(g, r"maj valeur=\d+", avant)
        self.exige(self.attend(r"BOUCHAUD_PERSONNALISATION maj=0 ok=1", 10, avant) is not None, "« Les installer toutes seules » se decoche")
        self.capture("5-decochee")
        self.ferme("Personnalisation")
        time.sleep(1)
        self.ferme("Outil")
        time.sleep(12)
        self.exige("BOUCHAUD_INSTALLATION nom" not in self.texte()[tard:], "decoche avant la fermeture : la 1.5 ne s'installe pas")
        vues = self.serveur.prises("/outil/Outil.bo.version")
        self.clique(400, 560)
        self.tape("ctrl-c")
        time.sleep(1)
        self.tape(*(CLAVIER.get(t, t) for t in "bo-ota"), "ret")
        time.sleep(12)
        self.exige(self.serveur.prises("/outil/Outil.bo.version") == vues, "l'agent relance ne demande plus rien a l'editeur")
        self.exige(not FATAL.search(re.sub(r"panicked at src/outil_maj\.rs:", "", self.texte())), "aucune panique noyau")

    def bilan(self) -> int:
        print(f"BANC_MAJ_APPLICATIONS controles_ok={self.oks} echecs={len(self.echecs)}")
        print("BANC_MAJ_APPLICATIONS_ECHEC " + " | ".join(self.echecs) if self.echecs else "BANC_MAJ_APPLICATIONS_OK")
        return bool(self.echecs)


if __name__ == "__main__":
    banc_reseau_sur.Banc = Banc
    banc_reseau_sur.__doc__ = __doc__
    sys.exit(banc_reseau_sur.main())
