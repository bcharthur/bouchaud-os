#!/usr/bin/env bash
#
# La profondeur de file NVMe, MESUREE au lieu d'etre annoncee.
#
# # Ce que ce scenario existe pour empecher
#
# Partitionner les ressources DMA par emplacement rend une profondeur
# superieure a un POSSIBLE et SURE. Elle ne la rend pas ATTEINTE.
#
# Le journal du sondage GPT le montrait sans ambiguite : quatre emplacements
# alloues, et huit commandes d'affilee toutes sur `emplacement=0`. Le seul
# appelant du pilote etait sequentiel. Une profondeur qu'aucun appelant
# n'exerce est une profondeur imaginaire, et l'annoncer dans le descripteur de
# la couche bloc serait un mensonge que rien ne contredirait.
#
# `nvme-parallele` lance quatre lecteurs, sur des blocs distincts, et publie le
# maximum d'emplacements reellement occupes ensemble.
#
# # Ce qui est verifie
#
#   1. les quatre emplacements sont alloues, avec leurs ressources propres ;
#   2. toutes les lectures reussissent -- une profondeur obtenue en perdant des
#      donnees ne vaut rien ;
#   3. la profondeur atteinte est SUPERIEURE A UN ;
#   4. les emplacements sont RENDUS : la sonde tourne trois fois, et les
#      passages suivants doivent repartir d'un pot plein. Une fuite d'un
#      emplacement par passage finirait par bloquer le pilote, et ne se verrait
#      pas sur un seul essai.
set -uo pipefail
cd "$(dirname "$0")/../.."

BOOT=${1:?usage: run_nvme_parallele.sh BOOTIMAGE [LOG]}
LOG=${2:-target/nvme-parallele-ci/nvme-parallele.log}
RACINE=$(dirname "$LOG")
DISQUE="$RACINE/disque.img"
SCENARIO="$RACINE/scenario.img"

mkdir -p "$RACINE"
rm -f "$LOG" "$DISQUE" "$SCENARIO"

python3 tools/ci/fabrique-disque-gpt.py "$DISQUE" --mio 64 || exit 1

if [[ ${BO_NVME_MESURE:-0} == 1 ]]; then
    # DISQUE vient d'être créé dans le répertoire de ce passage.
    python3 - "$DISQUE" <<'IMAGE'
import sys
with open(sys.argv[1], "r+b") as image:
    image.seek(8192 * 512)
    for lba in range(8192, 16384):
        image.write(lba.to_bytes(8, "little") * 64)
IMAGE
fi

python3 - "$SCENARIO" <<'PY'
import sys, tarfile
from pathlib import Path
image = Path(sys.argv[1])
autorun = image.parent / "autorun"
autorun.write_text(
    "journal off\n"
    "echo NVME_PAR_BEGIN\n"
    # Trois passages : le premier mesure, les suivants prouvent que les
    # emplacements sont rendus.
    "nvme-parallele\n"
    "nvme-parallele\n"
    "nvme-parallele\n"
    "echo NVME_PAR_FIN\n"
    "poweroff\n",
    encoding="ascii",
)
with tarfile.open(image, "w", format=tarfile.USTAR_FORMAT) as tar:
    info = tar.gettarinfo(str(autorun), arcname="./autorun")
    info.uid = info.gid = 0
    info.uname = info.gname = "root"
    info.mode = 0o644
    with autorun.open("rb") as src:
        tar.addfile(info, src)
with image.open("ab") as out:
    out.write(b"\0" * (4 * 1024 * 1024))
PY

support="$DISQUE"
if [[ ${BO_NVME_RETARD:-0} == 1 ]]; then
    [[ ${BO_NVME_MESURE:-0} == 1 ]] || { echo 'Le retard demande le profil de charge' >&2; exit 1; }
    socket_dir=$(mktemp -d) || exit 1
    "${NBDKIT:-nbdkit}" -f -r -U "$socket_dir/nbd" "${NBDKIT_PYTHON:-python}" \
        tools/ci/stockage/nvme_retard.py "image=$DISQUE" "serie=$LOG" >"$RACINE/nbdkit.log" 2>&1 &
    serveur=$!
    trap 'kill "$serveur" 2>/dev/null; wait "$serveur" 2>/dev/null; rm -rf -- "$socket_dir"' EXIT
    for ((i=0; i<100; i++)); do
        [[ -S $socket_dir/nbd ]] && break
        kill -0 "$serveur" 2>/dev/null || { cat "$RACINE/nbdkit.log" >&2; exit 1; }
        sleep 0.1
    done
    [[ -S $socket_dir/nbd ]] || exit 1
    support="nbd:unix:$socket_dir/nbd,readonly=on"
fi

moniteur=()
if [[ ${BO_NVME_FIGE:-0} == 1 ]]; then
    [[ ${BO_NVME_MESURE:-0} == 1 ]] || { echo 'Le figement demande le profil de charge' >&2; exit 1; }
    fige_dir=$(mktemp -d) || exit 1
    moniteur=(-monitor "unix:$fige_dir/m,server,nowait")
    python3 tools/ci/stockage/nvme_fige.py "$fige_dir/m" "$LOG" >"$RACINE/fige.log" 2>&1 &
    figeur=$!
    trap 'kill "$figeur" 2>/dev/null; rm -rf -- "$fige_dir"' EXIT
fi

echo "=== QEMU NVMe : profondeur de file ==="
timeout 240 qemu-system-x86_64 \
  -drive format=raw,file="$BOOT" \
  -drive format=raw,file="$SCENARIO" \
  -m 2048 -smp 4 -display none -no-reboot "${moniteur[@]}" \
  -drive if=none,id=nvm,format=raw,file="$support" \
  -device nvme,serial=bouchaud0,drive=nvm \
  -serial file:"$LOG" || { echo "QEMU en échec ou expiré" >&2; exit 1; }

if [ ! -s "$LOG" ]; then
    echo "aucune sortie serie : le noyau n'a rien emis" >&2
    exit 1
fi
echo "journal serie : $(wc -c < "$LOG") octets"

if grep -aiEq '\*\*\* KERNEL PANIC \*\*\*|DOUBLE FAULT|panicked at' "$LOG"; then
    echo "panic/faute pendant la sonde de concurrence" >&2
    exit 1
fi

echo "--- releve ---"
NETTOYE="$RACINE/propre.log"
sed -e 's/\x1b\[[0-9;]*m//g' "$LOG" > "$NETTOYE"
grep -aE 'BOUCHAUD_NVME_EMPLACEMENTS|NVME_PARALLELE' "$NETTOYE" || true
echo "--- fin du releve ---"

if [[ ${BO_NVME_FIGE:-0} == 1 ]]; then
    # Un seul silence de deux secondes, plusieurs lectures en vol : elles
    # echouent, le disque reste en service et rend tous ses emplacements.
    cat "$RACINE/fige.log"
    grep -q NVME_FIGE_LIBERE "$RACINE/fige.log" || exit 1
    n=$(grep -ac 'NVME_IO_DELAI cid=' "$NETTOYE")
    [ "$n" -ge 2 ] || { echo "NVME_FIGE_NON_CONVAINCANT echeances=$n" >&2; exit 1; }
    if grep -aq BOUCHAUD_NVME_HORS_SERVICE "$NETTOYE"; then
        echo "NVME_FIGE_ECHEC un seul silence a retire le disque du service" >&2; exit 1
    fi
    [ "$(grep -acE 'NVME_PARALLELE lecteurs=8 fini=1 reussies=1024 echecs=0 emplacements=4 libres=4' "$NETTOYE")" = 2 ] \
        || { echo "NVME_FIGE_ECHEC le disque n'a pas repris" >&2; exit 1; }
    echo "NVME_FIGE_OK echeances=$n"
    exit 0
fi

if [[ ${BO_NVME_RETARD:-0} == 1 ]]; then
    python3 tools/ci/stockage/verifie_nvme_tardif.py "$NETTOYE" "$RACINE/nbdkit.log"
    exit $?
fi

problemes=0
plainte() { printf 'ECHEC   %s\n' "$1"; problemes=$((problemes + 1)); }

grep -aq 'BOUCHAUD_NVME_EMPLACEMENTS nombre=4' "$NETTOYE" \
    || plainte 'les quatre emplacements ne sont pas alloues'

# Trois passages, tous conclusifs.
passages=$(grep -ac '^.*NVME_PARALLELE_OK' "$NETTOYE" || true)
if [ "$passages" -ne 3 ]; then
    plainte "trois passages attendus, $passages verdicts OK"
fi
if grep -aq 'NVME_PARALLELE_ECHEC' "$NETTOYE"; then
    plainte "$(grep -am1 'NVME_PARALLELE_ECHEC' "$NETTOYE")"
fi
if grep -aq 'NVME_PARALLELE .*echecs=[1-9]' "$NETTOYE"; then
    plainte 'des lectures ont echoue : une profondeur obtenue en perdant des donnees ne vaut rien'
fi

# LES EMPLACEMENTS SONT-ILS RENDUS ?
#
# Le DERNIER passage, et non tous les suivants.
#
# Le premier passage peut legitimement voir un emplacement occupe : le fil de
# montage tourne encore. Le SECOND aussi, si ce fil a pris du retard.
#
# Ce qu'une fuite produirait, en revanche, c'est un pot qui ne se remplit
# JAMAIS. Le dernier passage, lui, a lieu bien apres la fin du montage : s'il
# repart d'un pot plein, aucun emplacement n'a ete perdu en chemin.
#
# # Ce que l'intermittence de ce scenario cachait
#
# Ce scenario a longtemps echoue une fois sur deux, et la tentation etait de
# relacher les verifications jusqu'a ce qu'il se taise. Il avait raison.
#
# La sonde ne rendait pas son troisieme verdict parce que LA MACHINE GELAIT --
# au moment precis ou le troisieme passage recyclait l'emplacement du fil de
# montage qui venait de mourir. Les registres pris au moniteur QEMU nommaient
# les quatre coeurs : `RegistreEcriture::acquire` sur le coeur zero, IRQ
# masquees, et `RegistreLecture::acquire` sur les trois autres. Un ecrivain qui
# attend des lecteurs, trois lecteurs qui attendent l'ecrivain -- une lecture
# du registre des taches qui en contenait une autre.
#
# Le correctif est dans `registre.rs` (garde de lecture reentrant par coeur),
# et les trois passages sont depuis rendus a chaque essai. Le compte EXACT de
# trois verdicts reste donc une verification reelle, et non une tolerance.
if [[ ${BO_NVME_MESURE:-0} == 1 ]]; then
    # Trois passages complets et trois distributions sur les blocs vérifiés.
    # Le témoin séquentiel et la permutation lisent la même région.
    if ! python3 - "$NETTOYE" <<'MESURE'
import re, sys
texte = open(sys.argv[1], errors="replace").read()
passages = re.findall(r'NVME_PARALLELE lecteurs=8 fini=1 reussies=1024 echecs=0 emplacements=4 libres=4 ', texte)
motifs = re.findall(r'NVME_MESURE motif=(\w+) lectures=1024 octets=4194304 ', texte)
sys.exit(0 if len(passages) == 3 and motifs == ["sequentiel", "permutation", "sequentiel"] else 1)
MESURE
    then plainte 'mesure incomplète ou données incorrectes'; fi
fi
dernier=$(grep -aE 'NVME_PARALLELE lecteurs=' "$NETTOYE" | tail -1)
if [ -z "$dernier" ]; then
    plainte 'aucun passage mesure'
else
    case "$dernier" in
        *libres=4*) printf 'ok      le pot est plein au dernier passage : aucun emplacement perdu\n' ;;
        *) plainte "un emplacement n'a pas ete rendu : $dernier" ;;
    esac
fi
# Une attente non nulle veut dire qu'un appelant a manque d'emplacement. Avec
# quatre lecteurs pour quatre emplacements, cela ne doit jamais arriver.
if grep -aqE 'NVME_PARALLELE .*attentes=[1-9]' "$NETTOYE"; then
    plainte 'un lecteur a attendu un emplacement libre'
fi

# La profondeur atteinte, extraite du meilleur passage.
meilleure=$(grep -aoE 'profondeur_max=[0-9]+' "$NETTOYE" | cut -d= -f2 | sort -n | tail -1)
echo "profondeur maximale atteinte : ${meilleure:-0} sur 4 emplacements"
# LE JUGEMENT PORTE SUR L'ENSEMBLE DES PASSAGES, PAS SUR CHACUN.
#
# Un passage isole peut ne montrer aucun chevauchement : une lecture emulee
# dure quelques microsecondes, et l'ordre d'election decide. Ce qui prouve que
# le pilote sert plusieurs commandes ensemble, c'est qu'un passage AU MOINS y
# parvienne ; ce qui prouverait le contraire, c'est qu'aucun n'y arrive.
if [ "${meilleure:-0}" -lt 2 ]; then
    plainte 'aucun passage n a vu deux commandes en vol : le pilote est sequentiel'
fi

if [ "$problemes" -ne 0 ]; then
    echo "NVME_PARALLELE_SCENARIO_ECHEC problemes=$problemes" >&2
    exit 1
fi
echo "NVME_PARALLELE_SCENARIO_OK profondeur_max=$meilleure"
