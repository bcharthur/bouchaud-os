#!/usr/bin/env bash
# Une sonde C (glibc statique) dans le vrai noyau, sous QEMU.
#
#   tools/ci/run_sonde_noyau.sh BOOTIMAGE SONDE.c MARQUE_OK [SMP]
#
# Sondes : groupes-probe.c (GROUPES_PROBE_OK : groupes, sessions, ^C d'un pty),
# inotify-probe.c (INOTIFY_PROBE_OK : surveillance de fichiers),
# epoll-probe.c (EPOLL_PROBE_OK : fronts, une-fois, erreurs ; meme sonde sous Linux),
# signal-fil-probe.c (SIGNAL_FIL_PROBE_OK : tkill et tgkill, fil endormi ou qui calcule, siginfo, files, piles alternatives, FUTEX_WAKE_OP),
# verrous-robustes-probe.c (VERROUS_ROBUSTES_PROBE_OK : verrous PI disputes, proprietaire mort ; meme sonde sous Linux),
# quotas-datagrammes-probe.c (QUOTAS_DATAGRAMMES_PROBE_OK : RLIMIT_NOFILE, UDP vers 127.0.0.1, futimens sans nom ; meme sonde sous Linux),
# gros-fichier-probe.c (GROS_PROBE_OK : fichiers de plus de 64 Mio, troncature, ajouts),
# gs-probe.c (GS_PROBE_OK : GS du programme, par fil ; meme sonde sous Linux),
# droits-probe.c (DROITS_PROBE_OK : un descripteur reste attache a son envoi ; meme sonde sous Linux),
# prise-probe.c (PRISE_PROBE_OK : sockets locales nommees ; meme sonde sous Linux),
# sysv-shm-probe.c (SYSV_SHM_PROBE_OK : memoire partagee System V, SO_PEERCRED ; meme sonde sous Linux),
# modes-probe.c (MODES_PROBE_OK : fchmodat, fchmodat2, fchownat ; meme sonde sous Linux),
# voisins-udp-probe.c (VOISINS_UDP_PROBE_OK : les datagrammes tires par un voisin arrivent a leur prise),
# fallocate-probe.c (FALLOCATE_PROBE_OK : fallocate, sans promesse fausse ; meme sonde sous Linux),
# copy-range-probe.c (COPY_RANGE_PROBE_OK : copy_file_range ; meme sonde sous Linux),
# select-probe.c (SELECT_PROBE_OK : select, pselect6, champs de /proc/<pid>/stat).
# Code 0 si MARQUE_OK est emis sans faute noyau. BO_QEMU_KVM=1 impose KVM.
# copie-probe.c (COPIE_PROBE_OK, SONDE_ENTRE="cp /tmp/a /tmp/b" : copie d un gros fichier par le shell),
# SONDE_ENTRE : commandes du shell entre un premier passage et un second (argument « suite »).
# SONDE_JOURNAL=fichier conserve le journal serie.
# SONDE_RAM : Mio de memoire (1024 ; le tas noyau en prend l essentiel).
set -euo pipefail
cd "$(dirname "$0")/../.."
BOOT=${1:?usage: run_sonde_noyau.sh BOOTIMAGE SONDE.c MARQUE_OK [SMP]}
SONDE=${2:?sonde .c}
MARQUE=${3:?marque de reussite}
SMP=${4:-2}
NOM=$(basename "$SONDE" .c)
T=$(mktemp -d)
trap 'rm -rf "$T"' EXIT
gcc -O2 -static-pie -fPIE -Wl,-z,noexecstack "$SONDE" -o "$T/$NOM"
mkdir -p "$T/scenario/bin"
cp "$T/$NOM" "$T/scenario/bin/"
cp "$BOOT" "$T/boot.bin"
echo "echo SONDE_BANC ; /bin/$NOM ${SONDE_ENTRE:+; $SONDE_ENTRE ; /bin/$NOM suite }; echo SONDE_FIN" > "$T/scenario/autorun"
(cd tools/userland && IMAGE="$T/probe.img" ./mkdisk.sh "$T/scenario" >/dev/null)
accel=(-accel tcg -cpu max)
if [ "${BO_QEMU_KVM:-0}" = 1 ]; then
  test -r /dev/kvm && test -w /dev/kvm || { echo 'KVM indisponible' >&2; exit 1; }
  accel=(-accel kvm -cpu host)
fi
set +e
timeout 600 qemu-system-x86_64 \
  -drive format=raw,file="$T/boot.bin" \
  -drive format=raw,file="$T/probe.img" \
  -m "${SONDE_RAM:-1024}" -smp "$SMP" "${accel[@]}" -display none -no-reboot \
  -netdev user,id=net0 -device e1000,netdev=net0 \
  -device isa-debug-exit,iobase=0xf4,iosize=0x04 \
  -serial file:"$T/serie.log"
code=$?
set -e
# Le noyau prefixe chaque ligne serie de "[hh:mm:ss][=][FPS: --] " : on le retire.
sed -e 's/\x1b\[[0-9;]*[A-Za-z]//g' -e 's/^\[[0-9:]*\]\[[^]]*\]\[FPS: [^]]*\] //' "$T/serie.log" > "$T/emis.log"
if [ -n "${SONDE_JOURNAL:-}" ]; then cp "$T/emis.log" "$SONDE_JOURNAL"; fi
grep -aE '^  (ok|ECHEC) |[A-Z]+_PROBE_(OK|FAIL).*' "$T/emis.log" || true
[ "$code" -ne 124 ] || { echo 'QEMU : delai depasse' >&2; exit 1; }
if grep -aqE '\*\*\* KERNEL PANIC \*\*\*|DOUBLE FAULT|panicked at' "$T/serie.log"; then
  echo 'faute noyau pendant la sonde' >&2
  grep -aE -A6 'KERNEL PANIC|panicked at' "$T/serie.log" | awk 'NR<=20' >&2
  exit 1
fi
grep -aq "^$MARQUE" "$T/emis.log"
