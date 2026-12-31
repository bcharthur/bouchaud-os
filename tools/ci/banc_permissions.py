#!/usr/bin/env python3
"""Permissions par application dans le vrai bureau (BOUCHAUD_PERMISSIONS_V1).

Une application telechargee (`permissions-probe`) essaie d'ouvrir un document,
Internet et les cles USB, par la porte et par des detours (lien, renommage,
programme complice, script, message contrefait). La personne repond a la souris,
puis change d'avis dans /bin/permissions-gui. Les reponses deja au disque sont
relues ; leur survie a un vrai redemarrage se juge sur la machine.

Niveau de preuve : QEMU (TCG ou KVM), jamais PHYSICAL.
Sortie : BANC_PERMISSIONS_OK, ou BANC_PERMISSIONS_ECHEC (code 1).
"""
from __future__ import annotations

import argparse
import os
import re
import select
import shutil
import socket
import subprocess
import sys
import tempfile
import threading
import time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from banc_bureau_ring3_entrees import FATAL, Moniteur  # noqa: E402
from banc_bureau_utilisable import Banc as BancUtilisable  # noqa: E402

RACINE = Path(__file__).resolve().parents[2]
EACCES = "-13"
# `src/gui/atelier/question.rs`, barre du haut de `window::BAR_H`.
QUESTION = (460, 178)


def constante(fichier: str, motif: str) -> int:
    return int(re.search(motif, (RACINE / fichier).read_text(encoding="utf-8")).group(1))


class Parleur(threading.Thread):
    """Serveur de l'hote : envoie sans arret, et dit quand le client part."""

    def __init__(self):
        super().__init__(daemon=True)
        self.ecoute = socket.create_server(("127.0.0.1", 0))
        self.port = self.ecoute.getsockname()[1]
        self.coupe = threading.Event()

    def run(self):
        client, _ = self.ecoute.accept()
        try:
            while True:
                client.sendall(b"x")
                if select.select([client], [], [], 0.1)[0] and not client.recv(16):
                    break
        except OSError:
            pass
        self.coupe.set()


class Banc(BancUtilisable):
    def construit(self):
        b, scen = self.sortie / "bin", self.sortie / "scen"
        appli = scen / "home/atelier/Applications/Essai"
        for d in (b, scen / "bin", appli, scen / "home/atelier/Documents", scen / "media", scen / "persist/.bouchaud"):
            d.mkdir(parents=True, exist_ok=True)
        cc = ["musl-gcc", "-O2", "-static-pie", "-fPIE"]
        subprocess.run(cc + ["-I", str(RACINE / "userland/libs/police"), "-I", str(RACINE / "userland/libs/mesures"),
                             "-o", str(scen / "bin/permissions-gui"),
                             str(RACINE / "userland/apps/permissions/permissions-gui.c")], check=True)
        subprocess.run(cc + ["-o", str(scen / "bin/permissions-probe"),
                             str(RACINE / "tools/userland/permissions-probe.c")], check=True)
        shutil.copy(scen / "bin/permissions-probe", appli / "programme")
        (appli / "AppRun").write_text("#!/bin/permissions-probe\n")
        (appli / "AppRun").chmod(0o755)
        self.parleur = Parleur()
        self.parleur.start()
        (appli / "port").write_text(str(self.parleur.port))
        (scen / "home/atelier/Documents/journal-intime.txt").write_text("prive\n")
        copie = scen / "home/atelier/.avant/Autre.bo/donnees"
        copie.mkdir(parents=True)
        (copie / "lignes").write_text("prive\n")
        # Une application au nom long, deja decidee : elle doit s'afficher et se relire.
        autre = scen / "home/atelier/Applications/Un jeu au nom vraiment tres long pour une liste"
        autre.mkdir()
        shutil.copy("/bin/true", autre / "programme")
        (scen / "persist/.bouchaud/permissions").write_text("PERMISSIONS1\n+--+ Un jeu au nom vraiment tres long pour une liste\n")
        (scen / "garde-vm-vivante").write_text("")
        (scen / "autorun").write_text(getattr(self, "amorce", "") + "/bin/permissions-probe temoin\nexport BO_ATELIER_OUVRE=17\nexport BO_AUTOSTART_APP=/home/atelier/Applications/Essai/programme\ndesktop\n")
        self.disque = self.sortie / "disque.img"
        subprocess.run(["./mkdisk.sh", str(scen)], cwd=RACINE / "tools/userland",
                       env=dict(os.environ, IMAGE=str(self.disque)), check=True, stdout=subprocess.DEVNULL)
        self.haut = constante("src/gui/window.rs", r"const BAR_H: usize = (\d+)")
        self.garde = constante("src/gui/atelier/question.rs", r"GARDE_MS: u64 = (\d+)") / 1000

    def demarre(self):
        self.socket = tempfile.mktemp(prefix="bo-perm-", suffix=".sock")
        accel = ["-enable-kvm", "-cpu", "host"] if self.o.accel == "kvm" else ["-cpu", "max"]
        self.qemu = subprocess.Popen(
            ["qemu-system-x86_64", *accel, "-drive", f"format=raw,file={self.o.boot}",
             "-drive", f"format=raw,file={self.disque}", "-m", "2048", "-smp", str(self.o.smp),
             *getattr(self, "materiel", ()), "-display", "none", "-no-reboot", "-nic", f"user,model={getattr(self.o, 'carte', 'e1000')}{getattr(self, 'renvois', '')}",
             "-monitor", f"unix:{self.socket},server,nowait", "-serial", f"file:{self.log}"],
            stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        self.mon = Moniteur(self.socket)

    # --- gestes ----------------------------------------------------------------
    def sonde(self, nom: str, delai: float = 30, depuis: int = 0) -> str | None:
        m = self.attend(rf"SONDE_PERM {nom}=(-?\d+)", delai, depuis)
        return m.group(1) if m else None

    def tape(self, *touches: str):
        for t in touches:
            self.mon.cmd(f"sendkey {t}")
            time.sleep(0.12)

    def refuse(self, nom: str, quoi: str, attendu: str = EACCES):
        r = self.sonde(nom)
        self.exige(r == attendu, f"{quoi} ({nom}={r})")

    def repond(self, permettre: bool, trop_tot: bool = False):
        """Clique « Permettre » ou « Refuser » de la question, au milieu de l'ecran."""
        x0 = (self.largeur - QUESTION[0]) // 2
        x = x0 + QUESTION[0] - 18 - 64 - (0 if permettre else 140)
        y = self.haut + 18 + QUESTION[1] - 16 - 16
        if not trop_tot:
            time.sleep(self.garde + 1.0)
        self.clique(x, y)

    def interrupteur(self, permission: str, depuis: int):
        m = re.findall(rf"PERMISSIONS_BOUTON application=(\d+) permission={permission} etat=\d x=(\d+) y=(\d+)", self.texte())
        # L'application Essai est la seule dont la sonde parle : son numero vient du releve.
        essai = [b for b in m if b[0] == self.numero][-1]
        self.clique(self.ox + int(essai[1]), self.oy + int(essai[2]))
        return self.attend(rf"PERMISSIONS_DEMANDE application={self.numero} permission={permission}", 10, depuis)

    # --- scenario ----------------------------------------------------------------
    def joue(self):
        self.exige(self.attend(r"PERMISSIONS_RELEVE applications=2", self.o.attente_boot) is not None,
                   "l'application Permissions s'ouvre et montre les deux applications installees")
        g = self.attend(r"FENETRE_GEOMETRIE x=(-?\d+) y=(-?\d+) w=\d+ h=\d+ .*titre=Permissions", 10)
        q = self.attend(r'BOUCHAUD_PERMISSION_DEMANDE application="Essai" permission=fichiers', 30)
        self.exige(q is not None, "ouvrir un document pose la question")
        if not g or not q:
            return
        self.ox, self.oy = int(g.group(1)) + 1, int(g.group(2)) + 33
        self.refuse("temoin", "le systeme lit le document : le banc mesure bien quelque chose", "1")
        self.refuse("script_seul", "le script d'une application, lance seul, ne le lit pas", "0")
        self.exige(self.sonde("libre", 5) == "0", "elle ecrit chez elle sans rien demander")
        self.refuse("registre", "elle ne peut pas ecrire le registre des permissions")
        self.refuse("releve", "elle ne lit pas ce qui concerne les autres")
        self.exige(self.attend(r"BOUCHAUD_PERMISSION_ACTION acceptee=0", 5) is not None, "un message contrefait n'accorde rien")
        time.sleep(1.2)
        self.capture("01-question")
        self.largeur = int((self.sortie / "01-question.ppm").read_bytes()[:20].split()[1])
        self.repond(False)
        self.refuse("document_1", "refuse par la personne : le document reste ferme")
        for nom, quoi in (("document_2", "le refus tient sans reposer la question"), ("dossier", "le dossier aussi est ferme"),
                          ("cree", "rien n'y est cree"), ("efface", "rien n'y est efface"), ("renomme", "rien n'en sort"),
                          ("lien_dur", "ni par un lien dur"), ("lien", "ni par un lien symbolique"), ("detour", "ni par un chemin detourne")):
            self.refuse(nom, quoi)
        self.refuse("complice", "un programme du systeme lance par elle n'ouvre rien de plus", "0")
        self.refuse("script", "un script de l'application non plus", "0")
        demandes = len(re.findall(r"BOUCHAUD_PERMISSION_DEMANDE .*permission=fichiers", self.texte()))
        self.exige(demandes == 1, f"une seule question pour tout cela ({demandes})")

        self.exige(self.attend(r'BOUCHAUD_PERMISSION_DEMANDE application="Essai" permission=reseau', 20) is not None, "Internet : une autre question")
        time.sleep(0.8)
        self.capture("02-reseau")
        self.repond(True)
        self.refuse("prise", "permis par la personne : la prise s'ouvre", "0")
        r = self.sonde("joint")
        self.exige(r is not None and r != EACCES, f"et la connexion n'est pas refusee par le systeme (joint={r})")
        self.refuse("local", "une prise locale ne demande rien", "0")

        self.exige(self.attend(r'BOUCHAUD_PERMISSION_DEMANDE application="Essai" permission=cles', 20) is not None, "cles USB : une troisieme question")
        debut = time.monotonic()
        r = self.sonde("cles", 90)
        self.exige(r == EACCES and time.monotonic() - debut > 20, f"sans reponse, c'est non (cles={r})")
        self.exige(self.attend(r'BOUCHAUD_NOTIFICATION titre="Essai : acc\S+ refus', 5) is not None, "et la personne en est prevenue")
        time.sleep(1)
        self.capture("03-sans-reponse")

        # Changer d'avis dans l'application Permissions.
        lignes = re.findall(r"PERMISSIONS_BOUTON application=(\d+) permission=(\w+) etat=(\d) x=\d+ y=\d+ nom=(\w+)", self.texte())
        self.numero = next(n for n, _, _, nom in lignes if nom == "Essai")
        autres = {p: e for n, p, e, _ in lignes if n != self.numero}
        self.exige(autres == {"reseau": "1", "fichiers": "2", "cles": "2", "graphique": "1"},
                   f"les reponses du disque sont relues ({autres})")
        self.clique(self.ox + 60, self.oy + 480)
        time.sleep(0.6)
        avant = self.taille()
        self.exige(self.interrupteur("fichiers", avant) is not None, "l'interrupteur des fichiers repond")
        # BOUCHAUD_QUESTION_SCELLEE_V1 : donner un acces se confirme sur le panneau du noyau.
        time.sleep(0.8)
        self.exige("permise=1" not in self.texte()[avant:], "le clic seul n'accorde rien")
        self.repond(True)
        self.exige(self.sonde("suivi_document", 15, avant) == "0", "le document s'ouvre des que la personne le permet")
        time.sleep(1.5)
        self.capture("04-permis")
        self.refuse("garde_avant", "l'application garde le document ouvert", "1")
        self.refuse("projection_avant", "et projete en memoire", "0")
        # Revue de #632 : la copie d'avant vaut les donnees privees dont elle vient.
        for nom, quoi in (("copie_lue", "la copie des donnees d'une autre ne se lit pas"), ("copie_changee", "ne se change pas"),
                          ("copie_dossier", "ne se parcourt pas"), ("copie_deplacee", "et ne se deplace pas")):
            self.refuse(nom, quoi)
        self.refuse("flux_avant", "une connexion recoit des donnees", "1")
        self.refuse("envoi_avant", "une prise UDP envoie", "1")
        avant = self.taille()
        self.interrupteur("reseau", avant)
        self.exige(self.sonde("suivi_reseau", 15, avant) == EACCES, "Internet retire : meme la prise deja ouverte ne joint plus personne")
        r = self.sonde("envoi_apres", 15, avant)
        self.exige(r is not None and int(r) < 0, f"elle n'envoie plus rien non plus (envoi_apres={r})")
        r = self.sonde("flux_apres", 15, avant)
        self.exige(r is not None and int(r) <= 0, f"la connexion etablie est coupee (flux_apres={r})")
        self.exige(self.parleur.coupe.wait(20), "et l'autre cote la voit fermee")
        self.exige(self.sonde("attente_avant", 5) == "0", "un programme attendait un datagramme")
        r = self.sonde("attente_apres", 15, avant)
        self.exige(r == "1000", f"le retrait met fin a son attente (attente_apres={r})")
        avant = self.taille()
        self.interrupteur("fichiers", avant)
        self.exige(self.sonde("suivi_document", 15, avant) == EACCES, "les fichiers retires se referment aussitot")
        self.exige(self.sonde("garde_apres", 15, avant) == "0", "le document reste ouvert ne donne plus rien")
        self.exige(self.sonde("projection_apres", 15, avant) == "11", "sa projection en memoire a disparu")
        self.clique(self.ox + 860 - 60, self.oy + 31)
        time.sleep(1.8)
        self.capture("05-journal")
        self.exige(self.attend(r"BOUCHAUD_PERMISSIONS_(ENREGISTREES|NON_ENREGISTREES)", 10) is not None, "les reponses partent vers le disque")
        self.exige(not FATAL.search(self.texte()), "aucune panique noyau")

    def bilan(self) -> int:
        print(f"BANC_PERMISSIONS controles_ok={self.oks} echecs={len(self.echecs)}")
        if self.echecs:
            print("BANC_PERMISSIONS_ECHEC " + " | ".join(self.echecs))
            return 1
        print("BANC_PERMISSIONS_OK")
        return 0


def main(argv):
    ap = argparse.ArgumentParser()
    ap.add_argument("--boot", required=True)
    ap.add_argument("--sortie", default="target/permissions-bureau")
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
    finally:
        banc.arrete()
    return banc.bilan()


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
