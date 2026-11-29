#!/usr/bin/env bash
# Le banc historique conserve seul le verdict d'intégrité des lignes.
set -euo pipefail
accel=$1
export BO_SMP=$2
images=$3
preuves=$4
(cd "$images" && sha256sum -c SHA256SUMS)
if [[ -n ${GITHUB_SHA:-} ]]; then
  grep -Fxq "candidat $GITHUB_SHA" "$images/sources.txt"
fi
mkdir -p "$preuves/bin"
cp "$images/"{sources.txt,SHA256SUMS} "$preuves/"
export CONSOLE_QEMU=$(command -v qemu-system-x86_64)
export PATH="$preuves/bin:$PATH"
cat > "$preuves/bin/qemu-system-x86_64" <<'QEMU'
#!/usr/bin/env python3
import json
import os
import resource
import signal
import subprocess
import sys
import time
from pathlib import Path

debut = time.monotonic_ns()
qemu = subprocess.Popen([os.environ["CONSOLE_QEMU"], *sys.argv[1:]])
signal.signal(signal.SIGTERM, lambda *args: qemu.terminate())
code = qemu.wait()
cpu = resource.getrusage(resource.RUSAGE_CHILDREN)
Path(os.environ["CONSOLE_TEMPS_QEMU"]).write_text(json.dumps({
    "duree_hote_ns": time.monotonic_ns() - debut,
    "cpu_user_hote_s": cpu.ru_utime, "cpu_systeme_hote_s": cpu.ru_stime,
    "rss_pic_kio": cpu.ru_maxrss, "code_qemu": code,
}) + "\n")
sys.exit(code if code >= 0 else 128 - code)
QEMU
chmod +x "$preuves/bin/qemu-system-x86_64"
{
  "$CONSOLE_QEMU" --version
  lscpu
  taskset -pc $$
  cat /proc/self/cgroup
} > "$preuves/hote.txt"
if [ "$accel" = kvm ]; then
  export BO_QEMU_KVM=1
  signature=KVMKVMKVM
else
  export BO_QEMU_KVM=0
  signature=TCGTCGTCGTCG
fi
resultat=0
numero=0
for bras in base capacite vidange vidange capacite base reference candidat candidat reference; do
  numero=$((numero + 1))
  out="$preuves/$numero-$bras"
  mkdir "$out"
  export CONSOLE_TEMPS_QEMU="$out/temps-qemu.json"
  statut=0
  BANC_SERIE_LENTE_NS="${CONSOLE_LATENCE_UART_NS:-0}" tools/ci/run_serie_entrelacement.sh \
    "$images/$bras.bin" 3 200 120 160 0 > "$out/banc.log" 2>&1 || statut=$?
  printf '%s\n' "$statut" > "$out/code-banc"
  cp serie-entrelacement.log "$out/serial.log"
  if ! grep -aq "BOUCHAUD_CPU_ISA hyperviseur=$signature\b" "$out/serial.log"; then
    echo "Accélérateur non prouvé : $signature" | tee -a "$out/banc.log"
    resultat=1
  fi
  if [[ $bras == candidat ]] && ! grep -aEq 'cpu_tranches_terminees_ns=[1-9][0-9]* com1_octets_refuses=0([^0-9]|$)' "$out/serial.log"; then
    echo "Temps CPU du fil ou émission COM1 non confirmés" | tee -a "$out/banc.log"
    resultat=1
  fi
  if (( statut != 0 )); then resultat=1; fi
  test -s "$CONSOLE_TEMPS_QEMU"
  tail -n 8 "$out/banc.log"
done
for bras in base vidange candidat; do
  out="$preuves/panique-$bras"
  mkdir "$out"
  export CONSOLE_TEMPS_QEMU="$out/temps-qemu.json"
  statut=0
  tools/ci/run_console_panique.sh "$images/$bras.bin" 600 > "$out/banc.log" 2>&1 || statut=$?
  printf '%s\n' "$statut" > "$out/code-banc"
  cp console-panique.log "$out/serial.log"
  if (( statut != 0 )); then resultat=1; fi
  test -s "$CONSOLE_TEMPS_QEMU"
  tail -n 2 "$out/banc.log"
done
mkdir -p "$preuves/arret-scenario"
printf 'console-async rafale 600\npoweroff\n' > "$preuves/arret-scenario/autorun"
(cd tools/userland && IMAGE="$preuves/arret.img" ./mkdisk.sh "$preuves/arret-scenario" >/dev/null)
sha256sum "$preuves/arret.img" > "$preuves/arret-scenario.sha256"
for bras in base capacite vidange candidat; do
  python3 tools/ci/mesure_console_arret.py "$CONSOLE_QEMU" "$accel" "$BO_SMP" \
    "$images/$bras.bin" "$preuves/arret.img" "$preuves/arret-$bras" || resultat=1
done
rm -f "$preuves/arret.img"
exit "$resultat"
