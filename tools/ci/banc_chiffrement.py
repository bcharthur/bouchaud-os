#!/usr/bin/env python3
"""Chiffrer ses fichiers, de la souris jusqu'aux octets du disque
(BOUCHAUD_CHIFFREMENT_V1, BOUCHAUD_PROTECTION_V1).

  1. un programme laisse 900 Mio de documents sur un NVMe virtuel, dont un supprime ;
  2. les Reglages ouvrent l'ecran du mot de passe ; le volume se chiffre PENDANT que
     le programme relit et ecrit sans arret ;
  3. QEMU est TUE en pleine conversion, trois fois ;
  4. au demarrage, un mauvais mot de passe n'ouvre rien ; le bon ouvre tout, a
     l'octet pres, et la conversion reprend ;
  5. la cle de secours ouvre aussi ;
  6. un superbloc chiffre est illisible, et intact, pour un noyau d'avant ;
  7. la cle du Wi-Fi et celle d'une enceinte passent dans le volume chiffre, et
     `/persist` n'en garde rien (BOUCHAUD_SECRETS_CHIFFRES_V1). Le profil du
     navigateur non plus (BOUCHAUD_PROFIL_CHIFFRE_V1).

Le juge est EXTERIEUR : les octets des documents sont cherches dans l'image du
disque, avant et apres. La cle de secours, que rien n'ecrit, est lue dans la
memoire de la machine virtuelle. Niveau de preuve : QEMU, jamais PHYSICAL.
Sortie : BANC_CHIFFREMENT_OK, ou BANC_CHIFFREMENT_ECHEC (code 1).
"""
import mmap
import os
import re
import shutil
import subprocess
import sys
import time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import banc_effacement as eff  # noqa: E402
from banc_assistant import RACINE  # noqa: E402
from banc_bureau_ring3_entrees import FATAL  # noqa: E402
from run_atelier_durable import disque  # noqa: E402

# Depuis le debut de la partition STATE.
ZONE, ZONE_OCTETS = 20_971_520 * 512, 64 << 30
PERSIST = 128 << 20
# « Chiffrer… », seconde ligne du groupe Protection de `page_donnees`.
CHIFFRER = (722, 341)
RADIO = b"CLE-DE-LA-RADIO-0123456789abcdef"
PROFIL = b"COOKIE-DU-NAVIGATEUR-0123456789"
MOT, FAUX = "bon tour du bleu", "bon tour du robot"
AZERTY = {" ": "spc", "a": "q", "q": "a", "z": "w", "w": "z", "m": "semicolon"}


class Banc(eff.Banc):
    def construit(self):
        scen = self.sortie / "scen"
        shutil.rmtree(scen, ignore_errors=True)
        (scen / "bin").mkdir(parents=True)
        subprocess.run(["sh", "userland/apps/visuels/construit_reglages.sh", str(scen / "bin/visuels-reglages")], cwd=RACINE, check=True)
        subprocess.run(["musl-gcc", "-O2", "-static-pie", "-fPIE", "-o", str(scen / "bin/temoin-coffre"),
                        str(RACINE / "tools/userland/temoin-coffre.c")], check=True)
        shutil.copytree(RACINE / "assets/visuels/polices", scen / "usr/share/visuels/polices")
        (scen / "garde-vm-vivante").write_text("")
        (scen / "autorun").write_text("export BO_ATELIER_OUVRE=8\nexport BO_AUTOSTART_APP=/bin/temoin-coffre\nexport VISUELS_PAGE=donnees\ndesktop\n")
        self.disque = self.sortie / "disque.img"
        subprocess.run(["./mkdisk.sh", str(scen)], cwd=RACINE / "tools/userland",
                       env=dict(os.environ, IMAGE=str(self.disque)), check=True, stdout=subprocess.DEVNULL)
        self.nvme = self.sortie / "nvme.img"
        self.nvme.unlink(missing_ok=True)
        disque(self.nvme)
        self.plante()

    def zone(self) -> int:
        """Ou commence le grand volume dans l'image : la derniere partition du disque."""
        with self.nvme.open("rb") as f:
            f.seek(1024)
            entrees = f.read(128 * 128)
        debuts = [int.from_bytes(entrees[i + 32:i + 40], "little") for i in range(0, len(entrees), 128) if any(entrees[i:i + 16])]
        return max(debuts) * 512 + ZONE

    def persist(self) -> int:
        """Ou commence `/persist` : les 128 derniers Mio de la partition."""
        with self.nvme.open("rb") as f:
            f.seek(1024 + 40)
            return (int.from_bytes(f.read(8), "little") + 1) * 512 - PERSIST

    def plante(self):
        """Des restes d'avant : deux empreintes, dont une a cheval sur deux lectures du noyau."""
        ligne = b"\nroot 0 /root 01" + b"5a" * 52 + b" " + b"00" * 53 + b" " + b"00" * 53 + b"\n"
        with self.nvme.open("r+b") as f:
            for ou in (120 << 20, 2050 * 512 - 100):
                f.seek(self.persist() + ou)
                f.write(ligne)

    def empreintes(self) -> int:
        """Celles du mot de passe de root encore lisibles dans `/persist`."""
        with self.nvme.open("rb") as f:
            f.seek(self.persist())
            octets = f.read(PERSIST)
        return len([h for h in re.findall(rb"root 0 /\S* ([0-9a-f]{106})", octets) if h.strip(b"0")])

    def en_clair(self, quoi) -> int:
        """Combien de fois `quoi` est encore lisible dans `/persist`."""
        with self.nvme.open("rb") as f:
            f.seek(self.persist())
            return f.read(PERSIST).count(quoi)

    def secrets(self, quoi=eff.SECRET) -> int:
        """Combien de fois un document est lisible dans le grand volume, journal compris."""
        n, ou, fin = 0, self.zone() - (8 << 20), self.zone() + ZONE_OCTETS
        with self.nvme.open("rb") as f:
            while ou < fin:
                try:
                    debut = os.lseek(f.fileno(), ou, os.SEEK_DATA)
                except OSError:
                    break
                ou = min(os.lseek(f.fileno(), debut, os.SEEK_HOLE), fin)
                f.seek(debut)
                while f.tell() < ou:
                    n += f.read(min(1 << 24, ou - f.tell())).count(quoi)
        return n

    def tape(self, texte: str):
        for c in texte:
            t = AZERTY.get(c, c)
            self.mon.cmd(f"sendkey {'shift-' + t if c.isdigit() else t}")
            time.sleep(0.12)

    def entree(self):
        self.mon.cmd("sendkey ret")
        time.sleep(0.4)

    def cle_affichee(self) -> set:
        image = self.sortie / "memoire.bin"
        image.unlink(missing_ok=True)
        self.mon.cmd(f'pmemsave 0 0xb0000000 "{image}"')
        fin = time.time() + 60
        while not (image.exists() and image.stat().st_size == 0xb0000000) and time.time() < fin:
            time.sleep(0.2)
        with image.open("rb") as f, mmap.mmap(f.fileno(), 0, access=mmap.ACCESS_READ) as m:
            # Dans le tas, ses voisins sont des octets quelconques, une lettre une fois sur sept.
            cles = set(re.findall(rb"[0-9A-HJKMNP-TV-Z]{5}(?:-[0-9A-HJKMNP-TV-Z]{5}){4}", m))
        image.unlink()
        return cles

    def tue(self):
        self.qemu.kill()
        self.qemu.wait()
        self.exige(not FATAL.search(self.texte()) and "TEMOIN_ABIME" not in self.texte() and "TEMOIN_ECRITURE_REFUSEE" not in self.texte(),
                   "aucune panique, aucun document abime, aucune ecriture refusee")
        self.arrete()

    def ouvre(self, secret: str, quoi: str):
        """Un demarrage ou le volume est ferme, puis ouvert par `secret`."""
        self.demarre()
        self.exige(self.attend(r"ATELIER_FERME", self.o.attente_boot) is not None, "le volume attend son mot de passe")
        self.exige(self.attend(r"BOUCHAUD_SESSION_ECRAN raison=demarrage", 30) is not None, "l'ecran le demande avant le bureau")
        time.sleep(1.5)
        self.exige("ATELIER_MONTE" not in self.texte(), "rien n'est ouvert avant")
        self.tape(secret)
        self.entree()
        self.exige(self.attend(r"BOUCHAUD_SESSION_OUVERTE", 15) is not None and self.attend(r"ATELIER_MONTE", 15) is not None, quoi)

    def relu(self, passages=1) -> int:
        for _ in range(passages):
            m = self.attend(r"TEMOIN_COFFRE_RELU (\d+)/(\d+) tour=(\d+)", 120, self.taille())
            self.exige(m is not None and m.group(1) == m.group(2), f"tous les documents se relisent ({m and m.group(0)})")
        return int(m.group(3)) if m else 0

    def profil_relu(self):
        """Chaque passage de ce demarrage a relu le profil entier, puis l'a reecrit."""
        self.attend(r"TEMOIN_PROFIL ", 60)
        vus = set(re.findall(r"TEMOIN_PROFIL relu=(\d) ecrit=(\d)", self.texte()))
        self.exige(vus == {("3", "3")}, f"le navigateur retrouve son profil, a la meme place ({sorted(vus)})")

    def joue(self):
        self.exige(self.attend(r"TEMOIN_COFFRE_ECRIT 1", 240) is not None, "une personne a laisse des documents")
        self.exige(self.attend(r"FENETRE_GEOMETRIE .*titre=R\S+glages", 60) is not None, "les Reglages s'ouvrent")
        self.relu()
        avant = self.secrets()
        n = self.empreintes()
        self.exige(n == 2, f"deux anciennes empreintes trainent sur le disque ({n})")
        cles_radio = self.en_clair(RADIO)
        self.exige(cles_radio >= 4, f"les cles des radios sont lisibles dans les deux etats de `/persist` ({cles_radio})")
        cookies = self.en_clair(PROFIL)
        self.exige(cookies > 10_000, f"le profil du navigateur aussi ({cookies})")
        self.exige(avant > 200_000, f"ses documents sont lisibles dans l'image du disque ({avant})")
        self.capture("01-page")
        g = re.findall(r"FENETRE_GEOMETRIE x=(-?\d+) y=(-?\d+) w=\d+ h=\d+ .*titre=R\S+glages", self.texte())[-1]
        self.clique(int(g[0]) + CHIFFRER[0], int(g[1]) + CHIFFRER[1])
        self.exige(self.attend(r"BOUCHAUD_PROTECTION ecran=Chiffrer", 10) is not None, "« Chiffrer » ouvre l'ecran du bureau")
        time.sleep(0.6)
        self.tape("court")
        self.entree()
        self.capture("02-trop-court")
        self.tape(MOT)
        self.entree()
        self.capture("03-encore")
        self.tape(MOT)
        self.entree()
        self.exige(self.attend(r"BOUCHAUD_CHIFFREMENT commence", 20) is not None, "le chiffrement commence")
        time.sleep(0.8)
        self.capture("04-secours")
        cles = self.cle_affichee()
        self.exige(len(cles) == 1, f"une cle de secours est montree ({len(cles)})")
        self.exige("BOUCHAUD_CHIFFREMENT fini" not in self.texte(), "la conversion n'est pas finie")
        m = self.attend(r"BOUCHAUD_CHIFFREMENT empreintes_retirees=(\d+)", 20)
        self.exige(m is not None and int(m.group(1)) >= 2, f"les empreintes ecrites plus tot sont retirees ({m and m.group(1)})")
        self.tue()
        reste = self.empreintes()
        self.exige(reste == 0, f"aucune empreinte de ce mot de passe ne reste sur le disque ({reste})")
        reste = self.en_clair(RADIO)
        self.exige(reste == 0, f"ni aucune cle de radio dans `/persist` ({reste})")
        reste = self.en_clair(PROFIL)
        self.exige(reste == 0, f"ni rien du profil du navigateur ({reste})")

        for i in range(2):
            self.ouvre(MOT, "le mot de passe ouvre un volume a moitie chiffre")
            time.sleep(1.5 + i)
            self.exige("BOUCHAUD_CHIFFREMENT fini" not in self.texte(), "coupee encore en pleine conversion")
            self.tue()

        self.demarre()
        self.exige(self.attend(r"BOUCHAUD_SESSION_ECRAN raison=demarrage", self.o.attente_boot) is not None, "l'ecran le demande")
        time.sleep(1.5)
        self.tape(FAUX)
        self.entree()
        self.exige(self.attend(r"BOUCHAUD_SESSION_ECHEC", 15) is not None and "ATELIER_MONTE" not in self.texte(), "un mauvais mot de passe n'ouvre rien")
        self.capture("05-refus")
        self.tape(MOT)
        self.entree()
        self.exige(self.attend(r"ATELIER_MONTE", 20) is not None, "le bon ouvre")
        self.relu(2)
        m = self.attend(r"BOUCHAUD_CHIFFREMENT fini ms=(\d+)", 600)
        self.exige(m is not None, f"la conversion finit ({m and m.group(0)})")
        self.exige(self.attend(r"ATELIER_VERIFIE .*abimes=0", 120) is not None, "aucun contenu abime")
        dernier = self.relu(2)
        m = self.attend(r"TEMOIN_RADIOS chiffrees=(\d) claires=(\d)", 60)
        self.exige(m is not None and m.groups() == ("2", "0"), f"les cles des radios vivent dans le volume chiffre ({m and m.group(0)})")
        self.profil_relu()
        self.capture("06-chiffre")
        self.tue()
        reste = self.secrets()
        self.exige(reste == 0, f"plus aucun document n'est lisible dans le volume, efface compris ({reste})")
        reste = self.secrets(RADIO) + self.en_clair(RADIO)
        self.exige(reste == 0, f"ni aucune cle de radio, nulle part ({reste})")
        reste = self.secrets(PROFIL) + self.en_clair(PROFIL)
        self.exige(reste == 0, f"ni rien du profil du navigateur, nulle part ({reste})")
        with self.nvme.open("rb") as f:
            f.seek(self.zone())
            superbloc = f.read(512)
            f.seek(self.zone() + 512)
            self.exige(f.read(8) == b"BOCHIFR1" and superbloc[:8] == b"BOATELR1", "l'en-tete de cle est la")
        import zlib
        self.exige(zlib.crc32(superbloc[:508]) != int.from_bytes(superbloc[508:], "little"), "un noyau d'avant y lit une zone abimee, qu'il n'ecrit pas")

        if len(cles) == 1:
            self.ouvre(cles.pop().decode().lower().replace("-", " "), "la cle de secours ouvre aussi")
            self.exige(self.empreintes() == 0, "ouvrir n'en ecrit pas une nouvelle")
            m = self.attend(r"TEMOIN_COFFRE_TOUR (-?\d+)", 60)
            self.exige(m is not None and int(m.group(1)) >= dernier, f"la derniere ecriture est la ({m and m.group(1)} >= {dernier})")
            self.relu()
            self.profil_relu()
            self.tue()
            self.exige(self.en_clair(PROFIL) == 0, "un demarrage de plus ne remet pas le profil dans `/persist`")

    def bilan(self) -> int:
        print(f"BANC_CHIFFREMENT controles_ok={self.oks} echecs={len(self.echecs)}")
        print("BANC_CHIFFREMENT_ECHEC " + " | ".join(self.echecs) if self.echecs else "BANC_CHIFFREMENT_OK")
        return bool(self.echecs)


if __name__ == "__main__":
    eff.__doc__, eff.Banc = __doc__, Banc
    sys.exit(eff.main())
