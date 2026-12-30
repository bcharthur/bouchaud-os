#!/usr/bin/env python3
"""Une cle d'editeur volee est retiree par le systeme (BOUCHAUD_CLE_RETIREE_V1).

    banc_cle_retiree.py --boot BIN --sortie DIR [--accel kvm]

« Outil » 1.0 est installee et a des donnees ; le systeme vient d'apprendre que
sa cle a fui, et quelle cle la remplace. Le vrai bureau, a la souris : ni elle ni
un fichier signe de la cle volee ne s'ouvre ; un autre editeur ne prend pas sa
place ; la version signee de la nouvelle cle la met a jour et retrouve ses donnees.
Cette nouvelle cle signe deux fois (BOUCHAUD_EDITEUR_PQ_V1) : ensuite, une seule des
deux signatures ne suffit plus. Sans OpenSSL >= 3.5, cette partie est NOT_RUN.
Sortie : BANC_CLE_RETIREE_OK, ou BANC_CLE_RETIREE_ECHEC (code 1).
"""
import re
import sys
import time

import banc_installation
from banc_installation import Ed25519PrivateKey, banc_permissions, signe
from banc_permissions import FATAL
from fabrique_release import openssl_sait_mldsa
from signe_application import neuve_pq, publique

NOTICE = r"BOUCHAUD_NOTIFICATION titre=.* detail=.%s"
RETIREE = NOTICE % r"La cl. qui le signe a .t. retir"
# Dans l'ordre des noms, apres les trois dossiers personnels.
MEME, VOLEE, AUTRE, PERDUE, NOUVELLE, DEGRADEE = 3, 4, 5, 6, 7, 8


class Banc(banc_installation.Banc):
    def prepare(self, scen, un, deux):
        volee, suivante, autre, perdue = (Ed25519PrivateKey.generate() for _ in range(4))
        persist = scen / "persist"
        self.pq = openssl_sait_mldsa()
        seconde = self.sortie / "seconde.pem" if self.pq else None
        if seconde:
            neuve_pq(seconde)
        for i, (octets, cle, pq) in enumerate(((un, volee, None), (deux, volee, None), (deux, autre, None), (deux, perdue, None),
                                               (deux, suivante, seconde), (deux + b"\0", suivante, None))):
            (persist / f"home/root/Outil ({i + 1}).bo").write_bytes(signe(octets, cle, pq))
        # Telle que la laisse une installation, puis trois ouvertures.
        for chemin, octets in (("Applications/Outil.bo", signe(un, volee)), (".donnees/Outil.bo/passages", b"\x03"),
                               (".bouchaud/permissions", f"PERMISSIONS1\n?+?? Outil.bo\n= cle:{publique(volee).hex()} Outil.bo\n".encode())):
            (persist / chemin).parent.mkdir(parents=True, exist_ok=True)
            (persist / chemin).write_bytes(octets)
            (persist / chemin).chmod(0o755)
        liste = scen / "usr/share/bouchaud/editeurs-retires"
        liste.parent.mkdir(parents=True)
        liste.write_text(f"# banc\n{publique(volee).hex()} {publique(suivante).hex()}\n{publique(perdue).hex()}\n")
        return "/persist/Applications/Outil.bo\necho AVANT_BUREAU_FINI\ndesktop\n"

    def joue(self):
        self.exige(self.attend(r"BOUCHAUD_CLES_RETIREES nombre=2 illisibles=0", self.o.attente_boot) is not None, "le systeme lit sa liste avant la premiere application")
        self.exige(self.attend(r"AVANT_BUREAU_FINI", 30) is not None, "un script lance l'application avant le bureau")
        avant_bureau = self.texte().split("AVANT_BUREAU_FINI")[0]
        self.exige("BOUCHAUD_CLE_RETIREE_REFUSEE" in avant_bureau and "SONDE_NATIF" not in avant_bureau, "elle est deja refusee")
        self.exige(self.attend(r"APP_GUI_PRETE titre=Fichiers", 60) is not None, "Fichiers s'ouvre")
        time.sleep(2.5)
        self.capture("1-fichiers")
        self.largeur = int((self.sortie / "1-fichiers.ppm").read_bytes()[:20].split()[1])

        def refuse(rang: int, motif: str, quoi: str):
            avant = self.double(rang)
            vu = self.attend(motif, 10, avant)
            time.sleep(0.5)
            self.exige(vu is not None and "INSTALLATION_PROPOSEE" not in self.texte()[avant:] and "BOUCHAUD_NATIF " not in self.texte()[avant:], quoi)
            time.sleep(1)

        refuse(MEME, RETIREE, "le fichier deja installe, signe de la cle volee, ne s'ouvre plus")
        self.capture("2-retiree")
        refuse(VOLEE, RETIREE, "un fichier neuf signe de la cle volee n'est pas propose")
        refuse(PERDUE, RETIREE + r".*n'en a pas donn. d'autre", "une cle retiree sans remplacante ne vaut rien non plus")
        refuse(AUTRE, NOTICE % "Une autre application s'appelle d", "un autre editeur ne profite pas du retrait")
        self.lanceur()
        self.exige(self.attend(r"BOUCHAUD_PERMISSIONS_LUES applications=1", 10) is not None, "l'editeur retenu avant le retrait est connu")
        avant = self.double(NOUVELLE)
        self.proposee(avant, "1.1", "1.0", "la version signee de la nouvelle cle est une mise a jour")
        self.capture("3-mise-a-jour")
        self.repond(True)
        self.exige(self.attend(r"BOUCHAUD_EDITEUR_NOUVELLE_CLE chemin=\S*/Applications/Outil\.bo", 20, avant) is not None, "le systeme retient la nouvelle cle")
        self.exige(self.attend(r"SONDE_NATIF outil=1\.1 passages=4 ecrit=true", 20, avant) is not None, "elle retrouve les donnees")
        self.exige(self.attend(rf"BOUCHAUD_EDITEUR signee={1 + self.pq} ", 1, avant) is not None, "elle porte deux signatures" if self.pq else "elle est signee")
        if not self.pq:
            print("  NOT_RUN seconde signature : OpenSSL >= 3.5 requis")
            return
        time.sleep(1.5)
        self.ferme()
        refuse(DEGRADEE, NOTICE % "Une autre application s'appelle d", "sans sa seconde signature, la meme cle ne suffit plus")
        self.capture("4-degradee")

    def lanceur(self):
        x, y, l, h = map(int, re.findall(r"BOUCHAUD_ATELIER_DEMARRER fenetres=\d+ x=(-?\d+) y=(-?\d+) w=(\d+) h=(\d+)", self.texte())[-1])
        self.clique(x + l // 2, y + h // 2)
        time.sleep(1.2)
        self.tape("o", "u", "t", "i", "l")
        time.sleep(0.8)
        avant = self.taille()
        self.tape("ret")
        self.exige(self.attend(RETIREE, 10, avant) is not None and "BOUCHAUD_NATIF " not in self.texte()[avant:], "installee, elle ne s'ouvre plus du lanceur, et on dit pourquoi")
        time.sleep(1)

    def bilan(self) -> int:
        self.exige(not FATAL.search(self.texte()), "aucune panique noyau")
        print(f"BANC_CLE_RETIREE controles_ok={self.oks} echecs={len(self.echecs)}")
        print("BANC_CLE_RETIREE_ECHEC " + " | ".join(self.echecs) if self.echecs else "BANC_CLE_RETIREE_OK")
        return 1 if self.echecs else 0


if __name__ == "__main__":
    banc_permissions.Banc = Banc
    sys.exit(banc_permissions.main(sys.argv[1:]))
