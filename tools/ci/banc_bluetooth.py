#!/usr/bin/env python3
"""BOUCHAUD_BLUETOOTHD_V1, dans QEMU : une vraie chaine USB, une fausse cle
(`cle_bluetooth.py`), et `bluetoothd` hors du noyau entre les deux.

  tools/ci/banc_bluetooth.py --boot BOOT --sortie DOSSIER

  * le controleur s'amorce, la recherche voit le clavier et l'enceinte ;
  * le clavier s'apparie, se chiffre, et ce qu'il tape arrive au shell ;
  * l'enceinte s'apparie et recoit du son code ;
  * un clavier hostile ne casse rien ; `bluetoothd` tue repart au premier ordre.
"""
import argparse
import os
import random
import re
import shutil
import subprocess
import sys
import tempfile
import time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from banc_bureau_ring3_entrees import FATAL  # noqa: E402
from cle_bluetooth import CLAVIER, ENCEINTE, Cle, Controleur  # noqa: E402

RACINE = Path(__file__).resolve().parents[2]
# Codes HID des touches, sur un clavier francais.
HID = dict(zip("bcdefghijklnoprstuvxy", (5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 17, 18, 19, 21, 22, 23, 24, 25, 27, 28)))
HID |= {"a": 0x14, "z": 0x1A, "q": 4, "m": 0x33, " ": 0x2C, "-": 0x23, "\n": 0x28}
# `fond` joue pendant que le shell passe a la suite, `lit` rend une ligne tapee,
# `tue` arrete un programme par son nom.
OUTILS = r"""
#include <dirent.h>
#include <signal.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/wait.h>
#include <unistd.h>
int main(int n, char **v) {
  char l[256];
  if (!strcmp(v[1], "lit")) { printf("LU %s", fgets(l, sizeof l, stdin) ? l : "rien"); return 0; }
  if (!strcmp(v[1], "tue")) {
    DIR *d = opendir("/proc");
    for (struct dirent *e; (e = readdir(d));) {
      snprintf(l, sizeof l, "/proc/%s/cmdline", e->d_name);
      FILE *f = atoi(e->d_name) ? fopen(l, "r") : 0;
      if (!f) continue;
      size_t k = fread(l, 1, sizeof l - 1, f); l[k] = 0; fclose(f);
      if (strstr(l, v[2])) printf("TUE %d\n", kill(atoi(e->d_name), SIGKILL));
    }
    return 0; }
  pid_t p = fork();
  if (p) { waitpid(p, 0, 0); return 0; }
  if (!fork()) execl("/bin/dspton", "dspton", (char *)0);
  _exit(0); }
"""
adresse = lambda a: ":".join(f"{o:02x}" for o in a)


def hostile(alea):
    """Un clavier qui repond n'importe quoi, puis presque juste."""
    def dit(cid, c):
        sortie = []
        for _ in range(alea.randrange(1, 4)):
            m = bytearray(alea.randbytes(alea.randrange(0, 120)))
            if m and alea.random() < 0.5:
                m[0] = alea.choice((2, 3, 4, 5, 0x11, 0x09, 0x05, 0x13, 0x1B, 0x01))
            sortie.append((alea.choice((4, 6, cid)), bytes(m)))
        return sortie
    return dit


class Banc:
    def __init__(self, boot: Path, sortie: Path):
        self.boot, self.sortie, self.ok, self.faux = boot, sortie, 0, []
        sortie.mkdir(parents=True, exist_ok=True)

    def exige(self, vrai, quoi):
        print(("OK    " if vrai else "ECHEC ") + quoi, flush=True)
        self.ok += bool(vrai)
        if not vrai:
            self.faux.append(quoi)
        return vrai

    def demarre(self, nom, autorun, controleur):
        self.tmp = Path(tempfile.mkdtemp(prefix="bo-bt-"))
        scen = self.tmp / "scen"
        scen.mkdir()
        (scen / "garde-vm-vivante").write_text("")
        (scen / "autorun").write_text(autorun)
        (scen / "bin").mkdir()
        (self.tmp / "outil.c").write_text(OUTILS)
        for sortie, source in (("outil", self.tmp / "outil.c"), ("dspton", RACINE / "tools/userland/dsp-ton.c")):
            subprocess.run(["musl-gcc", "-O2", "-static-pie", "-fPIE", "-o", str(scen / "bin" / sortie), str(source), "-lm"], check=True)
        disque = self.tmp / "disque.img"
        subprocess.run(["./mkdisk.sh", str(scen)], cwd=RACINE / "tools/userland", env=dict(os.environ, IMAGE=str(disque)), check=True, stdout=subprocess.DEVNULL)
        shutil.copy(self.boot, self.tmp / "boot.bin")
        self.c, self.cle = controleur, Cle(str(self.tmp / "usb.sock"), controleur)
        self.serie = self.sortie / f"serie-{nom}.log"
        accel = ["-enable-kvm", "-cpu", "host"] if os.access("/dev/kvm", os.W_OK) else ["-accel", "tcg", "-cpu", "max"]
        self.qemu = subprocess.Popen(
            ["qemu-system-x86_64", *accel, "-m", "1024", "-smp", "2", "-display", "none", "-no-reboot",
             "-drive", f"format=raw,file={self.tmp / 'boot.bin'}", "-drive", f"format=raw,file={disque}",
             "-device", "qemu-xhci,id=xhci", "-chardev", f"socket,id=bt,path={self.tmp / 'usb.sock'}",
             "-device", "usb-redir,chardev=bt,bus=xhci.0", "-audiodev", "none,id=son", "-device", "intel-hda", "-device", "hda-duplex,audiodev=son",
             "-serial", f"file:{self.serie}"],
            stdout=subprocess.DEVNULL, stderr=(self.sortie / f"qemu-{nom}.log").open("w"))

    def texte(self):
        if not self.serie.exists():
            return ""
        t = re.sub(r"\x1b\[[0-9;]*[A-Za-z]|\r", "", self.serie.read_text(errors="replace"))
        # `=` quand les charges n'ont pas change depuis la ligne d'avant, sinon les charges.
        return re.sub(r"^\[[0-9:]+\]\[(?:=|CPU=[^]]*)\]\[FPS: [^]]*\] ", "", t, flags=re.M)

    def attend(self, motif, delai=60, depuis=0, avant=None):
        fin = time.monotonic() + delai
        while time.monotonic() < fin and self.qemu.poll() is None:
            texte = self.texte()
            if avant:
                texte, limite, _ = texte.partition(avant)
            m = re.compile(motif, re.M).search(texte, depuis)
            if m:
                return m
            if avant and limite:
                break
            time.sleep(0.2)
        return None

    def premier_scan(self, ligne):
        # Le scan après relance ne doit jamais valider le premier.
        fin = "+ bluetooth connecte "
        if self.attend("^" + re.escape(ligne), 40, avant=fin):
            return True
        texte, limite, _ = self.texte().partition(fin)
        # Ne publier aucun contenu arbitraire du journal série.
        print("BT_SCAN_DIAGNOSTIC", "connexion_vue=", bool(limite),
              "annonces=", texte.count(" rssi="),
              "adresse=", texte.count(ligne.split()[0]),
              "ligne_non_ancree=", texte.count(ligne),
              "nom=", texte.count(ligne.split(" ", 3)[3]),
              "erreurs=", texte.count("bluetooth: "), flush=True)
        return False

    def finit(self, nom):
        t = self.texte()
        self.exige(not re.search(FATAL, t), f"{nom} : aucune faute du noyau")
        self.exige(self.cle.erreur is None, f"{nom} : la cle n'a rien vu de faux ({self.cle.erreur})")
        self.qemu.kill()
        self.qemu.wait()
        shutil.rmtree(self.tmp, ignore_errors=True)

    def juste(self):
        phrase = "ecrit-sans-fil\n"
        c = Controleur(frappes=[(0, HID[t]) for t in phrase])
        a, e = adresse(CLAVIER), adresse(ENCEINTE)
        self.demarre("juste", f"lsusb\nbluetooth demarre\nbluetooth scan\nbluetooth connecte {a} 6 1\n/bin/outil lit\n/bin/outil fond\nbluetooth connecte {e} 8 2\n/bin/outil tue bluetoothd\nbluetooth scan\necho BT_FIN\n", c)
        self.exige(self.attend(r"BOUCHAUD_SERVICE programme=/bin/bluetoothd pid=\d+ confine=1", 90), "bluetoothd est lance, confine")
        if not self.exige(self.attend(r"BOUCHAUD_BT etape=Amorce statut=OK"), "le controleur est amorce par bluetoothd"):
            return self.finit("juste")
        self.exige(self.premier_scan(f"{a} rssi=-56 type=1 Clavier du banc"), "la recherche voit le clavier et son nom")
        self.exige(self.premier_scan(f"{e} rssi=-48 type=2 Enceinte du banc"), "la recherche voit l'enceinte")
        m = self.attend(r"etat=Actif evenements_d_entree=(\d+)", 40)
        self.exige(c.cle_juste, "le clavier et la machine calculent la meme cle")
        self.exige(m and int(m.group(1)) == 2 * len(phrase), f"chaque touche arrive une fois ({m and m.group(1)} evenements)")
        self.exige(0x0406 in c.journal, "a la fin, la liaison est raccrochee")
        self.exige(self.attend(r"BOUCHAUD_BT enceinte joue bitpool=\d+", 40), "l'enceinte s'apparie, se chiffre et s'ouvre")
        self.exige(self.attend(r"^LU ecrit-sans-fil", 40), "ce que le clavier a tape est lu par un programme")
        self.attend(r"BOUCHAUD_BT enceinte fin", 40)
        # En-tete RTP, un octet qui compte les trames, puis les trames SBC (0x9C).
        trames = sum(p[12] & 15 for p in c.paquets if len(p) > 13 and p[0] == 0x80 and p[13] == 0x9C)
        self.exige(trames > 4 * 375, f"l'enceinte recoit le son, code ({trames} trames, 375 par seconde)")
        m = self.attend(r"^TUE 0", 20)
        self.exige(m and self.attend(r"BOUCHAUD_SERVICE programme=/bin/bluetoothd pid=\d+ confine=1", 20, m.end()), "tue, bluetoothd repart au premier ordre")
        self.exige(m and self.attend(rf"^{a} rssi=", 40, m.end()), "et la recherche aboutit")
        self.exige(self.attend(r"^BT_FIN", 40), "les ordres rendent la main")
        self.finit("juste")

    def hostile(self):
        a = adresse(CLAVIER)
        n = 6
        self.demarre("hostile", "lsusb\nbluetooth demarre\n" + f"bluetooth connecte {a} 3 1\n" * n + "bluetooth scan\necho BT_FIN\n", Controleur(hostile=hostile(random.Random(5))))
        self.exige(self.attend(r"^BT_FIN", 150), "un clavier hostile ne bloque personne")
        t = self.texte()
        self.exige(len(re.findall(r"^bluetooth: ", t, re.M)) + len(re.findall(r"^etat=", t, re.M)) == n, "chaque connexion finit par une raison")
        self.exige(re.search(rf"^{a} rssi=", t, re.M), "la radio sert encore apres lui")
        self.exige("PANIQUE" not in t, "bluetoothd n'a pas faute")
        self.finit("hostile")


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--boot", type=Path, required=True)
    p.add_argument("--sortie", type=Path, required=True)
    o = p.parse_args()
    b = Banc(o.boot.resolve(), o.sortie.resolve())
    b.juste()
    b.hostile()
    print(f"BANC_BLUETOOTH controles_ok={b.ok} echecs={len(b.faux)}")
    print("BANC_BLUETOOTH_OK" if not b.faux else "BANC_BLUETOOTH_ECHEC")
    return bool(b.faux)


if __name__ == "__main__":
    sys.exit(main())
