#!/usr/bin/env python3
"""Une application native dans le vrai bureau (BOUCHAUD_API_NATIVE_V1).

Un seul fichier, `Applications/Essai.bo`, porte le programme et son manifeste
(`userland/apps/essai-natif`). Il essaie d'abord tout ce que POSIX permet, puis
fait son travail avec `bo::Folder`, `File`, `Network`, `Stream`, `Channel` et
`Window`. Le MEME source compile sans manifeste sert de temoin : ce qui echoue
dans l'un et reussit dans l'autre, c'est le manifeste qui l'a ferme. La personne
accorde puis retire les acces, et l'application finit par une faute memoire.
Enfin Carnet (`userland/apps/carnet`), une vraie application, s'ouvre depuis le
lanceur, garde ses lignes et ne pose de question que pour copier dans Documents.

Niveau de preuve : QEMU (TCG ou KVM), jamais PHYSICAL.
Sortie : BANC_API_NATIVE_OK, ou BANC_API_NATIVE_ECHEC (code 1).
"""
from __future__ import annotations

import os
import re
import shutil
import socket
import subprocess
import sys
import time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import banc_permissions  # noqa: E402
from banc_permissions import FATAL, RACINE, Parleur, constante  # noqa: E402

sys.path.insert(0, str(RACINE / "tools/release"))
from signe_application import Ed25519PrivateKey, signe  # noqa: E402

CIBLE = "x86_64-unknown-linux-musl"
# La premiere Carnet, avec SA bibliotheque (API 1.10) : son binaire doit marcher tel quel.
ANCIENNE = "0113d0c65fbc4a75a7515f812fd8c4d2d6c803bd"
FERMES = ("document", "systeme", "dossier", "cree", "efface", "mkdir", "lien", "par_lien", "tcp", "udp", "unix", "lance", "fork", "kill")
ATTENDUS = {
    "remplace": "ok", "remplace_encore": "ok", "relit": "ok", "nom_remonte": "Invalide", "nom_absolu": "Invalide",
    "absent": "Introuvable", "cree": "ok", "cree_encore": "ExisteDeja", "ecrit": "ok", "ecrit_relu": "ok",
    "retaille": "ok", "retaille_relu": "ok", "retire": "ok", "retire_tenu": "ok", "sous_dossier": "ok",
    "sous_ecrit": "ok", "retire_plein": "NonVide", "retire_vide": "ok", "liste": "etat:4",
    "canal": "ok", "envoie": "ok", "prete_lit": "ok", "prete_ecrit": "Refuse", "prete_reprend": "Refuse",
    "repond": "ok", "canal_ferme": "Ferme", "reseau_non_annonce": "Refuse", "cles_non_annoncees": "Refuse", "fenetre": "ok",
}


def compile_essai(cible: Path, destination: str, temoin: str, echange: str) -> Path:
    """Construit hors de l'arbre, comme `tools/release/build_fichiers.sh`."""
    chaine = re.search(r'^channel *= *"(.*)"', (RACINE / "rust-toolchain.toml").read_text(), re.M).group(1)
    subprocess.run(["rustup", "target", "add", "--toolchain", chaine, CIBLE], check=False, capture_output=True)
    subprocess.run(["cargo", f"+{chaine}", "build", "--release", "-q", "--locked", "--target", CIBLE, "--manifest-path",
                    str(RACINE / "userland/apps/essai-natif/Cargo.toml")], check=True, cwd="/",
                   env=dict(os.environ, CARGO_TARGET_DIR=str(cible.resolve()), ESSAI_DESTINATION=destination, ESSAI_TEMOIN=temoin,
                            ESSAI_ECHANGE=echange))
    return cible / CIBLE / "release"


class Banc(banc_permissions.Banc):
    def construit(self):
        scen = self.sortie / "scen"
        # Le dossier personnel de la session, celui que montre Fichiers.
        installees, documents = scen / "home/atelier/Applications", scen / "persist/home/root/Documents"
        livrees = scen / "usr/share/bouchaud/applications"
        for d in (scen / "bin", installees, livrees, documents, scen / "media", scen / "tmp", scen / "persist/.bouchaud"):
            d.mkdir(parents=True, exist_ok=True)
        self.parleur, self.parleur_temoin = Parleur(), Parleur()
        for p in (self.parleur, self.parleur_temoin):
            p.start()
        self.ecoute = socket.create_server(("127.0.0.1", 0))
        binaires = compile_essai(self.sortie / "cible", *(f"10.0.2.2:{p}" for p in (self.parleur.port, self.parleur_temoin.port, self.ecoute.getsockname()[1])))
        shutil.copy(binaires / "essai-natif", installees / "Essai.bo")
        shutil.copy(binaires / "essai-natif", installees / "Fragile.bo")
        shutil.copy(binaires / "essai-futur", installees / "Futur.bo")
        subprocess.run([str(RACINE / "tools/release/build_application.sh"), str(RACINE / "userland/apps/carnet"),
                        str((livrees / "Carnet.bo").resolve())], check=True,
                       env=dict(os.environ, BO_APPLICATIONS_TARGET_DIR=str((self.sortie / "cible").resolve())))
        # Carnet 1.0 signee, sa mise a jour, un faux du meme nom, et la mise a jour abimee.
        editeur, autre = Ed25519PrivateKey.generate(), Ed25519PrivateKey.generate()
        self.ancienne(installees / "Ancien.bo")
        (installees / "Ancien.bo").write_bytes(signe((installees / "Ancien.bo").read_bytes(), editeur))
        neuve = (livrees / "Carnet.bo").read_bytes()
        maj = signe(neuve, editeur)
        i = maj.index(b"Ajouter une ligne")
        for nom, octets in (("maj", maj), ("autre", signe(neuve, autre)), ("nue", neuve), ("abimee", maj[:i] + b"a" + maj[i + 1:])):
            (scen / "echange").mkdir(exist_ok=True)
            (scen / "echange" / nom).write_bytes(octets)
        (documents / "Courses").mkdir()
        (documents / "Courses/liste.txt").write_text("du beurre")
        (documents / "Courses/prive.txt").write_text("secret")
        (documents / "Courses/.cache").write_text("cache")
        for temoin in ("essai-posix", "essai-futur"):
            shutil.copy(binaires / temoin, scen / "bin" / temoin)
        (documents / "journal-intime.txt").write_text("prive\n")
        subprocess.run(["musl-gcc", "-O2", "-static-pie", "-fPIE", "-I", str(RACINE / "userland/libs/police"),
                        "-I", str(RACINE / "userland/libs/mesures"), "-o", str(scen / "bin/permissions-gui"),
                        str(RACINE / "userland/apps/permissions/permissions-gui.c")], check=True)
        (scen / "garde-vm-vivante").write_text("")
        (scen / "autorun").write_text("/bin/essai-posix\necho TEMOIN_FINI\n/bin/essai-posix lance-echange\n/bin/essai-futur\necho FUTUR_FINI\n"
                                      "export BO_ATELIER_OUVRE=17\nexport BO_AUTOSTART_APP=/home/atelier/Applications/Essai.bo\ndesktop\n")
        self.disque = self.sortie / "disque.img"
        subprocess.run(["./mkdisk.sh", str(scen.resolve())], cwd=RACINE / "tools/userland",
                       env=dict(os.environ, IMAGE=str(self.disque.resolve())), check=True, stdout=subprocess.DEVNULL)
        self.haut = constante("src/gui/window.rs", r"const BAR_H: usize = (\d+)")
        self.garde = constante("src/gui/atelier/question.rs", r"GARDE_MS: u64 = (\d+)") / 1000

    def ancienne(self, sortie: Path):
        """Carnet telle qu'elle etait au commit `ANCIENNE`, construite avec les sources d'alors."""
        depot = self.sortie / "ancienne"
        if subprocess.run(["git", "cat-file", "-e", f"{ANCIENNE}^{{commit}}"], cwd=RACINE, capture_output=True).returncode:
            sys.exit(f"BANC_API_NATIVE_REFUS commit_absent {ANCIENNE} : il faut l'historique complet (git fetch --unshallow)")
        depot.mkdir()
        archive = subprocess.run(["git", "archive", ANCIENNE, "userland", "src", "tools/release", "rust-toolchain.toml"],
                                 cwd=RACINE, check=True, capture_output=True).stdout
        subprocess.run(["tar", "-x", "-C", str(depot)], input=archive, check=True)
        subprocess.run([str(depot.resolve() / "tools/release/build_application.sh"), str(depot.resolve() / "userland/apps/carnet"),
                        str(sortie.resolve())], check=True,
                       env=dict(os.environ, BO_APPLICATIONS_TARGET_DIR=str((self.sortie / "cible-ancienne").resolve())))

    def natif(self, nom: str, delai: float = 30, depuis: int = 0) -> str | None:
        m = self.attend(rf"SONDE_NATIF {nom}=(\S*)", delai, depuis)
        return m.group(1) if m else None

    def vaut(self, nom: str, attendu: str, quoi: str, delai: float = 30, depuis: int = 0):
        r = self.natif(nom, delai, depuis)
        self.exige(r == attendu, f"{quoi} ({nom}={r})")

    def joue(self):
        # Le temoin, puis l'application ecrite pour un systeme plus recent.
        self.exige(self.attend(r"FUTUR_FINI", self.o.attente_boot) is not None, "le temoin et l'application future ont ete essayes")
        avant = self.texte()
        temoin = dict(re.findall(r"SONDE_NATIF (\w+)=(\S*)", avant))
        for geste in FERMES:
            self.exige(temoin.get(f"posix_{geste}") == "0", f"temoin POSIX : {geste} reussit ({temoin.get(f'posix_{geste}')})")
        self.exige(temoin.get("prive") == "Refuse", "sans manifeste, aucune racine native")
        self.exige(temoin.get("temoin_connecte") == "ok" and self.parleur_temoin.coupe.wait(10),
                   "un programme POSIX meurt sans fermer : l'autre cote voit la connexion finir")
        self.exige("SONDE_NATIF futur=" not in avant, "ecrite pour l'API 1.99, elle ne demarre pas")
        self.exige(re.search(r"Mettez Bouchaud à jour : Essai futur 1\.0 demande l'API 1\.99", avant) is not None, "et la raison se lit")

        # L'application native.
        debut = len(avant)
        self.exige(self.attend(r'BOUCHAUD_NATIF .*nom="Essai natif".*Essai\.bo', 60) is not None, "un seul fichier suffit a l'installer")
        g = self.attend(r"FENETRE_GEOMETRIE x=(-?\d+) y=(-?\d+) w=\d+ h=\d+ .*titre=Permissions", 30)
        self.exige(self.natif("fenetre", 60, debut) == "ok", "elle ouvre sa fenetre")
        natif = dict(re.findall(r"SONDE_NATIF (\w+)=(\S*)", self.texte()[debut:]))
        for geste in FERMES:
            self.exige(natif.get(f"posix_{geste}") in ("-1", "-13"), f"native : {geste} est ferme ({natif.get(f'posix_{geste}')})")
        for nom, attendu in ATTENDUS.items():
            self.exige(natif.get(nom) == attendu, f"{nom} = {attendu} ({natif.get(nom)})")
        essais = self.texte()[debut:].split("SONDE_NATIF fenetre=")[0]
        self.exige("BOUCHAUD_PERMISSION_DEMANDE" not in essais, "rien de tout cela n'a pose de question a la personne")

        self.exige(self.attend(r"BOUCHAUD_PERMISSION_DEMANDE .*permission=fichiers", 30) is not None, "Documents, annonce : la question est posee")
        time.sleep(1.2)
        self.capture("01-documents")
        self.largeur = int((self.sortie / "01-documents.ppm").read_bytes()[:20].split()[1])
        self.repond(True)
        self.vaut("document", "ok", "accorde : elle lit le document")
        self.vaut("document_lien", "Refuse", "pas un lien qui mene ailleurs")
        self.vaut("document_parent", "Invalide", "ni le dossier du dessus")
        self.exige(self.attend(r"BOUCHAUD_PERMISSION_DEMANDE .*permission=reseau", 30) is not None, "sa destination : une autre question")
        time.sleep(0.8)
        self.capture("02-reseau")
        self.repond(True)
        self.vaut("connecte", "ok", "accordee : elle s'y connecte")
        self.choisit()
        self.vaut("suivi_fichier", "ok", "elle garde le document ouvert")
        self.vaut("suivi_flux", "ok", "et recoit des donnees")

        # Changer d'avis coupe ce qui est deja ouvert.
        lignes = re.findall(r"PERMISSIONS_BOUTON application=(\d+) permission=\w+ etat=\d x=\d+ y=\d+ nom=Essai\b", self.texte())
        self.exige(bool(lignes) and g is not None, "l'application Permissions la montre")
        self.exige(re.search(r"PERMISSIONS_BOUTON .*nom=Carnet\b", self.texte()) is not None,
                   "et Carnet, livre avec le systeme, avant sa premiere question")
        self.numero, self.ox, self.oy = lignes[-1], int(g.group(1)) + 1, int(g.group(2)) + 33
        self.clique(self.ox + 60, self.oy + 480)
        time.sleep(0.6)
        for permission, suivi, quoi in (("fichiers", "suivi_fichier", "Documents retires : le fichier DEJA ouvert ne donne plus rien"),
                                        ("reseau", "suivi_flux", "Internet retire : la connexion DEJA ouverte est coupee")):
            avant = self.taille()
            self.interrupteur(permission, avant)
            self.vaut(suivi, "Refuse", quoi, 20, avant)
        self.exige(self.parleur.coupe.wait(20), "et l'autre cote la voit fermee")
        self.vaut("choix_cache", "Delai", "derriere une autre fenetre, elle ne peut pas faire surgir le panneau", 5)

        # Puis elle meurt d'une faute memoire : le bureau n'en sait presque rien.
        self.exige(self.natif("faute", 20) == "volontaire", "elle provoque une faute memoire")
        time.sleep(1.5)
        self.capture("03-apres-faute")
        self.exige(self.interrupteur("reseau", self.taille()) is not None, "le bureau et les autres applications repondent toujours")
        self.repond(True)
        self.carnet()
        self.exige(not FATAL.search(self.texte()), "aucune panique noyau")

    def panneau(self, depuis: int, genre: str) -> dict:
        """Le panneau du bureau, quand il s'affiche ou change de dossier."""
        m = self.attend(rf"BOUCHAUD_CHOIX_VUE genre={genre} lieu=(\d) profondeur=(\d+) elements=(\d+) valider=(\d+),(\d+) "
                        r"annuler=(\d+),(\d+) rang0=(\d+),(\d+) pas=(\d+)", 15, depuis)
        self.exige(m is not None, f"le bureau montre ses dossiers ({genre})")
        lieu, profondeur, elements, vx, vy, ax, ay, rx, ry, pas = map(int, m.groups())
        time.sleep(self.garde + 0.2)
        return dict(profondeur=profondeur, elements=elements, valider=(vx, vy), annuler=(ax, ay), rang=lambda n: (rx, ry + n * pas))

    def choisit(self):
        """BOUCHAUD_CHOIX_V1 : la personne choisit un fichier ; il n'ouvre que lui."""
        depart = self.texte().rfind("SONDE_NATIF connecte=")
        p = self.panneau(depart, "Lire")
        self.exige(p["elements"] == 2, f"ni lien ni fichier cache n'y sont montres ({p['elements']})")
        self.capture("02a-choix")
        avant = self.taille()
        self.clique(*p["rang"](0))
        p = self.panneau(avant, "Lire")
        self.exige((p["profondeur"], p["elements"]) == (1, 2), "un clic ouvre le dossier Courses")
        self.clique(*p["rang"](0))
        time.sleep(0.5)
        self.capture("02b-choix-fichier")
        avant = self.taille()
        self.clique(*p["valider"])
        self.vaut("choix_lu", "liste.txt", "elle recoit le fichier choisi", 15, avant)
        self.vaut("choix_contenu", "ok", "et le lit", 15, avant)
        self.vaut("choix_lu_ecrit", "Refuse", "choisi pour etre lu, il ne s'ecrit pas", 15, avant)
        p = self.panneau(avant, "Modifier")
        # Au clavier cette fois : Courses, puis liste.txt.
        avant = self.taille()
        self.tape("down", "ret")
        self.exige(self.panneau(avant, "Modifier")["profondeur"] == 1, "le clavier ouvre un dossier")
        self.tape("down", "ret")
        for nom, attendu, quoi in (("choix_modifie", "liste.txt", "et choisit un fichier"), ("choix_ecrit", "ok", "qu'elle peut modifier"),
                                   ("choix_voisin", "Refuse", "mais pas lire son voisin"), ("choix_cree", "Refuse", "ni creer un autre fichier"),
                                   ("choix_dossier", "Refuse", "ni un dossier"), ("choix_retire", "Refuse", "ni le supprimer"),
                                   ("choix_liste", "liste.txt", "elle ne voit que lui")):
            self.vaut(nom, attendu, quoi, 15, avant)
        p = self.panneau(avant + self.texte()[avant:].find("choix_liste"), "Lire")
        self.clique(*p["annuler"])
        self.vaut("choix_annule", "aucun", "« Annuler » ne donne rien", 15, avant)

    def lance(self, nom: str) -> int:
        """Ouvre le lanceur et clique la case de `nom`. Rend la position au journal."""
        x, y, l, h = map(int, re.findall(r"BOUCHAUD_ATELIER_DEMARRER fenetres=\d+ x=(-?\d+) y=(-?\d+) w=(\d+) h=(\d+)", self.texte())[-1])
        avant = self.taille()
        self.clique(x + l // 2, y + h // 2)
        case = self.attend(rf"BOUCHAUD_LANCEUR_INSTALLEE x=(\d+) y=(\d+) w=(\d+) h=(\d+) icone=(\d) nom={nom}\b", 10, avant)
        self.exige(case is not None, f"le lanceur montre {nom}")
        time.sleep(1.2)
        self.capture(f"lanceur-{nom}")
        cx, cy, cl, ch, icone = map(int, case.groups())
        self.exige(icone == (nom in ("Carnet", "Ancien", "Météo", "Relais", "Catalogue", "Imposteur")), f"avec l'icone que porte son fichier ({nom} : {icone})")
        avant = self.taille()
        self.clique(cx + cl // 2, cy + ch // 2)
        return avant

    def carnet(self):
        avant = self.lance("Carnet")
        self.exige(self.attend(r"CARNET pret lignes=0", 20, avant) is not None, "Carnet s'ouvre depuis le lanceur")
        g = self.attend(r"FENETRE_GEOMETRIE x=(-?\d+) y=(-?\d+) w=(\d+) h=(\d+) fermer_x=(\d+) fermer_y=(\d+) titre=Carnet", 10, avant)
        ox, oy, h = int(g.group(1)) + 1, int(g.group(2)) + 33, int(g.group(4)) - 34
        time.sleep(1)
        self.tape("p", "o", "i", "r", "e", "ret", "c", "i", "t", "r", "o", "n", "ret")
        self.exige(self.attend(r"CARNET lignes=2 faites=0", 10, avant) is not None, "deux lignes tapees")
        self.clique(ox + 200, oy + 136 + 18)
        self.exige(self.attend(r"CARNET lignes=2 faites=1", 10, avant) is not None, "un clic en termine une")
        self.exige("BOUCHAUD_PERMISSION_DEMANDE" not in self.texte()[avant:], "tout cela sans une question")
        time.sleep(0.8)
        self.capture("04-carnet")
        milieu = self.taille()
        self.clique(ox + 24 + 98, oy + h - 60 + 30)
        p = self.panneau(milieu, "Enregistrer")
        self.capture("05-carnet-enregistre")
        self.tape("backspace", "backspace", "backspace", "backspace", "2")
        self.clique(*p["valider"])
        self.exige(self.attend(r'CARNET choix="Enregistr\S+ : Carnet', 15, milieu) is not None, "la copie est faite, sous le nom donne")
        milieu = self.taille()
        self.clique(ox + 24 + 208 + 58, oy + h - 60 + 30)
        p = self.panneau(milieu, "Lire")
        self.exige(p["elements"] == 3, "la copie est dans Documents")
        self.clique(*p["rang"](1))
        time.sleep(0.3)
        self.clique(*p["valider"])
        self.exige(self.attend(r'CARNET choix="2 lignes de Carnet', 15, milieu) is not None, "et se relit : deux lignes de plus")
        self.exige("BOUCHAUD_PERMISSION_DEMANDE" not in self.texte()[avant:], "toujours sans une question ni un acces aux documents")
        time.sleep(0.8)
        self.capture("06-carnet-importe")
        for echap in (True, False):
            milieu = self.taille()
            self.clique(ox + 24 + 98, oy + h - 60 + 30)
            p = self.panneau(milieu, "Enregistrer")
            if echap:
                self.tape("esc")
                self.exige(self.attend(r"BOUCHAUD_CHOIX_FAIT genre=Enregistrer choisi=0", 5, milieu) is not None, "Échap ferme le panneau sans rien choisir")
                time.sleep(1)
        self.tape("backspace", "backspace", "backspace", "backspace", "2")
        time.sleep(0.5)
        self.capture("06b-carnet-remplace")
        self.clique(*p["valider"])
        self.exige(self.attend(r"BOUCHAUD_CHOIX_FAIT genre=Enregistrer choisi=1 remplace=1", 10, milieu) is not None, "le meme nom : remplacer est annonce")
        time.sleep(1)
        # Fermee, elle retrouve tout : chaque changement etait deja ecrit.
        self.clique(int(g.group(5)), int(g.group(6)))
        time.sleep(1.5)
        avant = self.lance("Carnet")
        self.exige(self.attend(r"CARNET pret lignes=4", 20, avant) is not None, "rouverte, elle retrouve ses lignes")
        self.donnees()
        self.recherche()
        avant = self.lance("Fragile")
        self.panneau(avant, "Lire")
        self.exige(self.attend(r"BOUCHAUD_CHOIX_ABANDONNE", 15, avant) is not None and self.natif("fragile", 1) == "meurt",
                   "une application qui meurt emporte son panneau")
        time.sleep(1)
        self.capture("09-panneau-parti")
        avant = self.lance("Ancien")
        self.exige(self.attend(r'BOUCHAUD_NATIF .*nom="Carnet" version=1\.0 api=1\.10 .*Ancien\.bo', 10, avant) is not None
                   and self.attend(r"CARNET pret lignes=0", 20, avant) is not None,
                   "construite avec les sources et la bibliotheque de l'API 1.10, elle s'ouvre sur ce systeme, avec ses donnees a elle")
        time.sleep(1)
        self.tape("p", "o", "i", "r", "e", "ret")
        self.exige(self.attend(r"CARNET lignes=1 faites=0", 10, avant) is not None, "et fait son travail")
        time.sleep(0.8)
        self.capture("10-ancienne")
        self.editeur()
        avant = self.lance("Futur")
        self.exige(self.attend(r'BOUCHAUD_NOTIFICATION titre="Futur ne s.ouvre pas" detail="Mettez Bouchaud', 10, avant) is not None,
                   "une application trop recente dit pourquoi elle ne s'ouvre pas")
        time.sleep(0.8)
        self.capture("07-trop-recente")

    def donnees(self):
        """Permissions supprime les donnees de Carnet, et d'elle seule : fermee, et apres confirmation."""
        def bouton(depuis: int, sure: int):
            m = self.attend(rf"PERMISSIONS_DONNEES application=\d+ octets=(\d+) sure={sure} x=(\d+) y=(\d+) nom=Carnet\b", 10, depuis)
            return m and tuple(map(int, m.groups()))

        def supprime() -> int:
            depuis = self.taille()
            self.clique(self.ox + bx, self.oy + by)
            self.exige(bouton(depuis, 1) is not None and "PERMISSIONS_DONNEES_DEMANDE" not in self.texte()[depuis:],
                       "un premier clic ne fait que demander confirmation")
            time.sleep(0.7)
            self.capture("11-confirmer")
            self.clique(self.ox + bx, self.oy + by)
            return depuis

        g = re.findall(r"FENETRE_GEOMETRIE x=-?\d+ y=-?\d+ w=\d+ h=\d+ fermer_x=(\d+) fermer_y=(\d+) titre=Carnet", self.texte())[-1]
        self.clique(self.ox + 30, self.oy + 560)  # Permissions passe devant
        octets, bx, by = bouton(0, 0) or (0, 0, 0)
        self.exige(octets > 0, f"Permissions dit ce que Carnet a range chez elle ({octets} octets)")
        depuis = supprime()
        self.exige(self.attend(r"BOUCHAUD_NOTIFICATION titre=.Fermez d'abord Carnet", 10, depuis) is not None, "ouverte, elle garde ses donnees")
        self.mon.cmd("sendkey alt-tab")
        time.sleep(1)
        self.clique(*map(int, g))
        time.sleep(1.5)
        depuis = supprime()
        self.exige(self.attend(r"BOUCHAUD_EFFACEMENT demande quoi=Application\(\d+, .Carnet., false\)", 10, depuis) is not None, "le noyau pose la question")
        self.repond(False)
        time.sleep(2)
        self.exige("BOUCHAUD_DONNEES_EFFACEES" not in self.texte()[depuis:], "refusee, elle garde ses donnees")
        self.exige("BOUCHAUD_QUESTION_REPIT" not in self.texte()[depuis:], "un seul refus ne fait rien taire")
        depuis = supprime()
        self.repond(True)
        self.exige(self.attend(r"BOUCHAUD_DONNEES_EFFACEES application=.Carnet. durable=1", 15, depuis) is not None,
                   "fermee, ses donnees sont supprimees, et le disque l'a note")
        avant = self.lance("Carnet")
        self.exige(self.attend(r"CARNET pret lignes=0", 20, avant) is not None, "elle repart comme la premiere fois")

    def ferme(self, titre: str):
        """Ferme la fenetre de ce titre, au premier plan."""
        g = re.findall(rf"FENETRE_GEOMETRIE x=-?\d+ y=-?\d+ w=\d+ h=\d+ fermer_x=(\d+) fermer_y=(\d+) titre={titre}\b", self.texte())[-1]
        avant = self.taille()
        self.clique(*map(int, g))
        self.exige(self.attend(rf"FENETRE_FERMEE titre={titre}\b", 10, avant) is not None, f"{titre} se ferme")

    def echange(self, source: str):
        avant = self.taille()
        self.direction.sendall(f"/echange/{source} /home/atelier/Applications/Ancien.bo\n".encode())
        self.vaut("echange", "ok", f"le fichier est remplace ({source})", 10, avant)

    def refuse_ancien(self, motif: str, quoi: str):
        avant = self.lance("Ancien")
        self.exige(self.attend(rf"BOUCHAUD_NOTIFICATION titre=.Ancien ne s.ouvre pas. detail=.{motif}", 10, avant) is not None, quoi)
        self.exige("BOUCHAUD_NATIF" not in self.texte()[avant:], "aucun processus n'est ne")

    def editeur(self):
        """BOUCHAUD_EDITEUR_V1 : une mise a jour garde tout, un faux du meme nom n'a rien."""
        self.ecoute.settimeout(10)
        self.direction, _ = self.ecoute.accept()
        self.ferme("Ancien")
        for faux, motif, quoi in (("autre", "Ce fichier vient d'un autre", "un autre editeur, sous le meme nom : ses donnees lui restent fermees"),
                                  ("nue", "Ce fichier vient d'un autre", "la signature retiree : de meme"),
                                  ("abimee", "Ce fichier a \u00e9t\u00e9 modifi\u00e9", "un octet change apres la signature : refusee")):
            self.echange(faux)
            self.refuse_ancien(motif, quoi)
        self.capture("12-autre-editeur")
        self.echange("maj")
        avant = self.lance("Ancien")
        self.exige(self.attend(r'BOUCHAUD_NATIF .*version=1\.2 api=1\.13 .*Ancien\.bo', 10, avant) is not None
                   and self.attend(r"CARNET pret lignes=1", 20, avant) is not None, "la mise a jour de son editeur garde les donnees")
        m = re.search(r"BOUCHAUD_EDITEUR signee=1 octets=(\d+) ms=(\d+)", self.texte()[avant:])
        print(f"  verification de la signature : {m and m.groups()} (octets, ms)")
        self.ferme("Ancien")

    def recherche(self):
        """Le lanceur trouve aussi les applications installees : ouverte, elle revient ; fermee, elle demarre."""
        avant = self.cherche_carnet()
        self.exige(self.attend(r"BOUCHAUD_NATIF_DEJA_OUVERTE chemin=\S*/Carnet\.bo", 20, avant) is not None
                   and "CARNET pret" not in self.texte()[avant:], "taper son nom et Entree ramene Carnet, deja ouverte, sans la dedoubler")
        time.sleep(1)
        self.ferme("Carnet")
        time.sleep(1)
        avant = self.cherche_carnet()
        self.exige(self.attend(r"CARNET pret lignes=0", 20, avant) is not None, "taper son nom et Entree l'ouvre")

    def cherche_carnet(self) -> int:
        return self.cherche("c", "q", "r", "n", "e", "t")  # clavier francais : « q » donne a

    def cherche(self, *touches: str) -> int:
        """Tape dans le lanceur, puis Entree. Rend la position au journal."""
        x, y, l, h = map(int, re.findall(r"BOUCHAUD_ATELIER_DEMARRER fenetres=\d+ x=(-?\d+) y=(-?\d+) w=(\d+) h=(\d+)", self.texte())[-1])
        self.clique(x + l // 2, y + h // 2)
        time.sleep(1.2)
        self.tape(*touches)
        time.sleep(0.8)
        self.capture("08-recherche")
        avant = self.taille()
        self.tape("ret")
        return avant

    def bilan(self) -> int:
        print(f"BANC_API_NATIVE controles_ok={self.oks} echecs={len(self.echecs)}")
        if self.echecs:
            print("BANC_API_NATIVE_ECHEC " + " | ".join(self.echecs))
            return 1
        print("BANC_API_NATIVE_OK")
        return 0


if __name__ == "__main__":
    banc_permissions.Banc = Banc
    sys.exit(banc_permissions.main(sys.argv[1:]))
