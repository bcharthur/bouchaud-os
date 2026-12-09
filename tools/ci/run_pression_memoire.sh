#!/usr/bin/env bash
# BOUCHAUD_MEM_KRECLAIMD_V1 : qualification de la recuperation memoire SOUS PRESSION REELLE, par une
# sonde utilisateur (tools/userland/pression-memoire-probe.c).
#
#   tools/ci/run_pression_memoire.sh BOOTIMAGE [SORTIE]
#
# QEMU a 512 Mio (~190 Mio utilisables). La sonde remplit le cache de pages propres avec un fichier de
# 96 Mio, puis consomme de la memoire anonyme presque jusqu'au bout. Exige : (1) la restitution du
# cache (la sonde obtient plus que « libre - cache »), (2) aucune famine (un fil temoin n'est jamais
# retarde de plus de 3 s), (3) la memoire revient apres liberation, (4) kreclaimd a mene au moins une
# campagne et rendu des pages (journal noyau), (5) ni panique ni OOM.
set -euo pipefail
cd "$(dirname "$0")/../.."
BOOT=$(realpath -e "${1:?usage: run_pression_memoire.sh BOOTIMAGE [SORTIE]}")
SORTIE=${2:-pression-memoire}
ACCEL=(-accel tcg -cpu max)
if [ "${BO_QEMU_KVM:-0}" = 1 ]; then
  [ -w /dev/kvm ] || { echo "BO_QEMU_KVM=1 mais /dev/kvm inaccessible" >&2; exit 1; }
  ACCEL=(-accel kvm -cpu host)
fi
rm -rf "$SORTIE"; mkdir -p "$SORTIE/scenario/bin" "$SORTIE/scenario/data"
CC=${CC:-musl-gcc}
"$CC" -O2 -fPIE -static-pie -pthread tools/userland/pression-memoire-probe.c -o "$SORTIE/scenario/bin/pression"
head -c $((96 * 1024 * 1024)) /dev/urandom > "$SORTIE/scenario/data/gros.bin"
printf '/bin/pression /data/gros.bin\n' > "$SORTIE/scenario/autorun"
ABS=$(realpath -m "$SORTIE")
(cd tools/userland && IMAGE="$ABS/sonde.img" ./mkdisk.sh "$ABS/scenario" >/dev/null)
echo "PRESSION_ACCEL ${ACCEL[*]}"
log="$SORTIE/serie.log"; : > "$log"
qemu-system-x86_64 "${ACCEL[@]}" -m 512 -smp 2 -display none -no-reboot \
  -serial "file:$log" -drive "file=$BOOT,format=raw,snapshot=on" \
  -drive "file=$ABS/sonde.img,format=raw,snapshot=on" >"$SORTIE/qemu.log" 2>&1 &
pid=$!; limite=$((SECONDS + 400))
while kill -0 "$pid" 2>/dev/null && (( SECONDS < limite )); do
  grep -aqE 'PRESSION_(OK|ECHEC|ERREUR)|KERNEL PANIC|panicked at' "$log" && { sleep 3; break; }
  sleep 2
done
kill -KILL "$pid" 2>/dev/null || true; wait "$pid" 2>/dev/null || true
propre() { sed -E 's/\x1b\[[0-9;]*m//g; s/^\[[^]]*\]\[[^]]*\]\[FPS:[^]]*\] //' "$log"; }
propre | grep -aE 'PRESSION_|BOUCHAUD_KRECLAIMD|OOM' | sed 's/^/  /'
echecs=0
exige() { local q=$1; shift; if "$@"; then echo "  ok      $q"; else echo "  ECHEC   $q"; echecs=$((echecs+1)); fi; }
exige "restitution du cache de pages" bash -c "grep -aq 'PRESSION_RESTITUTION OK' '$log'"
exige "aucune famine du fil temoin" bash -c "grep -aq 'PRESSION_FAMINE OK' '$log'"
exige "la memoire revient apres liberation" bash -c "grep -aq 'PRESSION_RETOUR OK' '$log'"
exige "kreclaimd : au moins une campagne qui a rendu des pages" bash -c "grep -aE 'BOUCHAUD_KRECLAIMD campagne=' '$log' | grep -aqvE 'rendues=0 '"
exige "ni panique ni abandon" bash -c "! grep -aqE 'KERNEL PANIC|DOUBLE FAULT|panicked at' '$log'"
if [ "$echecs" = 0 ]; then echo "PRESSION_BANC_OK"; else echo "PRESSION_BANC_ECHEC n=$echecs"; fi
exit "$echecs"
