#!/usr/bin/env bash
#
# BOUCHAUD_VIBEFS_V1 -- vibe-fs sur un disque VIRTUEL, a travers un
# REDEMARRAGE de QEMU.
#
# Le disque NVMe virtuel porte une table GPT ecrite par un outil independant
# du noyau (`fabrique-disque-gpt.py --type vibefs`) : une seule partition, du
# type GPT propre a Bouchaud vibe-fs. Trois demarrages :
#
#   1. format -> montage -> mkdir -> ecriture -> modification -> sync ->
#      lecture -> demontage -> fsck, puis extinction ;
#   2. NOUVEAU processus QEMU, meme fichier disque : un second formatage sans
#      `--ecrase` doit etre refuse ; montage -> relecture IDENTIQUE (empreinte
#      comparee a celle attendue et a celle du premier demarrage) -> fsck ;
#   3. TEMOIN : un disque dont la partition est de type « systeme Bouchaud »
#      -- vibe-fs doit refuser de le formater, et le fichier disque doit
#      ressortir octet pour octet identique.
#
# En plus, au premier demarrage : aucun octet hors de la partition vibe-fs ne
# change (table GPT primaire et de secours comprises).
#
# Usage : run_vibefs.sh BOOTIMAGE [REPERTOIRE]
set -uo pipefail
cd "$(dirname "$0")/../.."

BOOT=${1:?usage: run_vibefs.sh BOOTIMAGE [REPERTOIRE]}
RACINE=${2:-target/vibefs-ci}
DISQUE="$RACINE/vibefs-nvme.img"
TEMOIN="$RACINE/temoin-nvme.img"
mkdir -p "$RACINE"
rm -f "$RACINE"/*.log "$RACINE"/*.img "$RACINE"/autorun

python3 tools/ci/fabrique-disque-gpt.py "$DISQUE" --mio 64 --type vibefs --nom VIBEFS || exit 1
python3 tools/ci/fabrique-disque-gpt.py "$TEMOIN" --mio 32 --type systeme || exit 1

# Le contenu attendu apres ecriture, modification et ajout.
ATTENDU="bonjour DEPUIS Bouchaud OS, puis complete"
RACINE_TXT="premier fichier a la racine"
# Hors du stockage en ligne : des extents de donnees, des requetes multiblocs.
GROS=1500000

scenario() { # scenario SORTIE LIGNES...
    local sortie=$1; shift
    python3 - "$sortie" "$@" <<'PY'
import sys, tarfile
from pathlib import Path
image = Path(sys.argv[1])
autorun = image.parent / "autorun"
autorun.write_text("journal off\n" + "".join(l + "\n" for l in sys.argv[2:]) + "poweroff\n",
                   encoding="ascii")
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
}

demarre() { # demarre NOM SCENARIO DISQUE_NVME
    local nom=$1 scen=$2 nvme=$3
    echo "=== QEMU vibe-fs : $nom ==="
    timeout 300 qemu-system-x86_64 \
      -drive format=raw,file="$BOOT" \
      -drive format=raw,file="$scen" \
      -m 2048 -smp 2 -display none -no-reboot \
      -drive if=none,id=nvm,format=raw,file="$nvme" \
      -device nvme,serial=vibefs0,drive=nvm \
      -serial file:"$RACINE/$nom.log"
    # Couleurs, retours chariot, et l'horodatage de la console
    # (`[hh:mm:ss][=][FPS: --] `) retires.
    sed -E -e 's/\x1b\[[0-9;]*m//g' -e 's/\r//g' -e 's/^(\[[^]]*\])+ //' \
        "$RACINE/$nom.log" > "$RACINE/$nom.propre.log"
}

scenario "$RACINE/scenario1.img" \
    "echo VIBEFS_BANC_DEBUT demarrage=1" \
    "vibefs partitions" \
    "vibefs formate" \
    "vibefs monte" \
    "vibefs mkdir /notes/jour" \
    "vibefs ecris /notes/jour/a.txt bonjour depuis Bouchaud OS" \
    "vibefs modifie /notes/jour/a.txt 8 DEPUIS" \
    "vibefs ajoute /notes/jour/a.txt , puis complete" \
    "vibefs ecris /racine.txt $RACINE_TXT" \
    "vibefs motif /notes/gros.bin $GROS" \
    "vibefs sync" \
    "vibefs ls /notes/jour" \
    "vibefs lis /notes/jour/a.txt" \
    "vibefs lis /racine.txt" \
    "vibefs lis /notes/gros.bin" \
    "vibefs vfs /notes/jour/a.txt" \
    "vibefs vfs /notes/jour" \
    "vibefs etat" \
    "vibefs demonte" \
    "vibefs vfs /notes/jour/a.txt" \
    "vibefs fsck" \
    "echo VIBEFS_BANC_FIN demarrage=1"

scenario "$RACINE/scenario2.img" \
    "echo VIBEFS_BANC_DEBUT demarrage=2" \
    "vibefs formate" \
    "vibefs monte" \
    "vibefs ls /" \
    "vibefs ls /notes/jour" \
    "vibefs lis /notes/jour/a.txt" \
    "vibefs lis /racine.txt" \
    "vibefs lis /notes/gros.bin" \
    "vibefs demonte" \
    "vibefs fsck" \
    "echo VIBEFS_BANC_FIN demarrage=2"

scenario "$RACINE/scenario3.img" \
    "echo VIBEFS_BANC_DEBUT demarrage=temoin" \
    "vibefs partitions" \
    "vibefs formate --ecrase" \
    "vibefs monte" \
    "echo VIBEFS_BANC_FIN demarrage=temoin"

cp "$DISQUE" "$RACINE/avant.img"
demarre demarrage1 "$RACINE/scenario1.img" "$DISQUE"
demarre demarrage2 "$RACINE/scenario2.img" "$DISQUE"
TEMOIN_AVANT=$(sha256sum < "$TEMOIN")
demarre temoin "$RACINE/scenario3.img" "$TEMOIN"
TEMOIN_APRES=$(sha256sum < "$TEMOIN")

python3 - "$RACINE" "$ATTENDU" "$RACINE_TXT" "$TEMOIN_AVANT" "$TEMOIN_APRES" "$GROS" <<'PY'
import re, sys
from pathlib import Path

racine, attendu, racine_txt, t_avant, t_apres, gros = sys.argv[1:7]
gros = bytes(i * 7 % 256 for i in range(int(gros)))
racine = Path(racine)
problemes = []

def fnv(b):
    h = 0xcbf29ce484222325
    for o in b:
        h ^= o
        h = (h * 0x100000001b3) & 0xFFFFFFFFFFFFFFFF
    return "%016x" % h

def journal(nom):
    p = racine / (nom + ".propre.log")
    t = p.read_text(errors="replace") if p.exists() else ""
    if re.search(r"KERNEL PANIC|DOUBLE FAULT|panicked at", t):
        problemes.append(f"{nom}: panique")
    if f"VIBEFS_BANC_FIN" not in t:
        problemes.append(f"{nom}: scenario non termine")
    return t

def exige(nom, t, motif, quoi):
    m = re.search(motif, t, re.M)
    if not m:
        problemes.append(f"{nom}: {quoi} (motif {motif!r} absent)")
    return m

def lu(t, chemin):
    return re.findall(r"VIBEFS_LU chemin=%s octets=(\d+) fnv=([0-9a-f]{16})" % re.escape(chemin), t)

attendus = {
    "/notes/jour/a.txt": (len(attendu.encode()), fnv(attendu.encode())),
    "/racine.txt": (len(racine_txt.encode()), fnv(racine_txt.encode())),
    "/notes/gros.bin": (len(gros), fnv(gros)),
}

# --- Demarrage 1 ---
t1 = journal("demarrage1")
exige("demarrage1", t1, r"VIBEFS_PARTITION_RETENUE volume=\d+ premier=34 ", "partition vibe-fs non retenue")
exige("demarrage1", t1, r"^VIBEFS_FORMATE_OK .*vidange_reelle=1", "formatage")
exige("demarrage1", t1, r"^VIBEFS_MONTE_OK mode=ecriture", "montage en ecriture")
exige("demarrage1", t1, r"^VIBEFS_MKDIR_OK chemin=/notes/jour", "mkdir")
exige("demarrage1", t1, r"^VIBEFS_ECRIT_OK op=modifie", "modification")
exige("demarrage1", t1, r"^VIBEFS_SYNC_OK seq=\d+", "sync")
exige("demarrage1", t1, r"^\s+f a\.txt %d " % len(attendu.encode()), "ls : a.txt et sa taille")
exige("demarrage1", t1, r"^VIBEFS_CONTENU %s$" % re.escape(attendu), "contenu lu")
exige("demarrage1", t1, r"^VIBEFS_ETAT monte=1 mode=ecriture .*hors_bornes=0 vidanges_echouees=0", "etat")
exige("demarrage1", t1, r"^VIBEFS_DEMONTE_OK", "demontage")
exige("demarrage1", t1, r"^VIBEFS_FSCK_OK fichiers=3 dossiers=3 noeuds=\d+ hauteur=\d+ blocs_donnees=[1-9]", "fsck (3 fichiers, 3 dossiers)")
# Branchement VFS : servi sous /donnees tant que monte, retire au demontage.
m = exige("demarrage1", t1, r"^VIBEFS_VFS_LU chemin=/donnees/notes/jour/a\.txt octets=(\d+) fnv=([0-9a-f]{16})",
          "lecture par le VFS")
if m and (int(m.group(1)), m.group(2)) != (len(attendu.encode()), fnv(attendu.encode())):
    problemes.append(f"demarrage1: VFS a lu {m.groups()}")
exige("demarrage1", t1, r"^VIBEFS_VFS_DOSSIER chemin=/donnees/notes/jour entrees=1", "dossier par le VFS")
echecs1 = re.findall(r"VIBEFS_ECHEC.*", t1)
if echecs1 != ["VIBEFS_ECHEC op=vfs raison=introuvable"]:
    problemes.append(f"demarrage1: echecs {echecs1} (attendu : seul le VFS apres demontage)")

# --- Demarrage 2 : apres redemarrage de QEMU ---
t2 = journal("demarrage2")
exige("demarrage2", t2, r"^VIBEFS_ECHEC op=formate raison=deja-formate-sans---ecrase", "reformatage refuse")
exige("demarrage2", t2, r"^VIBEFS_MONTE_OK mode=ecriture", "remontage")
exige("demarrage2", t2, r"^\s+d notes ", "ls / : notes")
exige("demarrage2", t2, r"^VIBEFS_CONTENU %s$" % re.escape(attendu), "contenu relu")
exige("demarrage2", t2, r"^VIBEFS_DEMONTE_OK", "demontage")
exige("demarrage2", t2, r"^VIBEFS_FSCK_OK fichiers=3 dossiers=3 noeuds=\d+ hauteur=\d+ blocs_donnees=[1-9]", "fsck apres redemarrage (3 fichiers, extents)")
echecs2 = re.findall(r"VIBEFS_ECHEC.*", t2)
if len(echecs2) != 1:
    problemes.append(f"demarrage2: echecs inattendus {echecs2}")

for chemin, (octets, h) in attendus.items():
    l1, l2 = lu(t1, chemin), lu(t2, chemin)
    if l1 != [(str(octets), h)]:
        problemes.append(f"{chemin}: demarrage 1 lu {l1}, attendu {(octets, h)}")
    if l2 != l1:
        problemes.append(f"{chemin}: relecture {l2} != ecriture {l1}")

# --- Rien hors de la partition (34..fin-34) n'a change ---
avant = (racine / "avant.img").read_bytes()
apres = (racine / "vibefs-nvme.img").read_bytes()
blocs = len(avant) // 512
premier, dernier = 34, blocs - 34
hors = [i for i in range(blocs) if not (premier <= i <= dernier)
        and avant[i * 512:(i + 1) * 512] != apres[i * 512:(i + 1) * 512]]
if hors:
    problemes.append(f"secteurs hors partition modifies : {hors[:8]}")
if avant[premier * 512:(dernier + 1) * 512] == apres[premier * 512:(dernier + 1) * 512]:
    problemes.append("la partition n'a pas ete ecrite")

# --- Temoin : partition systeme, rien ne doit etre ecrit ---
t3 = journal("temoin")
exige("temoin", t3, r"^VIBEFS_ECHEC op=formate raison=aucune-partition-vibefs", "formatage refuse sur le temoin")
exige("temoin", t3, r"^VIBEFS_ECHEC op=monte raison=aucune-partition-vibefs", "montage refuse sur le temoin")
if t_avant != t_apres:
    problemes.append("temoin: le disque a change")

for p in problemes:
    print("ECHEC   " + p)
if problemes:
    print(f"VIBEFS_QEMU_ECHEC problemes={len(problemes)}")
    sys.exit(1)
seq = re.search(r"VIBEFS_DEMONTE_OK seq=(\d+)", t1).group(1)
print(f"VIBEFS_QEMU_OK redemarrage=1 octets_relus={attendus['/notes/jour/a.txt'][0]} "
      f"fnv={attendus['/notes/jour/a.txt'][1]} seq={seq} hors_partition=0 temoin_intact=1")
PY
