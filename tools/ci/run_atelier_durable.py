#!/usr/bin/env python3
"""BOUCHAUD_ATELIER_DURABLE_V1 : `/home/atelier` survit aux coupures, sous KVM.

Un NVMe virtuel (image creuse) porte la seule partition STATE, a la taille de
celle d'une machine installee. QEMU est TUE a chaque fois : ni sync ni arret.

  1  arbre de 3000 fichiers, un fichier de 40 Mio, droits, `sync`, puis une
     modification SANS sync laissee a l'ecriture differee ;
  2  tout est relu a l'identique, `target` (CACHEDIR.TAG) est ecarte ; puis un
     ecrivain incessant est coupe a un instant tire au hasard, N fois :
     chaque etat relu est coherent (x ecrit avant y, donc y <= x <= y+1).

  run_atelier_durable.py BOOTIMAGE STAGE CHARGEUR SORTIE [--coupures N]
"""
import argparse
import os
from pathlib import Path
import random
import re
import shutil
import subprocess
import time

ROOT = Path(__file__).resolve().parents[2]
TYPE_STATE = "B0DC8A5D-0001-4B0D-9E21-424F55434844"
DEBUT = """set -u
export PATH=/bin
B=/bin/busybox
i=0
until $B grep -q . /home/atelier/.pret 2>/dev/null || [ $i -ge 60 ]; do
  if [ -d /home/atelier ]; then echo oui > /home/atelier/.pret; fi
  $B sleep 1; i=$((i+1))
done
cd /home/atelier
"""
UN = DEBUT + """
$B mkdir -p depot/objets target vide .cache
for d in $($B seq 1 30); do
  $B mkdir depot/objets/$d
  for f in $($B seq 1 100); do echo "objet $d $f" > depot/objets/$d/$f; done
done
$B dd if=/dev/urandom of=depot/paquet bs=1048576 count=40 iflag=fullblock
$B stat -c 'BANC_PAQUET %s' depot/paquet
echo secret > jeton; $B chmod 600 jeton
echo 'Signature: 8a477f597d28d172789f06886806bc55' > target/CACHEDIR.TAG
echo gros > target/produit
echo cache > .cache/x
$B find depot jeton -type f | $B sort | $B xargs -n 200 $B sha256sum > manifeste
$B sync && echo BANC_SYNC_OK
$B mv depot/objets/30 depot/deplace
echo differe > depot/objets/1/1
$B rm depot/objets/2/2
$B sleep 8
echo BANC_UN_FINI
$B sleep 600
"""
DEUX = DEBUT + """
$B sha256sum -c manifeste > /tmp/c 2>/dev/null
echo "BANC_RELUS $($B grep -c ': OK' /tmp/c) $($B grep -vc ': OK' /tmp/c)"
[ "$($B cat depot/objets/1/1)" = differe ] && [ ! -e depot/objets/2/2 ] && [ -f depot/deplace/7 ] && [ ! -e depot/objets/30 ] && echo BANC_DIFFERE_OK
[ ! -e target ] && [ ! -e .cache ] && [ -d vide ] && echo BANC_JETABLE_OK
$B stat -c 'BANC_MODE %a' jeton
echo BANC_DEUX_FINI
n=0
[ -f x ] && echo "BANC_ETAT $($B cat x) $($B cat y)" && n=$($B cat x)
echo BANC_ECRIVAIN
while :; do n=$((n+1)); echo $n > x.n; $B mv x.n x; echo $n > y.n; $B mv y.n y; $B sync; done
"""


def disque(chemin):
    with chemin.open("xb") as f:
        f.truncate(96 << 30)
    subprocess.run(["/usr/sbin/sgdisk", "-n", "1:2048:0", "-t", f"1:{TYPE_STATE}", "-c", "1:BOUCHAUD-STATE", chemin],
                   check=True, stdout=subprocess.DEVNULL)


def archive(out, args, nom, script, de_plus=()):
    g = out / nom
    (g / "bin").mkdir(parents=True)
    (g / "lib").mkdir()
    for b in ("sh", "busybox"):
        shutil.copy(args.stage / "bin" / b, g / "bin" / b)
    shutil.copy(args.chargeur / "lib/ld-musl-x86_64.so.1", g / "lib")
    for fichier in de_plus:
        shutil.copy(fichier, g / "bin")
    (g / "banc.sh").write_text(script)
    (g / "autorun").write_text("console-async off\n/bin/sh /banc.sh\n")
    image = out / f"{nom}.img"
    subprocess.run([ROOT / "tools/userland/mkdisk.sh", g], env=dict(os.environ, IMAGE=str(image)), check=True,
                   stdout=subprocess.DEVNULL)
    return image


def demarre(args, out, image, journal, jusqua, delai, sursis=0.0, reseau=("-nic", "none")):
    log = out / journal
    vm = subprocess.Popen(["qemu-system-x86_64", "-accel", args.accel, "-cpu", "host" if args.accel == "kvm" else "max",
                           "-smp", "4", "-m", "4096", "-display", "none", *reseau, "-no-reboot",
                           "-drive", f"format=raw,snapshot=on,file={args.boot}", "-drive", f"format=raw,snapshot=on,file={image}",
                           "-drive", f"format=raw,if=none,id=n,cache=writeback,file={out / 'nvme.img'}",
                           "-device", "nvme,drive=n,serial=ATELIER", "-serial", f"file:{log}"])
    fin = time.monotonic() + delai
    try:
        while True:
            texte = re.sub(r"\x1b\[[0-9;]*m", "", log.read_text(errors="replace")) if log.exists() else ""
            if jusqua in texte:
                time.sleep(sursis)
                return re.sub(r"\x1b\[[0-9;]*m", "", log.read_text(errors="replace"))
            if "KERNEL PANIC" in texte or vm.poll() is not None or time.monotonic() > fin:
                raise SystemExit(f"ATELIER_DURABLE_ECHEC {journal} : {jusqua} absent")
            time.sleep(0.3)
    finally:
        vm.kill()
        vm.wait()


def exige(condition, message):
    if not condition:
        raise SystemExit("ATELIER_DURABLE_ECHEC " + message)


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    for nom in ("boot", "stage", "chargeur", "sortie"):
        p.add_argument(nom, type=Path)
    p.add_argument("--coupures", type=int, default=12)
    p.add_argument("--accel", choices=("kvm", "tcg"), default="kvm")
    args = p.parse_args()
    out = args.sortie.resolve()
    out.mkdir(parents=True)
    disque(out / "nvme.img")
    un, deux = archive(out, args, "un", UN), archive(out, args, "deux", DEUX)
    t = demarre(args, out, un, "un.log", "BANC_UN_FINI", 240)
    exige("BANC_SYNC_OK" in t, "sync refuse")
    exige(f"BANC_PAQUET {40 << 20}" in t, "fichier de 40 Mio non cree")
    for ligne in re.findall(r"ATELIER_(?:MONTE|COMMIT).*", t):
        print(ligne)
    t = demarre(args, out, deux, "deux.log", "BANC_ECRIVAIN", 240, 1.0)
    print(*re.findall(r"ATELIER_MONTE.*", t))
    # 3002 fichiers au manifeste : 1/1 modifie ; 2/2 supprime et les 100
    # deplaces sont absents (BusyBox ne les compte que sur stderr).
    exige("BANC_RELUS 2900 1" in t, "contenus relus differents")
    for marque in ("BANC_DIFFERE_OK", "BANC_JETABLE_OK", "BANC_MODE 600"):
        exige(marque in t, marque)
    dernier = 0
    for n in range(args.coupures):
        t = demarre(args, out, deux, f"coupure-{n}.log", "BANC_ECRIVAIN", 240, random.uniform(0.05, 2.5))
        exige("ATELIER_MONTE" in t, f"coupure {n} : montage refuse")
        x, y = map(int, re.search(r"BANC_ETAT (\d+) (\d+)", t).groups())
        exige(y <= x <= y + 1 and x >= dernier, f"coupure {n} : x={x} y={y} apres {dernier}")
        dernier = y
    print(f"ATELIER_DURABLE_OK coupures={args.coupures} dernier_compteur={dernier}")


if __name__ == "__main__":
    main()
