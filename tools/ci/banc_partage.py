#!/usr/bin/env python3
"""Deux applications natives se parlent parce que la personne l'a voulu (BOUCHAUD_PARTAGE_V1).

`userland/apps/essai-natif/src/partage.rs`, posee sous deux noms, et Carnet. Un
texte va dans Carnet, qui n'etait pas ouvert ; un fichier prive est prete en
lecture seule, et l'autre ne peut ni l'ecrire ni elargir ce droit ; un genre que
personne ne recoit le dit ; renoncer n'envoie rien ; une application qui se tait
ne laisse pas l'autre attendre ; l'acces a Internet ne se prete pas.

Niveau de preuve : QEMU (TCG ou KVM), jamais PHYSICAL.
Sortie : BANC_PARTAGE_OK, ou BANC_PARTAGE_ECHEC (code 1).
"""
from __future__ import annotations

import os
import shutil
import subprocess
import sys
import time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import banc_api_native  # noqa: E402
import banc_permissions  # noqa: E402
from banc_api_native import Parleur, compile_essai  # noqa: E402
from banc_permissions import FATAL, RACINE, constante  # noqa: E402


class Banc(banc_api_native.Banc):
    def construit(self):
        scen = self.sortie / "scen"
        installees, livrees = scen / "home/atelier/Applications", scen / "usr/share/bouchaud/applications"
        for d in (installees, livrees, scen / "bin", scen / "tmp", scen / "persist/.bouchaud"):
            d.mkdir(parents=True, exist_ok=True)
        self.parleur = Parleur()
        self.parleur.start()
        essai = compile_essai(self.sortie / "cible", f"10.0.2.2:{self.parleur.port}", "10.0.2.2:1", "10.0.2.2:1") / "essai-partage"
        for nom in ("Alice", "Bob"):
            shutil.copy(essai, installees / f"{nom}.bo")
        shutil.copy(essai.with_name("essai-perdu"), installees / "Perdu.bo")
        subprocess.run([str(RACINE / "tools/release/build_application.sh"), str(RACINE / "userland/apps/carnet"),
                        str((livrees / "Carnet.bo").resolve())], check=True,
                       env=dict(os.environ, BO_APPLICATIONS_TARGET_DIR=str((self.sortie / "cible").resolve())))
        (scen / "garde-vm-vivante").write_text("")
        subprocess.run([str(RACINE / "tools/release/build_commande.sh"), str((scen / "bin/commande-gui").resolve())], check=True, stdout=subprocess.DEVNULL)
        (scen / "autorun").write_text("export BO_ATELIER_OUVRE=0\nexport BO_AUTOSTART_APP=/home/atelier/Applications/Alice.bo\ndesktop\n")
        self.disque = self.sortie / "disque.img"
        subprocess.run(["./mkdisk.sh", str(scen.resolve())], cwd=RACINE / "tools/userland",
                       env=dict(os.environ, IMAGE=str(self.disque.resolve())), check=True, stdout=subprocess.DEVNULL)
        self.haut = constante("src/gui/window.rs", r"const BAR_H: usize = (\d+)")
        self.garde = constante("src/gui/atelier/question.rs", r"GARDE_MS: u64 = (\d+)") / 1000

    def fini(self, attendu: str, avant: int, quoi: str, delai: float = 40):
        m = self.attend(r"PARTAGE fini=(.*)", delai, avant)
        self.exige(m is not None and m.group(1).strip() == attendu, f"{quoi} ({m and m.group(1).strip()})")

    def alice(self):
        """La ramene devant, par son nom, depuis le terminal."""
        avant = self.taille()
        self.clique(200, 560)
        time.sleep(0.5)
        self.tape(*"ouvre", "spc", *"qlice", "ret")  # clavier francais : « q » donne a
        self.exige(self.attend(r"BOUCHAUD_NATIF_DEJA_OUVERTE chemin=.*Alice", 15, avant) is not None, "Alice revient devant")
        time.sleep(1)

    def joue(self):
        self.exige(self.attend(r"PARTAGE pret", self.o.attente_boot) is not None, "Alice est ouverte")
        self.exige(self.texte().count("PARTAGE genre_faux=Err(Invalide)") == 4, "un genre mal ecrit est refuse, sans panneau")
        time.sleep(1.5)

        avant = self.taille()
        self.tape("i")
        p = self.panneau(avant, "Partager")
        self.exige(p["elements"] == 0, "un genre que personne ne recoit : aucune application proposee")
        self.capture("01-personne")
        self.largeur = int((self.sortie / "01-personne.ppm").read_bytes()[:20].split()[1])
        self.tape("esc")
        self.fini('Some(Ok("annule"))', avant, "Echap renonce")
        time.sleep(1.5)

        avant = self.taille()
        self.tape("t")
        p = self.panneau(avant, "Partager")
        self.exige(p["elements"] == 1, f"seul Carnet recoit du texte ({p['elements']})")
        self.exige("CARNET pret" not in self.texte(), "et il n'est pas ouvert")
        self.capture("02-vers-carnet")
        self.clique(*p["valider"])
        self.exige(self.attend(r'CARNET recu="2 lignes de Alice\."', 40, avant) is not None, "Carnet s'ouvre, recoit deux lignes, et sait de qui")
        self.fini('Some(Ok("Carnet"))', avant, "Alice apprend que Carnet les a prises")
        time.sleep(1)
        self.capture("03-carnet-a-recu")

        self.alice()
        avant = self.taille()
        self.tape("t")
        p = self.panneau(avant, "Partager")
        self.clique(*p["annuler"])
        self.fini('Some(Ok("annule"))', avant, "Annuler n'envoie rien")
        self.exige("CARNET recu" not in self.texte()[avant:], "et Carnet n'en sait rien")
        time.sleep(1.5)

        avant = self.taille()
        self.tape("t")
        self.clique(*self.panneau(avant, "Partager")["valider"])
        self.exige(self.attend(r'CARNET recu="2 lignes de Alice\."', 20, avant) is not None, "deja ouvert, Carnet recoit aussi")
        self.exige("CARNET pret" not in self.texte()[avant:], "sans qu'un second exemplaire s'ouvre")

        self.alice()
        avant = self.taille()
        self.tape("d")
        p = self.panneau(avant, "Partager")
        self.exige(p["elements"] == 1, "elle ne se voit pas elle-meme")
        self.clique(*p["valider"])
        self.fini('Some(Ok("Bob:bonjour:BONSOIR"))', avant, "Bob lit le fichier prete, et le meme une fois change")
        suite = self.texte()[avant:]
        self.exige('PARTAGE recu=("document", "Alice")' in suite, "Bob sait qui le lui prete")
        for geste in ("ecrire", "retailler", "elargir"):
            self.exige(f"PARTAGE {geste}=Err(Refuse)" in suite, f"prete en lecture : {geste} est refuse")

        self.alice()
        avant = self.taille()
        self.tape("s")
        self.clique(*self.panneau(avant, "Partager")["valider"])
        self.fini("Some(Err(Ferme))", avant, "Bob se tait : Alice n'attend pas", 15)
        self.alice()
        self.abandons()
        avant = self.taille()
        self.tape("r")
        self.exige(self.attend(r"BOUCHAUD_PERMISSION_DEMANDE .*permission=reseau", 20, avant) is not None, "Internet : la personne est interrogee")
        self.repond(True)
        self.clique(*self.panneau(avant, "Partager")["valider"])
        self.fini('Some(Ok("lui:Err(Refuse) moi:Ok(())"))', avant, "l'Internet d'Alice, prete a Bob, ne lui sert a rien ; a elle, si")
        self.capture("04-fin")
        self.exige(not FATAL.search(self.texte()), "aucune panique noyau")

    def abandons(self):
        """Revue de #632 : choisie, elle s'arrete avant d'ecouter. Neuf fois : une de plus que les places."""
        debut = self.taille()
        for n in range(9):
            avant = self.taille()
            self.tape("p")
            self.clique(*self.panneau(avant, "Partager")["valider"])
            # Bien avant les vingt secondes qu'Alice patiente.
            m = self.attend(r"PARTAGE fini=(.*)", 18, avant)
            if m is None or m.group(1).strip() != "Some(Err(Ferme))":
                return self.exige(False, f"abandon {n + 1} : Alice l'apprend aussitot ({m and m.group(1).strip()})")
            time.sleep(1.2)
        self.exige(self.texte()[debut:].count("BOUCHAUD_PARTAGE_ABANDONNE") == 9, "neuf partages abandonnes : Alice l'apprend, la place se rend")
        avant = self.taille()
        self.tape("t")
        self.clique(*self.panneau(avant, "Partager")["valider"])
        self.exige(self.attend(r'CARNET recu="2 lignes de Alice\."', 20, avant) is not None, "et Carnet recoit encore")
        self.alice()

    def bilan(self) -> int:
        print(f"BANC_PARTAGE controles_ok={self.oks} echecs={len(self.echecs)}")
        print("BANC_PARTAGE_ECHEC " + " | ".join(self.echecs) if self.echecs else "BANC_PARTAGE_OK")
        return bool(self.echecs)


if __name__ == "__main__":
    banc_permissions.Banc = Banc
    sys.exit(banc_permissions.main(sys.argv[1:]))
