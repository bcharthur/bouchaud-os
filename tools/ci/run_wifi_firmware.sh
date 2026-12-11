#!/usr/bin/env bash
#
# BOUCHAUD_IWX_V1 -- sous QEMU (aucun AX200 emule), le NOYAU lit le VRAI
# firmware iwlwifi depuis le VFS et l'analyse (`wifi firmware`), et `wifi
# demarre` echoue proprement faute de carte. Prouve : lecture VFS, analyse TLV,
# decoupage des sections, chemin d'erreur ; ne prouve RIEN du materiel.
#
# Usage : run_wifi_firmware.sh BOOTIMAGE FIRMWARE_DIR [SORTIE]
#   FIRMWARE_DIR : sortie de tools/lab/prepare-firmware-wifi-bt.py
set -uo pipefail
cd "$(dirname "$0")/../.."
BOOT=${1:?usage: run_wifi_firmware.sh BOOTIMAGE FIRMWARE_DIR [SORTIE]}
FW=${2:?repertoire de firmware}
SORTIE=${3:-target/wifi-fw-ci}
mkdir -p "$SORTIE"; rm -f "$SORTIE"/*.log "$SORTIE"/*.img "$SORTIE"/autorun
python3 - "$SORTIE" "$FW" <<'PY'
import sys, tarfile
from pathlib import Path
d, fw = Path(sys.argv[1]), Path(sys.argv[2]) / "lib/firmware/iwlwifi-cc-a0-77.ucode"
(d / "autorun").write_text("journal off\necho WIFI_BANC_DEBUT\nwifi etat\nwifi firmware\nwifi demarre\necho WIFI_BANC_FIN\npoweroff\n")
with tarfile.open(d / "scenario.img", "w", format=tarfile.USTAR_FORMAT) as t:
    i = t.gettarinfo(str(d / "autorun"), arcname="./autorun"); i.uid = i.gid = 0; i.uname = i.gname = ""
    t.addfile(i, open(d / "autorun", "rb"))
    for rel in ("lib", "lib/firmware"):
        ti = tarfile.TarInfo("./" + rel); ti.type = tarfile.DIRTYPE; ti.mode = 0o755; t.addfile(ti)
    ti = tarfile.TarInfo("./lib/firmware/iwlwifi-cc-a0-77.ucode"); ti.size = fw.stat().st_size; ti.mode = 0o644
    t.addfile(ti, open(fw, "rb"))
open(d / "scenario.img", "ab").write(b"\0" * (4 * 1024 * 1024))
PY
timeout 240 qemu-system-x86_64 -drive format=raw,file="$BOOT" -drive format=raw,file="$SORTIE/scenario.img" \
  -m 2048 -smp 2 -display none -no-reboot -serial file:"$SORTIE/serie.log"
sed -E -e 's/\x1b\[[0-9;]*m//g' -e 's/\r//g' "$SORTIE/serie.log" > "$SORTIE/serie.propre.log"
ok=1
for motif in "AX200 absent" "firmware ok : 1368096 octets, version 77.249.0" "paging=19" "aucun AX200 (8086:2723)" "WIFI_BANC_FIN"; do
  grep -aqF "$motif" "$SORTIE/serie.propre.log" || { echo "WIFI_FW_ECHEC motif absent : $motif"; ok=0; }
done
[ "$ok" = 1 ] && echo "WIFI_FW_QEMU_OK" || exit 1
