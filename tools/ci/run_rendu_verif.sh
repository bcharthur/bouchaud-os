#!/usr/bin/env bash
#
# BANC DE COMPOSITION (BOUCHAUD_RENDU_VERIF_V1) : 600 trames pilotees, chacune
# comparee a un redessin integral. Voir src/gui/verif_rendu.rs.
#
#   tools/ci/run_rendu_verif.sh [LARGEURxHAUTEUR ...]
#
# Sans argument : 1280x720, 1920x1080 et 2560x1440. Chaque taille reconstruit
# le noyau. Sort en erreur si une seule trame differe.
set -uo pipefail
cd "$(dirname "$0")/../.."
TAILLES=${*:-1280x720 1920x1080 2560x1440}
SORTIE=${RENDU_SORTIE:-$(mktemp -d)}
mkdir -p "$SORTIE"
echec=0
for taille in $TAILLES; do
  dir="$SORTIE/$taille"; rm -rf "$dir"; mkdir -p "$dir/scenario"
  BOUCHAUD_BANC_ECRAN=$taille tools/ci/build_kernel.sh > "$dir/build.log" 2>&1 \
    || { echo "RENDU_VERIF $taille : construction en echec ($dir/build.log)"; exit 1; }
  printf 'export BO_RENDU_VERIFIE=1\ndesktop\n' > "$dir/scenario/autorun"
  (cd tools/userland && IMAGE="$dir/scenario.img" ./mkdisk.sh "$dir/scenario") >/dev/null 2>&1 \
    || { echo "mkdisk a echoue" >&2; exit 1; }
  LOG="$dir/serie.log"; : > "$LOG"
  qemu-system-x86_64 \
    -drive format=raw,file=target/x86_64-bouchaud_os/debug/bootimage-bouchaud-os.bin \
    -drive format=raw,file="$dir/scenario.img" \
    -m 2048 -smp 2 -cpu max -display none -no-reboot -global VGA.vgamem_mb=64 \
    -serial file:"$LOG" &
  PID=$!
  for _ in $(seq 1 900); do
    grep -aqE 'BOUCHAUD_RENDU_VERIF_FIN|KERNEL PANIC|panicked at' "$LOG" && break
    kill -0 "$PID" 2>/dev/null || break
    sleep 1
  done
  sleep 1
  kill "$PID" 2>/dev/null; wait "$PID" 2>/dev/null
  fin=$(grep -ao 'BOUCHAUD_RENDU_VERIF_FIN [^[:cntrl:]]*' "$LOG" | tail -1)
  echo "${fin:-RENDU_VERIF $taille : pas de verdict ($LOG)}"
  grep -ao 'BOUCHAUD_RENDU_VERIF pas=[^[:cntrl:]]*' "$LOG" | head -6
  case "$fin" in *"fautives=0 "*) ;; *) echec=1 ;; esac
done
# Rendre une image sans resolution de banc.
tools/ci/build_kernel.sh > "$SORTIE/build-final.log" 2>&1
exit $echec
