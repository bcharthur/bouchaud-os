#!/usr/bin/env bash
# BOUCHAUD_EQUITE_PONDEREE_V1 : qualification du partage proportionnel du CPU par une SONDE
# UTILISATEUR (tools/userland/cpu-partage-probe.c), pas par des structures de test.
#
#   tools/ci/run_partage_cpu.sh BOOTIMAGE [SORTIE] [REFERENCE]
#
# Trois processus brulent du CPU pendant 12 s sur UN SEUL coeur (qemu -smp 1) avec nice 0, 5 et 10.
# Attendu avec le partage pondere : parts 70 / 23 / 7 %. REFERENCE (optionnel) : une image
# anterieure au changement ; elle doit, elle, montrer des parts egales -- c'est le temoin que la
# sonde distingue bien les deux ordonnanceurs, et que le resultat vient du changement.
# BO_QEMU_KVM=1 : sous KVM (sinon TCG, ce qui est dit dans la sortie).
set -euo pipefail
cd "$(dirname "$0")/../.."
BOOT=$(realpath -e "${1:?usage: run_partage_cpu.sh BOOTIMAGE [SORTIE] [REFERENCE]}")
SORTIE=${2:-partage-cpu}
REF=${3:-}
ACCEL=(-accel tcg -cpu max)
if [ "${BO_QEMU_KVM:-0}" = 1 ]; then
  [ -w /dev/kvm ] || { echo "BO_QEMU_KVM=1 mais /dev/kvm inaccessible" >&2; exit 1; }
  ACCEL=(-accel kvm -cpu host)
fi
rm -rf "$SORTIE"; mkdir -p "$SORTIE/scenario/bin"
CC=${CC:-musl-gcc}
"$CC" -O2 -fPIE -static-pie tools/userland/cpu-partage-probe.c -o "$SORTIE/scenario/bin/cpu-partage"
printf '/bin/cpu-partage\n' > "$SORTIE/scenario/autorun"
(cd tools/userland && IMAGE="$(realpath -m "$SORTIE")/sonde.img" ./mkdisk.sh "$(realpath -m "$SORTIE")/scenario" >/dev/null)
echo "PARTAGE_CPU_ACCEL ${ACCEL[*]}"

passe() { # NOM IMAGE
  local nom=$1 image=$2 log="$SORTIE/$1.log"
  : > "$log"
  qemu-system-x86_64 "${ACCEL[@]}" -m 1024 -smp "${BO_PARTAGE_SMP:-1}" -display none -no-reboot \
    -serial "file:$log" -drive "file=$image,format=raw,snapshot=on" \
    -drive "file=$SORTIE/sonde.img,format=raw,snapshot=on" >"$SORTIE/$nom.qemu.log" 2>&1 &
  local pid=$! limite=$((SECONDS + 150))
  while kill -0 "$pid" 2>/dev/null && (( SECONDS < limite )); do
    grep -aqE 'CPU_PARTAGE_(OK|ECHEC|ERREUR)|KERNEL PANIC|panicked at' "$log" && break
    sleep 1
  done
  kill -KILL "$pid" 2>/dev/null || true; wait "$pid" 2>/dev/null || true
  sed -E 's/\x1b\[[0-9;]*m//g; s/^\[[^]]*\]\[[^]]*\]\[FPS:[^]]*\] //' "$log" | grep -aE 'CPU_PARTAGE|KERNEL PANIC|panicked at' | sed "s/^/  [$nom] /"
}

passe nouveau "$BOOT"
verdict=0
if [ "${BO_PARTAGE_SMP:-1}" = 1 ]; then
  grep -aq 'CPU_PARTAGE_OK' "$SORTIE/nouveau.log" || verdict=1
else
  # Plusieurs coeurs : seul le non-affamement est juge ; la conformite aux poids est NON JUGEE (dit).
  grep -aqE 'CPU_PARTAGE_(OK|NON_JUGE)' "$SORTIE/nouveau.log" || verdict=1
  grep -aq 'CPU_PARTAGE_NON_JUGE' "$SORTIE/nouveau.log" && echo 'PARTAGE_CPU_MULTI_COEUR conformite aux poids NON JUGEE (equilibrage entre coeurs non pondere)'
fi
if [ -n "$REF" ]; then
  passe reference "$(realpath -e "$REF")"
  # Le temoin : l'ancien ordonnanceur NE donne PAS ces parts (la sonde conclut a l'echec).
  if grep -aq 'CPU_PARTAGE_OK' "$SORTIE/reference.log"; then
    echo "PARTAGE_CPU_TEMOIN_ECHEC la reference donne deja les parts ponderees : la sonde ne distingue rien"; verdict=1
  else
    grep -aq 'CPU_PARTAGE_ECHEC' "$SORTIE/reference.log" && echo "PARTAGE_CPU_TEMOIN_OK la reference (tourniquet) echoue comme attendu" || { echo "PARTAGE_CPU_TEMOIN_INCOMPLET"; verdict=1; }
  fi
fi
if [ "$verdict" = 0 ]; then echo "PARTAGE_CPU_BANC_OK"; else echo "PARTAGE_CPU_BANC_ECHEC"; fi
exit "$verdict"
