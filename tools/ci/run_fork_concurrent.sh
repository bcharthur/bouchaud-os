#!/usr/bin/env bash
# FORK CONCURRENT (BOUCHAUD_FORK_CONCURRENT_V1) -- integrite memoire d'un pere
# multi-fils dont plusieurs fils forkent + execve en meme temps (motif de
# `cargo` avec des jobs paralleles : defaut physique du 16 decembre, Trigkey).
#
#   tools/ci/run_fork_concurrent.sh BOOTIMAGE [SECONDES] [ECRIVAINS] [LANCEURS] [MODE]
#
# Un demarrage, une passe de fork-concurrent-probe (tools/userland). Exige :
#   1. FORK_CONC_FIN ... corruptions=0 echecs_enfant=0 ;
#   2. aucune panique, aucune faute de processus (PROCESS_FAULT), aucune ligne
#      [DIAG-EN-SOUFFRANCE] ;
#   3. au moins un cycle fork+execve ;
#   4. COW_PERIMEE_VERDICT PASS : aucune lecture de l'ancienne frame apres une
#      casse COW (cow-perimee-probe, BOUCHAUD_COW_SANS_DOUBLE_VUE_V1).
#
# BO_SMP : coeurs (4). BO_QEMU_KVM=1 : sous KVM. OUT : dossier de sortie.
set -euo pipefail
cd "$(dirname "$0")/../.."
BOOT=${1:?usage: run_fork_concurrent.sh BOOTIMAGE [SECONDES] [ECRIVAINS] [LANCEURS] [MODE]}
SECONDES=${2:-30}
ECRIVAINS=${3:-3}
LANCEURS=${4:-3}
MODE=${5:-touche}
SMP=${BO_SMP:-4}
OUT=${OUT:-fork-concurrent}
rm -rf "$OUT" tools/userland/out-fork-concurrent
mkdir -p "$OUT/scenario/bin"
OUT=$(cd "$OUT" && pwd)
SCENARIO="$OUT/scenario"
IMAGE="$OUT/disque.img"
LOG="$OUT/serie.log"
SILENCE_S=${SILENCE_S:-120}
(cd tools/userland && OUT=out-fork-concurrent ./build.sh musl >/dev/null)
cp tools/userland/out-fork-concurrent/{fork-concurrent-probe,cow-perimee-probe} "$SCENARIO/bin/"
# SONDE=rust : le motif de cargo en Rust musl (std::process::Command + pre_exec,
# blocs passes entre fils). Les enfants restent ceux de la sonde C.
COMMANDE="/bin/fork-concurrent-probe ${SECONDES} ${ECRIVAINS} ${LANCEURS} ${MODE} ${BALLAST_MIB:-0} ${CHURN:-0}"
if [ "${SONDE:-c}" = rust ]; then
  rustc --edition 2021 -O --target x86_64-unknown-linux-musl -C target-feature=+crt-static \
    -C relocation-model=pic -C strip=symbols tools/userland/fork-concurrent-rust.rs \
    -o "$SCENARIO/bin/fork-concurrent-rust"
  COMMANDE="/bin/fork-concurrent-rust ${SECONDES} ${LANCEURS} ${ECRIVAINS} ${BALLAST_MIB:-0}"
fi
cat > "$SCENARIO/autorun" <<EOS
echo FORK_CONC_BANC_DEBUT
/bin/cow-perimee-probe 4 2
${COMMANDE}
echo FORK_CONC_BANC_FIN
EOS
(cd tools/userland && IMAGE="$IMAGE" ./mkdisk.sh "$SCENARIO" >/dev/null)

ACCEL="-cpu max"
if [ "${BO_QEMU_KVM:-0}" = 1 ]; then
  [ -w /dev/kvm ] || { echo "BO_QEMU_KVM=1 mais /dev/kvm inaccessible" >&2; exit 1; }
  ACCEL="-enable-kvm -cpu host"
fi
echo "FORK_CONC_BANC accel='${ACCEL}' smp=${SMP} secondes=${SECONDES} ecrivains=${ECRIVAINS} lanceurs=${LANCEURS} mode=${MODE}"
: > "$LOG"
# shellcheck disable=SC2086
qemu-system-x86_64 $ACCEL \
  -drive format=raw,file="$BOOT",snapshot=on \
  -drive format=raw,file="$IMAGE" \
  -m "${BO_MEM:-2048}" -smp "$SMP" -display none -no-reboot \
  -serial file:"$LOG" &
PID=$!
LIMITE=$((SECONDS + (30 + SECONDES) * 10 + 300))
etat=echeance
propre() { sed -E 's/\x1b\[[0-9;]*m//g' "$LOG"; }
taille_vue=-1
depuis=$SECONDS
while kill -0 "$PID" 2>/dev/null; do
  if (( SECONDS >= LIMITE )); then break; fi
  taille=$(stat -c %s "$LOG" 2>/dev/null || echo 0)
  if [ "$taille" != "$taille_vue" ]; then taille_vue=$taille; depuis=$SECONDS
  elif (( SECONDS - depuis >= SILENCE_S )); then etat=silence; break; fi
  if grep -aqE 'KERNEL PANIC|panicked at' "$LOG"; then etat=panique; sleep 2; break; fi
  if [ "$(grep -acF '[DIAG-EN-SOUFFRANCE]' "$LOG" || true)" -ge 2 ]; then etat=fige; break; fi
  if grep -aqE '=== AUTORUN FIN ===' "$LOG"; then sleep 3; etat=fini; break; fi
  sleep 2
done
kill -TERM "$PID" 2>/dev/null || true
sleep 1
kill -KILL "$PID" 2>/dev/null || true
wait "$PID" 2>/dev/null || true
if [ "$etat" = echeance ] && grep -aqE '=== AUTORUN FIN ===' "$LOG"; then etat=fini; fi
propre > "$OUT/serie-propre.log"
texte=$(cat "$OUT/serie-propre.log")
echo "FORK_CONC_ETAT etat=${etat}"
grep -aE 'FORK_CONC_CORRUPTION|RUST_CONC_CORRUPTION|FORK_CONC_FIN|RUST_CONC_FIN|PROCESS_FAULT' <<<"$texte" | cut -c1-300 | head -40 || true
echecs=0
echec() { echo "  ECHEC   $1"; echecs=$((echecs + 1)); }
ok() { echo "  ok      $1"; }
[ "$etat" = fini ] && ok "le banc est alle au bout" || echec "etat=${etat}"
ligne=$(grep -aoE '(FORK_CONC_FIN mode=[a-z]+ cycles=[0-9]+ corruptions=[0-9]+ echecs_fork=[0-9]+ echecs_enfant=[0-9]+|RUST_CONC_FIN cycles=[0-9]+ corruptions=[0-9]+ echecs=[0-9]+)' <<<"$texte" | tail -1 || true)
if [[ "$ligne" =~ cycles=([0-9]+)\ corruptions=0\ echecs_fork=[0-9]+\ echecs_enfant=0$ ]] && (( BASH_REMATCH[1] > 0 )); then
  ok "${ligne}"
elif [[ "$ligne" =~ ^RUST_CONC_FIN\ cycles=([0-9]+)\ corruptions=0\ echecs=0$ ]] && (( BASH_REMATCH[1] > 0 )); then
  ok "${ligne}"
else
  echec "bilan : ${ligne:-aucune fin}"
fi
perimee=$(grep -aoE 'COW_PERIMEE_VERDICT (PASS|FAIL)' <<<"$texte" | tail -1 || true)
[ "$perimee" = "COW_PERIMEE_VERDICT PASS" ] && ok "$perimee" || echec "lectures perimees : ${perimee:-aucun verdict}"
fautes=$(grep -acE 'PROCESS_FAULT' <<<"$texte" || true)
[ "$fautes" = 0 ] && ok "aucune PROCESS_FAULT" || echec "${fautes} PROCESS_FAULT"
if (( echecs > 0 )); then
  echo "---- fin du journal serie (40 lignes) ----"
  tail -40 "$OUT/serie-propre.log" | cut -c1-240
  echo "FORK_CONC_VERDICT FAIL (${echecs} echec(s))"
  exit 1
fi
echo "FORK_CONC_VERDICT PASS"
