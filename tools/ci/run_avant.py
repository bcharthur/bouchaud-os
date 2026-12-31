#!/usr/bin/env python3
"""BOUCHAUD_AVANT_V1 : `/avant` rend le grand volume tel qu'il etait, sous KVM.

Le meme NVMe virtuel que `run_atelier_durable.py`, et QEMU TUE a chaque fois.
L'horloge de la machine avance d'un jour par demarrage.

  1. un projet : un petit fichier, un gros, un lien, un jeton ;
  2. le lendemain il est modifie, vide de son gros fichier, puis `/avant` montre
     la veille a l'octet pres. Ecrire, creer, effacer, renommer, deplacer, changer
     les droits y sont refuses, en root ; effacer TOUT le volume n'y change rien ;
  3. chaque jour suivant change le projet : il reste douze etats au plus, et
     chacun rend exactement ce que son jour contenait.

`--plein` joue a la place le disque plein (65 Gio ecrits) : l'etat d'avant rend sa
place, et ce que la personne enregistre passe toujours.

  run_avant.py BOOTIMAGE STAGE CHARGEUR SORTIE [--jours N] [--plein]
"""
import argparse
import re
import sys
from datetime import datetime, timedelta
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from run_atelier_durable import DEBUT, archive, demarre, disque  # noqa: E402

UN = DEBUT + """
$B mkdir -p projet/src .ssh
echo un > projet/note; echo cle > .ssh/id; $B ln -s note projet/lien
$B dd if=/dev/urandom of=projet/src/gros bs=1048576 count=9 iflag=fullblock 2>/dev/null
$B sha256sum projet/src/gros | $B cut -d' ' -f1 > projet/somme
$B sync && echo BANC_UN_FINI
$B sleep 600
"""
DEUX = DEBUT + """
echo deux > projet/note; $B rm projet/src/gros; $B sync
J="$($B ls /avant | $B tail -1)"
echo "BANC_JOUR [$J]"
A="/avant/$J"
[ "$($B cat "$A/projet/note")" = un ] && [ "$($B cat "$A/projet/lien")" = un ] && echo BANC_VEILLE_OK
[ "$($B sha256sum "$A/projet/src/gros" | $B cut -d' ' -f1)" = "$($B cat "$A/projet/somme")" ] && echo BANC_GROS_OK
$B stat -c 'BANC_TAILLE %s' "$A/projet/src/gros"
refus=0
r() { "$@" 2>/dev/null || refus=$((refus+1)); }
r $B sh -c "echo x > '$A/projet/note'"
r $B sh -c "echo x >> '$A/projet/src/gros'"
r $B sh -c "echo x > '$A/neuf'"
r $B sh -c "echo x > /avant/neuf"
r $B mkdir "$A/dossier"
r $B rm "$A/projet/note"
r $B rm -rf "$A/projet"
r $B rm -rf /avant
r $B rmdir "$A"
r $B mv "$A/projet" /home/atelier/vole
r $B mv "$A" /avant/autre
r $B mv /home/atelier/projet/note "$A/projet/note"
r $B chmod 777 "$A/projet/note"
r $B ln -s /tmp "$A/lien"
r $B truncate -s 0 "$A/projet/src/gros"
echo "BANC_REFUS $refus"
$B rm -rf projet .ssh
$B sync
[ "$($B cat "$A/projet/note")" = un ] && [ "$($B sha256sum "$A/projet/src/gros" | $B cut -d' ' -f1)" = "$($B cat "$A/projet/somme")" ] && echo BANC_TOUT_EFFACE_OK
$B cp -a "$A/projet" projet
$B sha256sum projet/src/gros | $B grep -q "$($B cat projet/somme)" && [ "$($B cat projet/note)" = un ] && echo BANC_REPRIS_OK
echo change >> projet/note && [ "$($B cat "$A/projet/note")" = un ] && echo BANC_COPIE_LIBRE_OK
$B sync && echo BANC_DEUX_FINI
$B sleep 600
"""
JOUR = DEBUT + """
$B date -u +%Y-%m-%d > /tmp/j; j=$($B cat /tmp/j)
for d in /avant/*; do echo "BANC_AVANT [${d##*/}] $($B cat "$d/projet/note" | $B tr '\\n' ' ')"; done
echo "$j" > projet/note; $B dd if=/dev/urandom of=projet/src/gros bs=1048576 count=9 iflag=fullblock 2>/dev/null
$B sha256sum projet/src/gros | $B cut -d' ' -f1 > projet/somme
for d in /avant/*; do [ -e "$d/projet/src/gros" ] || { echo "BANC_SANS_GROS [${d##*/}]"; continue; }; [ "$($B sha256sum "$d/projet/src/gros" | $B cut -d' ' -f1)" = "$($B cat "$d/projet/somme")" ] || echo "BANC_ABIME [$d]"; done
$B sync && echo BANC_JOUR_FINI
$B sleep 600
"""
# Trois etats jamais visites depuis le demarrage : un programme reste dans le
# premier pendant que les deux autres s'ouvrent ; le quatrieme se lit par un lien.
# Puis deux etats sont occupes a la fois pendant que tous s'ouvrent.
RESTE = DEBUT + """
set -- $($B ls /avant | $B cut -c1-10 | $B sort -u | $B tail -5 | $B head -4)
D() { for d in /avant/$1*; do echo "$d"; return; done; }
$B stat -c 'BANC_MODE %a' "$(D $1)"
cd "$(D $1)/projet/src"
[ "$($B cat ../note)" = $1 ] && [ "$($B cat "$(D $2)/projet/note")" = $2 ] && [ "$($B cat "$(D $3)/projet/note")" = $3 ] && echo BANC_TROIS_OK
[ "$($B cat ../note)" = $1 ] && [ "$($B sha256sum gros | $B cut -d' ' -f1)" = "$($B cat ../somme)" ] && echo BANC_RESTE_OK
$B ln -s "$(D $4)" /tmp/lien
[ "$($B ls /tmp/lien/projet | $B wc -l)" = 4 ] && [ "$($B cat /tmp/lien/projet/lien)" = $4 ] && echo BANC_PAR_LIEN_OK
( cd "$(D $2)/projet/src" && $B sleep 6; [ "$($B cat ../note)" = $2 ] && echo BANC_DEUX_OCCUPES_OK ) &
$B sleep 3; for i in 1 2 3; do for d in /avant/*; do $B ls "$d/projet" >/dev/null; done; done
[ "$($B cat ../note)" = $1 ] && echo BANC_RESTE_ENCORE_OK
wait; echo BANC_RESTE_FINI
$B sleep 600
"""


# Des fichiers de 256 Mio : 134 la veille, effaces, puis 134 autres ne tiennent pas
# avec eux dans les 64 Gio du volume. Une seconde entre deux : la memoire de la
# machine virtuelle se rend entre deux enregistrements.
REMPLIT = DEBUT + """
$B rm -f gros-*
for i in $($B seq 1 134); do
  $B dd if=/dev/zero of=gros-$i bs=1048576 count=256 2>/dev/null; echo "$i" >> gros-$i
  $B sync || echo "BANC_SYNC_REFUSE $i"
  $B sleep 1
done
echo dernier > note; $B sync && echo BANC_NOTE_OK
[ "$($B tail -c 4 gros-134)" = 134 ] && [ "$($B ls gros-* | $B wc -l)" = 134 ] && echo BANC_PLEIN_FINI
$B sleep 600
"""
RELIT = DEBUT + """
echo "BANC_NOTE [$($B cat note)] $($B ls gros-* | $B wc -l) $($B ls /avant | $B wc -l)"
for i in 1 67 134; do [ "$($B tail -c $((${#i}+1)) gros-$i)" = "$i" ] || echo BANC_FAUX; done; echo BANC_RELU_FINI
$B sleep 600
"""


def exige(condition, message):
    if not condition:
        raise SystemExit("AVANT_ECHEC " + message)


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    for nom in ("boot", "stage", "chargeur", "sortie"):
        p.add_argument(nom, type=Path)
    p.add_argument("--jours", type=int, default=16)
    p.add_argument("--plein", action="store_true")
    p.add_argument("--accel", choices=("kvm", "tcg"), default="kvm")
    args = p.parse_args()
    out = args.sortie.resolve()
    out.mkdir(parents=True)
    disque(out / "nvme.img")
    depart = datetime(2026, 12, 1, 10, 0)

    def tour(jour, image, jusqua, delai=240):
        quand = depart + timedelta(days=jour)
        return demarre(args, out, image, f"jour-{jour}.log", jusqua, delai, 0.5,
                       ("-nic", "none", "-rtc", f"base={quand:%Y-%m-%dT%H:%M:%S}"))

    if args.plein:
        remplit = archive(out, args, "remplit", REMPLIT)
        t = tour(0, remplit, "BANC_PLEIN_FINI", 1800)
        exige("BANC_SYNC_REFUSE" not in t, "le premier remplissage tient")
        t = tour(1, remplit, "BANC_PLEIN_FINI", 1800)
        print(*re.findall(r"ATELIER_AVANT_OUBLIE.*|BANC_SYNC_REFUSE.*|ATELIER_ECHEC.*", t), sep="\n")
        exige("raison=place" in t and "BANC_SYNC_REFUSE" not in t and "BANC_NOTE_OK" in t, "l'etat d'avant n'a pas cede sa place")
        t = tour(2, archive(out, args, "relit", RELIT), "BANC_RELU_FINI")
        exige("BANC_NOTE [dernier] 134 " in t and "BANC_FAUX" not in t and "ABIME" not in t, "relu apres le disque plein")
        print("AVANT_PLEIN_OK")
        return
    tour(0, archive(out, args, "un", UN), "BANC_UN_FINI")
    t = tour(1, archive(out, args, "deux", DEUX), "BANC_DEUX_FINI")
    print(*re.findall(r"BANC_(?:JOUR|TAILLE|REFUS).*|BOUCHAUD_AVANT.*", t), sep="\n")
    exige("BANC_JOUR [2026-12-01 11h0" in t, "la veille, a l'heure de Paris")
    for marque in ("BANC_VEILLE_OK", "BANC_GROS_OK", f"BANC_TAILLE {9 << 20}", "BANC_REFUS 15", "BANC_TOUT_EFFACE_OK",
                   "BANC_REPRIS_OK", "BANC_COPIE_LIBRE_OK"):
        exige(marque in t, marque)
    jour = archive(out, args, "jour", JOUR)
    for n in range(2, args.jours):
        t = tour(n, jour, "BANC_JOUR_FINI")
        exige("BANC_ABIME" not in t and "ATELIER_AVANT_OUBLIE" not in t and "ILLISIBLE" not in t, f"jour {n} : etat d'avant abime")
        # Un seul etat n'a pas le gros fichier : celui pris juste apres son effacement.
        sans = re.findall(r"BANC_SANS_GROS \[(\d{4}-\d\d-\d\d)", t)
        exige(all(d == "2026-12-02" for d in sans) and len(sans) <= 1, f"jour {n} : gros fichier absent de {sans}")
        etats = re.findall(r"BANC_AVANT \[(\d{4}-\d\d-\d\d) \d\dh\d\d\] (.*?) *$", t, re.M)
        exige(1 <= len(etats) <= 12, f"jour {n} : {len(etats)} etats")
        for date, note in etats:
            if date >= "2026-12-03":
                exige(note == date, f"jour {n} : {date} rend « {note} »")
    print("ETATS", " ".join(d for d, _ in etats))
    exige(len(etats) == min(12, args.jours - 2), f"{len(etats)} etats au dernier jour")
    t = tour(args.jours, archive(out, args, "reste", RESTE), "BANC_RESTE_FINI")
    for marque in ("BANC_MODE 555", "BANC_TROIS_OK", "BANC_RESTE_OK", "BANC_PAR_LIEN_OK", "BANC_RESTE_ENCORE_OK", "BANC_DEUX_OCCUPES_OK"):
        exige(marque in t, marque)
    print(f"AVANT_OK jours={args.jours} etats={len(etats)}")


if __name__ == "__main__":
    main()
