#!/usr/bin/env python3
"""BOUCHAUD_CATALOGUE_V1 : trouver une application, l'obtenir, l'ouvrir.

    banc_catalogue.py --boot BIN --sortie DIR [--accel kvm]

Un vrai serveur HTTPS, le vrai Catalogue (autre serveur, autre cle), le vrai
bureau, et le Convertisseur livre dans `catalogue/`. La liste mal signee, la liste
ancienne et le fichier remplace en route sont refuses ; une copie du Catalogue
posee par la personne ne peut rien proposer.
Niveau de preuve : QEMU. Sortie : BANC_CATALOGUE_OK, ou _ECHEC (code 1).
"""
import os
import re
import shutil
import subprocess
import sys
import time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import banc_reseau_sur  # noqa: E402
from banc_api_native import CIBLE  # noqa: E402
from banc_permissions import FATAL, RACINE, constante  # noqa: E402

CATALOGUE = "/usr/share/bouchaud/applications/Catalogue.bo"
OUTILS = RACINE / "tools/release"


class Serveur(banc_reseau_sur.Serveur):
    fichiers: dict[str, bytes] = {}

    def repond(self, c, chemin: str) -> bool:
        corps = self.fichiers.get(chemin)
        if corps is None:
            return super().repond(c, chemin)
        c.sendall(b"HTTP/1.1 200 OK\r\nContent-Length: %d\r\n\r\n" % len(corps) + corps)
        return True


class Banc(banc_reseau_sur.Banc):
    def construit(self):
        self.serveur = Serveur(*self.certificats(self.sortie / "certs")["bon"])
        chaine = re.search(r'^channel *= *"(.*)"', (RACINE / "rust-toolchain.toml").read_text(), re.M).group(1)
        subprocess.run(["rustup", "target", "add", "--toolchain", chaine, CIBLE], check=False, capture_output=True)
        cible, cle = (self.sortie / "cible").resolve(), (self.sortie / "cle.pem").resolve()
        cle.unlink(missing_ok=True)
        cle.with_suffix(".pq.pem").unlink(missing_ok=True)
        python = lambda *a: subprocess.run([sys.executable, *map(str, a)], check=True, capture_output=True).stdout  # noqa: E731
        python(OUTILS / "signe_application.py", "--neuve", cle)
        sys.path.insert(0, str(OUTILS))
        from cryptography.hazmat.primitives import serialization as s
        import publie_catalogue
        from signe_application import cle_pq, publique, signe
        privee, pq = s.load_pem_private_key(cle.read_bytes(), None), cle_pq(cle) if cle_pq(cle).exists() else None
        if pq:
            (self.sortie / "cle.rs").write_bytes(python(OUTILS / "publie_catalogue.py", "--cle-rs", cle))
        else:
            print("  NOT_RUN la seconde signature, post-quantique : elle demande OpenSSL 3.5")
            (self.sortie / "cle.rs").write_text(f"pub fn cle() -> Signataire {{ Signataire::Cle({list(publique(privee))}) }}\n")
        # La liste d'aujourd'hui, celle de demain (1.1), et la meme sans signature.
        depot = self.sortie / "depot"
        shutil.rmtree(depot, ignore_errors=True)
        depot.mkdir()
        for f in ("applications.txt", "convertisseur.bo"):
            shutil.copy(RACINE / "catalogue" / f, depot)
        if pq:
            python(OUTILS / "publie_catalogue.py", "--cle", cle, "--dossier", depot)
        else:
            (depot / "catalogue.txt").write_bytes(signe(publie_catalogue.compose(depot), privee))
        self.premiere = (depot / "catalogue.txt").read_bytes()
        texte = re.sub(rb"^version 1\.0$", b"version 1.1", self.premiere[:self.premiere.index(b"sha512 ") + 136], flags=re.M).replace(b"numero 1\n", b"numero 2\n")
        self.seconde = signe(texte, privee, pq)
        self.bo = (depot / "convertisseur.bo").read_bytes()
        self.serveur.fichiers = {"/catalogue.txt": self.premiere, "/convertisseur.bo": self.bo}
        subprocess.run(["cargo", f"+{chaine}", "build", "--release", "-q", "--locked", "--target", CIBLE, "--features", "banc",
                        "--manifest-path", str(RACINE / "userland/apps/catalogue/Cargo.toml")], check=True, cwd="/",
                       env=dict(os.environ, CARGO_TARGET_DIR=str(cible), BOUCHAUD_CA_BANC_DEV=str((self.sortie / "certs/ca.der").resolve()),
                                BO_CATALOGUE_HOTE=f"10.0.2.2:{self.serveur.port}", BO_CATALOGUE_CLE=str((self.sortie / "cle.rs").resolve())))
        binaire = cible / CIBLE / "release/catalogue"
        scen = self.sortie / "scen"
        shutil.rmtree(scen, ignore_errors=True)
        for ou in (scen / CATALOGUE[1:], scen / "home/atelier/Applications/Imposteur.bo"):
            ou.parent.mkdir(parents=True, exist_ok=True)
            shutil.copy(binaire, ou)
            ou.chmod(0o755)
        for d in ("tmp", "persist/.bouchaud"):
            (scen / d).mkdir(parents=True, exist_ok=True)
        (scen / "garde-vm-vivante").write_text("")
        (scen / "autorun").write_text(f"export BO_ATELIER_OUVRE=0\nexport BO_AUTOSTART_APP={CATALOGUE}\ndesktop\n")
        self.disque = self.sortie / "disque.img"
        subprocess.run(["./mkdisk.sh", str(scen.resolve())], cwd=RACINE / "tools/userland",
                       env=dict(os.environ, IMAGE=str(self.disque.resolve())), check=True, stdout=subprocess.DEVNULL)
        self.haut = constante("src/gui/window.rs", r"const BAR_H: usize = (\d+)")
        self.garde = constante("src/gui/atelier/question.rs", r"GARDE_MS: u64 = (\d+)") / 1000

    def rouvre(self) -> int:
        self.ferme("Catalogue")
        time.sleep(0.6)
        return self.lance("Catalogue")

    def joue(self):
        self.exige(self.attend(r"CATALOGUE pret connu=0 applications=0", self.o.attente_boot) is not None, "le Catalogue s'ouvre")
        time.sleep(2)
        self.capture("1-question")
        self.largeur = int((self.sortie / "1-question.ppm").read_bytes()[:20].split()[1])
        self.repond(True)
        self.exige(self.attend(r"CATALOGUE numero=1 applications=1", 30) is not None, "la liste est lue et sa signature reconnue")
        time.sleep(0.6)
        self.capture("2-liste")

        avant = self.taille()
        self.tape("ret")
        self.exige(self.attend(r"CATALOGUE propose=Convertisseur[\s\S]*BOUCHAUD_CATALOGUE acceptee=1", 30, avant) is not None, "« Obtenir » telecharge et propose")
        self.exige(self.attend(r'BOUCHAUD_INSTALLATION_PROPOSEE nom="Convertisseur" version=1\.0', 10, avant) is not None, "le bureau pose la question")
        self.exige("BOUCHAUD_INSTALLATION nom" not in self.texte()[avant:], "rien n'est installe sans la reponse")
        time.sleep(self.garde + 0.5)
        self.capture("3-proposition")
        self.repond(True)
        self.exige(self.attend(r'BOUCHAUD_INSTALLATION nom="Convertisseur" version=1\.0 remplace=- resultat=ok', 20, avant) is not None, "la personne accepte : installe")
        self.exige(self.attend(r"CONVERTISSEUR pret genre=0 valeur=1", 20, avant) is not None, "et ouvert")
        time.sleep(0.8)
        self.capture("4-convertisseur")
        self.ferme("Convertisseur")
        time.sleep(1.5)
        self.capture("5-installe")
        avant = self.taille()
        self.tape("ret")
        self.exige(self.attend(r"CONVERTISSEUR pret", 20, avant) is not None, "le bouton est devenu « Ouvrir »")
        self.exige("CATALOGUE propose" not in self.texte()[avant:], "sans rien retelecharger")
        time.sleep(0.6)
        self.ferme("Convertisseur")

        # Demain : une 1.1 annoncee, et un fichier remplace en route.
        self.serveur.fichiers = {"/catalogue.txt": self.seconde, "/convertisseur.bo": self.bo[:-1] + bytes([self.bo[-1] ^ 1])}
        avant = self.rouvre()
        self.exige(self.attend(r"CATALOGUE pret connu=1 applications=1[\s\S]*CATALOGUE numero=2", 30, avant) is not None, "la liste d'hier se montre, celle du jour la remplace")
        time.sleep(0.6)
        self.capture("6-mise-a-jour")
        self.tape("ret")
        self.exige(self.attend(r"CATALOGUE refuse=Empreinte nom=Convertisseur", 30, avant) is not None, "un fichier qui n'est pas le bon est refuse")
        self.capture("7-refuse")
        self.exige("PROPOSEE" not in self.texte()[avant:], "et jamais propose")

        self.serveur.fichiers["/catalogue.txt"] = self.premiere
        avant = self.rouvre()
        self.exige(self.attend(r"CATALOGUE refuse=Ancien", 30, avant) is not None, "une liste plus ancienne est refusee")
        self.serveur.fichiers["/catalogue.txt"] = self.seconde.replace(b"version 1.1", b"version 9.1")
        avant = self.rouvre()
        self.exige(self.attend(r"CATALOGUE refuse=Signature", 30, avant) is not None, "une liste retouchee est refusee")
        self.ferme("Catalogue")

        avant = self.lance("Imposteur")
        self.exige(self.attend(r"BOUCHAUD_CATALOGUE acceptee=0 image=/home/atelier/Applications/Imposteur\.bo", 20, avant) is not None, "une copie du Catalogue ne propose rien")
        time.sleep(1)
        self.exige("BOUCHAUD_CATALOGUE acceptee=1" not in self.texte()[avant:], "ni n'apprend ce qui est installe")
        self.exige(not FATAL.search(self.texte()), "aucune panique noyau")

    def bilan(self) -> int:
        print(f"BANC_CATALOGUE controles_ok={self.oks} echecs={len(self.echecs)}")
        print("BANC_CATALOGUE_ECHEC " + " | ".join(self.echecs) if self.echecs else "BANC_CATALOGUE_OK")
        return bool(self.echecs)


if __name__ == "__main__":
    banc_reseau_sur.Banc = Banc
    banc_reseau_sur.__doc__ = __doc__
    sys.exit(banc_reseau_sur.main())
