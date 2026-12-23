#!/usr/bin/env python3
"""BOUCHAUD_APPLICATIONS_DURABLES_V1 : un logiciel installe survit au redemarrage.

  1  reseau present : `bopkg install` d'un logiciel et de ses dependances ;
  2  QEMU tue puis relance SANS reseau : le systeme repose les liens seul, le
     programme tourne, puis se desinstalle ;
  3  toujours sans reseau : il est bien parti, les autres paquets restent.

  run_applications_durables.py BOOTIMAGE STAGE CHARGEUR BOPKG SORTIE
"""
import argparse
from pathlib import Path
import re

from run_atelier_durable import DEBUT, archive, demarre, disque, exige

UN = DEBUT + """
/bin/bopkg update && /bin/bopkg install file && /bin/bopkg install jq
$B readlink /usr/bin/file
/usr/bin/file /bin/busybox && echo BANC_TOURNE_OK
$B sync && echo BANC_UN_FINI
$B sleep 600
"""
DEUX = DEBUT + """
i=0
until [ -e /var/lib/.bopkg-repose ] || [ $i -ge 40 ]; do $B usleep 250000; i=$((i+1)); done
/usr/bin/file /bin/busybox && echo BANC_TOURNE_OK
echo '{"a":[1,42]}' | /usr/bin/jq -c '.a[1]' | $B sed 's/^/BANC_JQ /'
/bin/bopkg remove file && [ ! -e /usr/bin/file ] && echo BANC_RETIRE_OK
$B sync && echo BANC_DEUX_FINI
$B sleep 600
"""
TROIS = DEBUT + """
i=0
until [ -e /var/lib/.bopkg-repose ] || [ $i -ge 40 ]; do $B usleep 250000; i=$((i+1)); done
[ ! -e /usr/bin/file ] && [ ! -e .logiciels/racine/usr/bin/file ] && echo BANC_ABSENT_OK
echo '{"a":[1,42]}' | /usr/bin/jq -c '.a[1]' | $B sed 's/^/BANC_JQ /'
/bin/bopkg list | $B sed 's/^/BANC_LISTE /'
echo BANC_TROIS_FINI
$B sleep 600
"""


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    for nom in ("boot", "stage", "chargeur", "bopkg", "sortie"):
        p.add_argument(nom, type=Path)
    p.add_argument("--accel", choices=("kvm", "tcg"), default="kvm")
    args = p.parse_args()
    out = args.sortie.resolve()
    out.mkdir(parents=True)
    disque(out / "nvme.img")
    reseau = ("-netdev", "user,id=n0", "-device", "e1000,netdev=n0")
    t = demarre(args, out, archive(out, args, "un", UN, [args.bopkg]), "un.log", "BANC_UN_FINI", 180, 1.0, reseau)
    exige("BANC_TOURNE_OK" in t and "/home/atelier/.logiciels/racine/usr/bin/file" in t, "installation")
    t = demarre(args, out, archive(out, args, "deux", DEUX, [args.bopkg]), "deux.log", "BANC_DEUX_FINI", 120, 1.0)
    print(*re.findall(r"(?:BOPKG_REPOSE|ATELIER_MONTE).*", t), sep="\n")
    for marque in ("BANC_TOURNE_OK", "BANC_JQ 42", "BANC_RETIRE_OK"):
        exige(marque in t, "deuxieme demarrage : " + marque)
    t = demarre(args, out, archive(out, args, "trois", TROIS, [args.bopkg]), "trois.log", "BANC_TROIS_FINI", 120, 1.0)
    for marque in ("BANC_ABSENT_OK", "BANC_JQ 42", "BANC_LISTE jq"):
        exige(marque in t, "troisieme demarrage : " + marque)
    exige(not re.search(r"BANC_LISTE file\s", t), "file encore liste")
    print("APPLICATIONS_DURABLES_OK")


if __name__ == "__main__":
    main()
