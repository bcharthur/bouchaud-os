#!/usr/bin/env bash
# BOUCHAUD_COEUR_PHYSIQUE_LIBRE_V1 : deux calculs coinces sur un coeur physique se
# separent-ils, sans perdre un registre ? QEMU presente 4 coeurs a 2 fils.
#
#   tools/ci/run_coeur_libre.sh BOOTIMAGE [SORTIE]      (KVM exige : le TCG n'a pas
#                                                        la topologie de l'hote)
set -euo pipefail
cd "$(dirname "$0")/../.."
BOOT=$(realpath -e "${1:?usage: run_coeur_libre.sh BOOTIMAGE [SORTIE]}")
SORTIE=${2:-coeur-libre}
[ -w /dev/kvm ] || { echo "COEUR_LIBRE_NOT_RUN /dev/kvm inaccessible" >&2; exit 1; }
mkdir -p "$SORTIE/scenario/bin"; SORTIE=$(realpath "$SORTIE"); log=$SORTIE/console.log; : > "$log"
"${CC:-musl-gcc}" -O2 -fPIE -static-pie -pthread tools/userland/coeur-libre-probe.c -o "$SORTIE/scenario/bin/coeur-libre"
printf '/bin/coeur-libre\n' > "$SORTIE/scenario/autorun"
(cd tools/userland && IMAGE="$SORTIE/sonde.img" ./mkdisk.sh "$SORTIE/scenario" >/dev/null)
timeout -k 5 150 qemu-system-x86_64 -accel kvm -cpu host,topoext=on -m 1024 -smp 8,sockets=1,cores=4,threads=2 \
  -display none -no-reboot -serial "file:$log" \
  -drive "file=$BOOT,format=raw,snapshot=on" -drive "file=$SORTIE/sonde.img,format=raw,snapshot=on" >"$SORTIE/qemu.log" 2>&1 &
pid=$!
while kill -0 $pid 2>/dev/null; do
  grep -aqE 'COEUR_LIBRE separes=|KERNEL PANIC|panicked at' "$log" && break
  sleep 1
done
kill $pid 2>/dev/null || true; wait $pid 2>/dev/null || true
if grep -aqE 'KERNEL PANIC|panicked at' "$log"; then grep -aE 'panicked at|PANIC' "$log" | head -3; echo "COEUR_LIBRE_ECHEC panique"; exit 1; fi
ligne=$(grep -aoE 'COEUR_LIBRE separes=[0-9]+/[0-9]+ serres=[0-9]+ faux=[0-9]+ coeurs=[0-9]+' "$log" | tail -1) || { echo "COEUR_LIBRE_ECHEC sans resultat"; exit 1; }
echo "$ligne"
read -r separes serres faux coeurs <<< "$(sed -E 's/.*separes=([0-9]+).*serres=([0-9]+) faux=([0-9]+) coeurs=([0-9]+)/\1 \2 \3 \4/' <<< "$ligne")"
# Neuf fois sur dix : une photo peut tomber pendant le voyage.
if [ "$coeurs" = 8 ] && [ "$serres" -ge 30 ] && [ "$faux" = 0 ] && [ $((separes * 10)) -ge $((serres * 9)) ]; then
  echo COEUR_LIBRE_OK
else
  echo COEUR_LIBRE_ECHEC; exit 1
fi
