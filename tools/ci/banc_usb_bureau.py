#!/usr/bin/env python3
"""Peripheriques et cles USB dans le vrai bureau (BOUCHAUD_USB_GESTIONNAIRE_V1).

La machine demarre SANS rien de branche ; tout arrive a chaud, par le moniteur
QEMU, comme une main le ferait :

  1. le gestionnaire (/bin/usb-gui) montre les ports ; une souris USB branchee
     puis retiree donne deux notifications ;
  2. une cle FAT32 faite par `mkfs.fat` et `mcopy` est montee dans /media ;
  3. elle est formatee depuis l'interface (bouton, confirmation) ;
  4. une application ordinaire (`cle-usb-probe`) y ecrit, renomme, supprime ;
  5. ejection, retrait, rebranchement : tout est relu identique ;
  6. la cle est arrachee pendant une ecriture : la personne est prevenue ;
  7. une cle portant Bouchaud OS n'est ni montee ni formatable.

Le juge des ecritures est EXTERIEUR : `fsck.fat -n`, `mdir` et `mtype` sur
l'image de la cle. Niveau de preuve : QEMU (TCG ou KVM), jamais PHYSICAL.

Sortie : BANC_USB_OK, ou BANC_USB_ECHEC (code 1).
"""
from __future__ import annotations

import argparse
import hashlib
import os
import re
import shutil
import subprocess
import sys
import tempfile
import time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from banc_bureau_ring3_entrees import FATAL, Moniteur  # noqa: E402
from banc_bureau_utilisable import Banc as BancUtilisable  # noqa: E402
import banc_permissions  # noqa: E402

RACINE = Path(__file__).resolve().parents[2]
PARTITION = "@@1048576"


def motif(n: int) -> bytes:
    return bytes((i * 31 + (i >> 9) + (i >> 17)) & 0xFF for i in range(n))


class Banc(BancUtilisable):
    def construit(self):
        b, scen = self.sortie / "bin", self.sortie / "scen"
        (scen / "bin").mkdir(parents=True)
        cc = ["musl-gcc", "-O2", "-static-pie", "-fPIE"]
        subprocess.run(cc + ["-I", str(RACINE / "userland/libs/police"), "-I", str(RACINE / "userland/libs/mesures"),
                             "-o", str(b / "usb-gui"), str(RACINE / "userland/apps/usb/usb-gui.c")], check=True)
        subprocess.run(cc + ["-o", str(b / "cle-usb-probe"), str(RACINE / "tools/userland/cle-usb-probe.c")], check=True)
        subprocess.run([str(RACINE / "tools/release/build_fichiers.sh"), str(b / "fichiers-gui")], check=True)
        for nom in ("usb-gui", "cle-usb-probe", "fichiers-gui"):
            shutil.copy(b / nom, scen / "bin" / nom)
            (scen / "bin" / nom).chmod(0o755)
        (scen / "garde-vm-vivante").write_text("")
        (scen / "autorun").write_text("lsusb\nexport BO_ATELIER_OUVRE=15\nexport BO_AUTOSTART_APP=/bin/cle-usb-probe\ndesktop\n")
        self.disque = self.sortie / "disque.img"
        subprocess.run(["./mkdisk.sh", str(scen)], cwd=RACINE / "tools/userland",
                       env=dict(os.environ, IMAGE=str(self.disque)), check=True, stdout=subprocess.DEVNULL)
        # Une cle du commerce : un volume FAT32 sans table, deux fichiers.
        self.cle = self.sortie / "cle.img"
        with self.cle.open("wb") as f:
            f.truncate(256 << 20)
        subprocess.run(["mkfs.fat", "-F", "32", "-n", "VACANCES", str(self.cle)], check=True, stdout=subprocess.DEVNULL)
        lettre = self.sortie / "lettre.txt"
        lettre.write_text("Bonjour\n")
        for args in (["mmd", "-i", str(self.cle), "::/Photos"],
                     ["mcopy", "-i", str(self.cle), str(lettre), "::/Lettre de vacances.txt"],
                     ["mcopy", "-i", str(self.cle), str(lettre), "::/Photos/plage.txt"]):
            subprocess.run(args, check=True)
        self.systeme = self.sortie / "systeme.img"
        subprocess.run([sys.executable, str(RACINE / "tools/ci/fabrique-disque-gpt.py"), str(self.systeme), "--mio", "32"],
                       check=True, stdout=subprocess.DEVNULL)

    def demarre(self):
        self.socket = tempfile.mktemp(prefix="bo-usb-", suffix=".sock")
        accel = ["-enable-kvm", "-cpu", "host"] if self.o.accel == "kvm" else ["-cpu", "max"]
        self.qemu = subprocess.Popen(
            ["qemu-system-x86_64", *accel, "-drive", f"format=raw,file={self.o.boot}",
             "-drive", f"format=raw,file={self.disque}", "-m", "2048", "-smp", str(self.o.smp),
             "-device", "qemu-xhci,id=xhci", "-display", "none", "-no-reboot",
             "-monitor", f"unix:{self.socket},server,nowait", "-serial", f"file:{self.log}"],
            stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        self.mon = Moniteur(self.socket)

    # --- gestes ----------------------------------------------------------------
    def branche(self, image: Path, port: int = 1):
        self.n = getattr(self, "n", 0) + 1
        self.mon.cmd(f"drive_add 0 if=none,id=img{self.n},format=raw,cache=writeback,file={image}")
        self.mon.cmd(f"device_add usb-storage,bus=xhci.0,port={port},drive=img{self.n},removable=on,id=cle{self.n}")

    def retire(self):
        self.mon.cmd(f"device_del cle{self.n}")

    def bouton(self, nom: str, depuis: int = 0):
        """Clique le bouton `nom` du gestionnaire, la ou il dit l'avoir peint."""
        if not self.attend(rf"USB_BOUTON nom={nom} x=\d+ y=\d+", 20, depuis):
            return False
        time.sleep(0.6)
        m = re.findall(rf"USB_BOUTON nom={nom} x=(\d+) y=(\d+)", self.texte())[-1]
        self.clique(self.ox + int(m[0]), self.oy + int(m[1]))
        return True

    def outil(self, *args) -> tuple[int, bytes]:
        r = subprocess.run(args, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, env=dict(os.environ, LC_ALL="C.UTF-8"))
        return r.returncode, r.stdout

    def fsck(self) -> bool:
        with tempfile.NamedTemporaryFile(dir=self.sortie) as t:
            with self.cle.open("rb") as f:
                f.seek(1 << 20)
                shutil.copyfileobj(f, t)
            t.flush()
            code, sortie = self.outil("fsck.fat", "-n", "-v", t.name)
        if code:
            print(sortie.decode(errors="replace")[-600:])
        return code == 0

    # --- scenario ----------------------------------------------------------------
    def joue(self):
        pret = self.attend(r"USB_RELEVE ports=([1-9]\d*) appareils=0 cles=0", self.o.attente_boot)
        self.exige(pret is not None and int(pret.group(1)) >= 8, "le gestionnaire USB s'ouvre et compte les ports, rien n'est branche")
        g = self.attend(r"FENETRE_GEOMETRIE x=(-?\d+) y=(-?\d+) w=\d+ h=\d+ .*titre=P\S+ USB", 10)
        if not pret or not g:
            return
        self.ox, self.oy = int(g.group(1)) + 1, int(g.group(2)) + 33
        time.sleep(1.5)
        self.clique(self.ox + 40, self.oy + 420)  # devant la fenetre de la sonde
        self.capture("01-rien")

        avant = self.taille()
        self.mon.cmd("device_add usb-kbd,bus=xhci.0,port=2,id=clavier")
        self.exige(self.attend(r'BOUCHAUD_NOTIFICATION titre="Clavier branch\S+"', 15, avant) is not None,
                   "un clavier branche est annonce")
        self.exige(self.attend(r"USB_RELEVE ports=\d+ appareils=1", 10, avant) is not None, "le gestionnaire le montre sans rien demander")
        time.sleep(0.5)
        self.capture("02-clavier")
        self.mon.cmd("device_del clavier")
        self.exige(self.attend(r'BOUCHAUD_NOTIFICATION titre="Clavier d\S+branch\S+"', 15, avant) is not None,
                   "le clavier retire est annonce")

        # Une cle du commerce.
        avant = self.taille()
        self.branche(self.cle)
        m = self.attend(r"BOUCHAUD_CLE_MONTEE numero=\d+ elements=(\d+) .*lecture_seule=0", 25, avant)
        self.exige(m is not None and m.group(1) == "3", "une cle FAT32 du commerce est montee avec ses 3 elements")
        self.exige(self.attend(r'BOUCHAUD_NOTIFICATION titre="Cl\S+ USB pr\S+" detail="VACANCES', 10, avant) is not None,
                   "la cle prete est annoncee par son nom")
        time.sleep(1.5)
        self.capture("03-cle")

        # Formater, depuis l'interface.
        self.exige(self.bouton("formater", avant), "le gestionnaire propose de formater")
        self.exige(self.attend(r"USB_BOUTON nom=confirmer", 10, avant) is not None, "une confirmation est demandee")
        time.sleep(0.5)
        for _ in range(11):
            self.mon.cmd("sendkey backspace")
            time.sleep(0.12)
        # Le clavier est AZERTY : B, A (touche Q), N, C.
        for k in ("b", "q", "n", "c"):
            self.mon.cmd(f"sendkey {k}")
            time.sleep(0.25)
        self.capture("04-confirmation")
        self.bouton("confirmer", avant)
        self.exige(self.attend(r"BOUCHAUD_EFFACEMENT demande quoi=Cle\(\d+, .VACANCES., .BANC.\)", 10, avant) is not None,
                   "le noyau pose la question")
        time.sleep(1.5)
        self.exige("BOUCHAUD_CLE_FORMATEE" not in self.texte()[avant:], "rien n'est efface avant l'accord")
        self.capture("04-question")
        self.largeur = int((self.sortie / "04-question.ppm").read_bytes()[:20].split()[1])
        self.haut = banc_permissions.constante("src/gui/window.rs", r"const BAR_H: usize = (\d+)")
        self.garde = banc_permissions.constante("src/gui/atelier/question.rs", r"GARDE_MS: u64 = (\d+)") / 1000
        banc_permissions.Banc.repond(self, True)
        m = self.attend(r"BOUCHAUD_CLE_FORMATEE numero=\d+ resultat=(.*)", 60, avant)
        self.exige(m is not None and m.group(1).strip() == "ok", f"la cle est formatee ({m.group(1).strip() if m else 'rien'})")

        # `fsync` rendu : le contenu est deja sur la cle, fichier encore ouvert.
        m = self.attend(r"SONDE_CLE_DURABLE (-?\d+)", 60, avant)
        _, durable = self.outil("mtype", "-i", f"{self.cle}{PARTITION}", "::/a-supprimer.txt")
        self.exige(m is not None and m.group(1) == "0" and durable == b"durable\n",
                   f"un fichier synchronise est sur la cle au retour ({m and m.group(1)}, {durable[:40]!r})")

        # Une application ordinaire ecrit, puis change ce qu'elle a ecrit.
        m = self.attend(r"SONDE_CLE_ECRITE ([-\d ]+)", 60, avant)
        self.exige(m is not None and set(m.group(1).split()) == {"0"}, f"une application ecrit six elements ({m and m.group(1)})")
        m = self.attend(r"SONDE_CLE_CHANGEE ([-\d ]+)", 60, avant)
        self.exige(m is not None and set(m.group(1).split()) == {"0"}, "elle renomme, supprime et remplace")
        time.sleep(4)
        self.attend(r"BOUCHAUD_CLE_ECRITE .*attend=0", 60, avant)
        self.capture("05-ecrite")

        # Ejecter, puis juger de l'exterieur.
        avant = self.taille()
        self.exige(self.bouton("ejecter"), "le gestionnaire propose d'ejecter")
        self.exige(self.attend(r"BOUCHAUD_CLE_EJECTEE", 60, avant) is not None, "la cle est ejectee")
        time.sleep(1)
        self.capture("06-ejectee")
        self.retire()
        self.exige(self.attend(r"BOUCHAUD_CLE_RETIREE numero=\d+ ejectee=1 perdu=0", 15, avant) is not None, "retiree apres ejection : rien de perdu")
        time.sleep(1)
        self.exige(self.fsck(), "fsck.fat : le volume ecrit est sain")
        img = f"{self.cle}{PARTITION}"
        _, liste = self.outil("mdir", "-i", img, "-b", "-/", "::")
        noms = sorted(l for l in liste.decode(errors="replace").split("\n") if l)
        print("   ", noms)
        self.exige(len(noms) == 5 and not any("supprimer" in n or "a-renommer" in n for n in noms),
                   "la cle porte exactement ce que l'application a laisse")
        ok = True
        for nom, n in (("gros.bin", 12 * 1024 * 1024 + 345), ("petit.txt", 2000)):
            _, contenu = self.outil("mtype", "-i", img, f"::/{nom}")
            ok &= hashlib.sha256(contenu).digest() == hashlib.sha256(motif(n)).digest()
        self.exige(ok, "les contenus relus hors de la machine sont exacts")

        # Rebrancher : tout est relu.
        avant = self.taille()
        self.branche(self.cle)
        m = self.attend(r"SONDE_CLE_RELUE tour=1 ([-\d ]+) absent=1", 60, avant)
        self.exige(m is not None and set(m.group(1).split()) == {"0"}, f"rebranchee, l'application relit tout ({m and m.group(1)})")

        # Arrachee avant la fin d'une ecriture, puis rebranchee.
        self.attend(r"SONDE_CLE_TARD 0", 30, avant)
        avant = self.taille()
        self.retire()
        self.exige(self.attend(r"BOUCHAUD_CLE_RETIREE numero=\d+ ejectee=0 perdu=1", 15, avant) is not None
                   and self.attend(r'BOUCHAUD_NOTIFICATION titre="Cl\S+ retir\S+ trop t', 5, avant) is not None,
                   "arrachee avant la fin d'une ecriture : la personne est prevenue")
        time.sleep(1)
        avant = self.taille()
        self.branche(self.cle)
        m = self.attend(r"SONDE_CLE_RELUE tour=2 ([-\d ]+) absent=1", 60, avant)
        self.exige(m is not None and set(m.group(1).split()) == {"0"}, "les fichiers deja ecrits sont intacts")

        time.sleep(1)
        avant = self.taille()
        self.retire()
        self.exige(self.attend(r"BOUCHAUD_CLE_RETIREE numero=\d+ ejectee=0 perdu=0", 15, avant) is not None,
                   "retiree sans ejection mais tout etait ecrit : rien de perdu")
        self.exige(self.fsck(), "fsck.fat : le volume reste sain")

        # Une cle de demarrage Bouchaud OS.
        avant = self.taille()
        boutons = len(re.findall(r"USB_BOUTON nom=formater", self.texte()))
        empreinte = hashlib.sha256(self.systeme.read_bytes()).digest()
        self.branche(self.systeme)
        self.exige(self.attend(r"BOUCHAUD_CLE_MONTAGE numero=\d+ etat=systeme", 25, avant) is not None, "une cle Bouchaud OS est reconnue et protegee")
        time.sleep(2)
        self.capture("07-systeme")
        self.exige(len(re.findall(r"USB_BOUTON nom=formater", self.texte())) == boutons, "le gestionnaire ne propose pas de la formater")
        self.exige(hashlib.sha256(self.systeme.read_bytes()).digest() == empreinte, "elle n'a pas change d'un octet")
        # La vraie fenetre Fichiers : elle paniquait, faute d'une icone (2026-12-24).
        self.retire()
        time.sleep(2)
        avant = self.taille()
        self.branche(self.cle)
        self.attend(r"BOUCHAUD_CLE_MONTEE", 25, avant)
        self.exige(self.bouton("ouvrir", avant), "le gestionnaire propose d'ouvrir la cle")
        self.exige(self.attend(r"FENETRE_GEOMETRIE .*titre=(Fichiers|Explorateur)", 15, avant) is not None, "Fichiers s'ouvre sur la cle")
        time.sleep(3)
        self.capture("08-fichiers")
        self.exige(not FATAL.search(self.texte()), "aucune panique noyau")

    def bilan(self) -> int:
        print(f"BANC_USB controles_ok={self.oks} echecs={len(self.echecs)}")
        if self.echecs:
            print("BANC_USB_ECHEC " + " | ".join(self.echecs))
            return 1
        print("BANC_USB_OK")
        return 0


def main(argv):
    ap = argparse.ArgumentParser()
    ap.add_argument("--boot", required=True)
    ap.add_argument("--sortie", default="target/usb-bureau")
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
        print(f"BANC_USB_ECHEC raison={exc!r}")
    finally:
        banc.arrete()
    return banc.bilan()


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
