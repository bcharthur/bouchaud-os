#!/usr/bin/env bash
# Chargement de la classe principale et des commandes des plugins. Aucune
# qualification de la fenêtre, du terminal ou de la licence par ce banc.
#   run_rustrover_cli.sh BOOTIMAGE STAGE SORTIE_NEUVE
set -euo pipefail
boot=$(realpath -e "${1:?bootimage}")
stage=$(realpath -e "${2:?stage avec /opt/rustrover et /usr/lib/jvm/java25}")
out=$(realpath -m "${3:?répertoire de sortie neuf}")
root=$(cd "$(dirname "$0")/../.." && pwd)
[[ -f "$boot" && "$out/" != "$stage/"* ]] || exit 2
mkdir -- "$out"
scen="$out/scen"
mkdir "$scen"
# Ne pas reprendre un autorun ou un fichier d'arguments d'un autre essai.
cp -a "$stage"/{lib,usr,opt} "$scen/"
python3 -B "$root/tools/paquets/prepare_rustrover.py" "$scen"
cat > "$scen/autorun" <<'GUEST'
console-async off
export HOME=/tmp
/usr/lib/jvm/java25/bin/java -Xmx1g -Djava.awt.headless=true @/rustrover.args --help
/usr/lib/jvm/java25/bin/java -Xmx1g -Djava.awt.headless=true @/rustrover.args --list-commands
GUEST
TMPDIR="$out" IMAGE="$out/dev.img" "$root/tools/userland/mkdisk.sh" "$scen" >/dev/null
accel=tcg cpu=max
if [[ ${BO_QEMU_KVM:-0} == 1 ]]; then accel=kvm cpu=host; fi
timeout --kill-after=5 "${BO_RR_S:-900}" qemu-system-x86_64 -accel "$accel" -cpu "$cpu" \
  -smp 2 -m 4096 -nic none -display none -no-reboot -serial "file:$out/serie.log" \
  -drive "format=raw,snapshot=on,file=$boot" -drive "format=raw,file=$out/dev.img"
python3 - "$out/serie.log" "$accel" <<'PY'
import re, sys
from pathlib import Path
trace = re.sub(r"\x1b\[[0-9;]*m", "", Path(sys.argv[1]).read_text(errors="replace"))
if re.search(r"KERNEL PANIC|panicked at|SECURITY-DENY|PROCESS_FAULT pid=|Exception in thread", trace):
    sys.exit("RUSTROVER_CLI_ECHEC trace=" + sys.argv[1])
sorties = re.findall(r"PROCESS_EXIT .* image=/usr/lib/jvm/java25/bin/java code=(\S+)", trace)
if sorties != ["0", "0"]:
    sys.exit(f"RUSTROVER_CLI_ECHEC codes={sorties}")
for marqueur in ("Basic commands and options:", "=== Built-in commands", "inspect",
                 "=== Database Tools and SQL commands", "=== Remote Development commands",
                 "=== AUTORUN FIN === statut=0"):
    if f"] {marqueur}\n" not in trace:
        sys.exit(f"RUSTROVER_CLI_ECHEC absent={marqueur}")
print("RUSTROVER_CLI_OK accel=" + sys.argv[2])
PY
