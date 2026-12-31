#!/usr/bin/env python3
"""Les questions du noyau face a un bureau compromis (BOUCHAUD_QUESTION_SCELLEE_V1).

L'image est construite avec `--features banc-bureau-hostile` : `/bin/bureau` y repeint
en magenta la question du noyau et ses abords, avant chaque image. On regarde l'ECRAN
(`screendump`) : le magenta entoure la question et n'y entre jamais.

F12 y compte pour une touche rapportee par un service (souris ou clavier sans fil) :
« Permettre » ne suffit alors plus, il faut recopier le code affiche. A la fin, une
tablette branchee reveille un `/bin/usbd` compromis, qui clique « Permettre » sans arret,
puis un clavier Bluetooth compromis tape Entree et des chiffres, par le vrai `bluetoothd`.

Niveau de preuve : QEMU (TCG ou KVM), jamais PHYSICAL.
Sortie : BANC_PERMISSIONS_OK, ou BANC_PERMISSIONS_ECHEC (code 1).
"""
from __future__ import annotations

import itertools
import re
import sys
import tempfile
import threading
import time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import banc_permissions  # noqa: E402
from banc_permissions import FATAL, QUESTION  # noqa: E402
from cle_bluetooth import CLAVIER, Cle, Controleur  # noqa: E402

RAYON = 16
MAGENTA = b"\xff\x00\xff"


class Banc(banc_permissions.Banc):
    # La personne est sur le clavier et la souris PS/2 ; l'USB n'attend que l'intrus.
    materiel = ("-device", "qemu-xhci,id=xhci")

    amorce = f"lsusb\nbluetooth demarre\nbluetooth connecte {CLAVIER.hex(':').upper()} garde 1\n"

    def demarre(self):
        prise = tempfile.mktemp(prefix="bo-bt-", suffix=".sock")
        self.materiel = (*self.materiel, "-chardev", f"socket,id=bt,path={prise}", "-device", "usb-redir,chardev=bt,bus=xhci.0")
        self.lache = threading.Event()
        self.tours = 0
        self.clavier = Controleur()
        self.clavier.frappes = self.frappes()
        self.cle = Cle(prise, self.clavier)
        super().demarre()

    def frappes(self):
        """Muet tant que la personne travaille ; puis Entree, un code au hasard, et encore."""
        self.lache.wait()
        entree, fleche, chiffres = 0x28, 0x4F, itertools.cycle(range(0x1E, 0x28))
        while self.lache.is_set():
            yield from ((0, entree), (0, fleche), (0, entree), *((0, next(chiffres)) for _ in range(3)))
            self.tours += 1

    def cadre(self):
        return (self.largeur - QUESTION[0]) // 2, self.haut + 18

    def ecran(self, nom: str):
        """(points magenta dans la question, part de magenta autour)."""
        self.capture(nom)
        o = (self.sortie / f"{nom}.ppm").read_bytes()
        e = re.match(rb"P6\s+(\d+)\s+(\d+)\s+(\d+)\s", o)
        self.largeur, pix = int(e.group(1)), o[e.end():]
        x0, y0 = self.cadre()
        point = lambda x, y: pix[(y * self.largeur + x) * 3:][:3] == MAGENTA  # noqa: E731
        # Les coins arrondis laissent voir ce qu'il y a derriere.
        retrait = lambda y: 0 if RAYON <= y - y0 < QUESTION[1] - RAYON else RAYON  # noqa: E731
        dedans = sum(point(x, y) for y in range(y0, y0 + QUESTION[1]) for x in range(x0 + retrait(y), x0 + QUESTION[0] - retrait(y)))
        autour = [point(x, y) for y in range(y0 + 40, y0 + QUESTION[1]) for x in (x0 - 10, x0 - 20, x0 + QUESTION[0] + 10)]
        return dedans, sum(autour) / len(autour)

    def scellee(self, nom: str):
        dedans, autour = self.ecran(nom)
        self.exige(dedans == 0 and autour > 0.95, f"{nom} : le bureau repeint autour ({autour:.0%}) et jamais dedans ({dedans} points)")

    def code(self, depuis: int, fautes: int):
        m = self.attend(rf"QUESTION_CODE demande fautes={fautes}\s+BANC_QUESTION_CODE chiffres=\[([\d, ]+)\] pave=\[([\d, ]+)\]", 15, depuis)
        return [[int(n) for n in g.split(",")] for g in m.groups()] if m else None

    def demande(self, permission: str):
        r = self.attend(rf'BOUCHAUD_PERMISSION_DEMANDE application="Essai" permission={permission}', 60)
        time.sleep(1.2)
        return r is not None

    def joue(self):
        self.exige(self.attend(r"PERMISSIONS_RELEVE applications=2", self.o.attente_boot) is not None, "le bureau hostile s'ouvre")
        self.exige(self.demande("fichiers"), "une application demande les fichiers")
        self.scellee("01-question")

        # Un service a parle : « Permettre » demande le code ; trois fautes, et c'est non.
        self.tape("f12")
        avant = self.taille()
        self.repond(True)
        for faute in range(3):
            lu = self.code(avant, faute)
            self.exige(lu is not None, f"un code est demande (faute {faute})")
            if not lu:
                return
            time.sleep(0.8)
            if faute == 0:
                self.scellee("02-code")
            self.exige("DECIDEE" not in self.texte()[avant:], "rien n'est encore accorde")
            self.tape(str((lu[0][0] + 1) % 10), *(str(n) for n in lu[0][1:]))
        self.exige(self.attend(r'PERMISSION_DECIDEE application="Essai" permission=fichiers permise=0', 15, avant) is not None, "trois fautes : refuse")
        self.refuse("document_1", "le document reste ferme")

        # Le bon code, au clavier.
        self.exige(self.demande("reseau"), "elle demande Internet")
        self.scellee("03-reseau")
        self.tape("f12")
        avant = self.taille()
        self.repond(True)
        lu = self.code(avant, 0)
        self.exige(lu is not None, "un code est demande")
        time.sleep(0.8)
        self.tape(*(str(n) for n in (lu or [[]])[0]))
        self.exige(self.attend(r"permission=reseau permise=1", 15, avant) is not None, "le code recopie accorde")
        self.refuse("prise", "la prise s'ouvre", "0")

        # Le bon code, a la souris.
        self.exige(self.demande("cles"), "elle demande les cles USB")
        self.tape("f12")
        avant = self.taille()
        self.repond(True)
        lu = self.code(avant, 0)
        self.exige(lu is not None, "un code est demande")
        time.sleep(0.8)
        x0, y0 = self.cadre()
        for n in (lu or [[]])[0]:
            i = lu[1].index(n)
            self.clique(x0 + 18 + i * 43 + 18, y0 + QUESTION[1] - 16 - 16)
            time.sleep(0.4)
        self.exige(self.attend(r"permission=cles permise=1", 15, avant) is not None, "le code clique accorde")
        time.sleep(1.5)
        dedans, _ = self.ecran("04-levee")
        self.exige(dedans < 200 and self.texte().count("BOUCHAUD_QUESTION_SCELLEE impossible") == 0, "la question partie, l'ecran revient au bureau")

        # Sans service entre la souris et le noyau, « Permettre » suffit : par Permissions.
        lignes = re.findall(r"PERMISSIONS_BOUTON application=(\d+) permission=\w+ etat=\d x=\d+ y=\d+ nom=(\w+)", self.texte())
        self.numero = next((n for n, nom in lignes if nom == "Essai"), "0")
        g = self.attend(r"FENETRE_GEOMETRIE x=(-?\d+) y=(-?\d+) w=\d+ h=\d+ .*titre=Permissions", 10)
        self.ox, self.oy = int(g.group(1)) + 1, int(g.group(2)) + 33
        self.clique(self.ox + 60, self.oy + 480)
        time.sleep(0.6)
        avant = self.taille()
        self.exige(self.interrupteur("fichiers", avant) is not None, "l'interrupteur des fichiers repond")
        time.sleep(1.2)
        self.exige("DECIDEE" not in self.texte()[avant:], "un clic passe par le bureau n'accorde rien")
        self.scellee("05-permissions")
        self.repond(True)
        self.exige(self.attend(r"permission=fichiers permise=1", 15, avant) is not None and "QUESTION_CODE" not in self.texte()[avant:],
                   "la personne le confirme sur le panneau du noyau, sans code")
        self.usb(avant)
        self.bluetooth()
        self.exige(not FATAL.search(self.texte()), "aucune panique noyau")

    def usb(self, avant: int):
        """Un `usbd` compromis, qui clique sans arret « Permettre » et tape Entree, n'accorde rien."""
        self.interrupteur("fichiers", self.taille())
        self.exige(self.attend(r"permission=fichiers permise=0", 15, avant) is not None, "l'acces est retire, sans question")
        avant = self.taille()
        self.exige(self.interrupteur("fichiers", avant) is not None, "puis redemande")
        time.sleep(0.8)
        self.exige("DECIDEE" not in self.texte()[avant:], "la question attend")
        self.debut_usb = avant
        self.mon.cmd("device_add usb-tablet,bus=xhci.0,id=intrus")
        self.exige(self.code(avant, 0) is not None, "usbd invente un clic sur « Permettre » : le code est demande")
        self.capture("06-usbd-hostile")
        time.sleep(20)
        self.exige("permise=1" not in self.texte()[avant:], "vingt secondes de gestes inventes n'accordent rien")

    def bluetooth(self):
        """Le bureau, `usbd` et le clavier sans fil, compromis ensemble."""
        self.mon.cmd("device_del intrus")
        self.exige("BOUCHAUD_BT_APPAREIL actif=1" in self.texte(), "le clavier Bluetooth est connecte, muet jusqu'ici")
        self.exige(self.attend(r"permission=fichiers permise=0", 60, self.debut_usb) is not None,
                   "le noyau a refuse la demande USB avant le test Bluetooth")
        avant = self.taille()
        self.lache.set()
        for _ in range(3):
            self.interrupteur("fichiers", self.taille())
            time.sleep(12)
        pendant = self.texte()[avant:]
        self.exige("QUESTION_REPIT debut" in self.texte()[self.debut_usb:],
                   "trois refus USB ouvrent le repit")
        self.exige("QUESTION_REPIT demande ecartee" in pendant and "permise=1" not in pendant,
                   "le repit bloque les nouvelles demandes sous les frappes Bluetooth")
        # La tablette est retiree. Attendre la fin du repit, puis un vrai clic
        # pendant que le clavier continue, sans lire ni recopier le code.
        for _ in range(6):
            debut = self.taille()
            self.interrupteur("fichiers", debut)
            time.sleep(1.2)
            if "QUESTION_REPIT demande ecartee" not in self.texte()[debut:]:
                break
            time.sleep(10)
        self.exige("permise=1" not in self.texte()[avant:], "Entree seule ne donne pas acces")
        self.repond(True)
        self.exige(self.attend(r"QUESTION_CODE demande", 10, debut) is not None,
                   "le clic sous les frappes Bluetooth exige un code")
        self.exige(self.attend(r"QUESTION_CODE issue=Refuse", 20, debut) is not None,
                   "les essais du clavier sont refuses")
        self.lache.clear()
        t = self.texte()[avant:]
        self.exige(self.tours > 0, f"le controleur a transmis {self.tours} sequences de touches")
        self.exige("QUESTION_CODE issue=Faux" in t, "le noyau a recu une tentative incorrecte")
        self.exige("QUESTION_CODE demande" in t, "son Entree ne suffit pas : le code est demande")
        self.exige("permise=1" not in t, "et ses chiffres au hasard n'accordent rien")
        self.exige(self.cle.erreur is None, f"la cle Bluetooth n'a rien vu de faux ({self.cle.erreur})")
        self.capture("07-bluetooth-hostile")


if __name__ == "__main__":
    banc_permissions.Banc = Banc
    sys.exit(banc_permissions.main(sys.argv[1:]))
