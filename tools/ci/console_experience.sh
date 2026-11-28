#!/usr/bin/env bash
# Le banc historique conserve seul le verdict d'intégrité des lignes.
set -euo pipefail
accel=$1
export BO_SMP=$2
images=$3
preuves=$4
mkdir -p "$preuves/bin"
cp "$images/"{sources.txt,SHA256SUMS} "$preuves/"
export CONSOLE_QEMU=$(command -v qemu-system-x86_64)
export PATH="$preuves/bin:$PATH"
cat > "$preuves/bin/qemu-system-x86_64" <<'QEMU'
#!/usr/bin/env bash
exec /usr/bin/time -f '%e %U %S %M' -o "$CONSOLE_TEMPS_QEMU" "$CONSOLE_QEMU" "$@"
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
for bras in base capacite vidange vidange capacite base; do
  numero=$((numero + 1))
  out="$preuves/$numero-$bras"
  mkdir "$out"
  export CONSOLE_TEMPS_QEMU="$out/temps-qemu.txt"
  statut=0
  BANC_SERIE_LENTE_NS=20000 tools/ci/run_serie_entrelacement.sh \
    "$images/$bras.bin" 3 200 120 160 0 > "$out/banc.log" 2>&1 || statut=$?
  printf '%s\n' "$statut" > "$out/code-banc"
  cp serie-entrelacement.log "$out/serial.log"
  if ! grep -aq "BOUCHAUD_CPU_ISA hyperviseur=$signature\b" "$out/serial.log"; then
    echo "Accélérateur non prouvé : $signature" | tee -a "$out/banc.log"
    resultat=1
  fi
  if (( statut != 0 )); then resultat=1; fi
  tail -n 8 "$out/banc.log"
done
for bras in base vidange; do
  out="$preuves/panique-$bras"
  mkdir "$out"
  export CONSOLE_TEMPS_QEMU="$out/temps-qemu.txt"
  statut=0
  tools/ci/run_console_panique.sh "$images/$bras.bin" 600 > "$out/banc.log" 2>&1 || statut=$?
  printf '%s\n' "$statut" > "$out/code-banc"
  cp console-panique.log "$out/serial.log"
  if (( statut != 0 )); then resultat=1; fi
  tail -n 2 "$out/banc.log"
done
exit "$resultat"
