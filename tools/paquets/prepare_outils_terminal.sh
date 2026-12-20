#!/usr/bin/env bash
# Outils que Claude Code attend d'un terminal : Python, curl, compilateur C,
# make, patch, ssh, FFmpeg et ffplay, HTTPS pour le wget de BusyBox. Complement du volume
# « outils » (bplab.py outils --complement SORTIE).
#   prepare_outils_terminal.sh TRAVAIL SORTIE_NEUVE STAGE_IDE STAGE_RUST
# Paquets Alpine verifies par apk contre la cle officielle. TRAVAIL contient
# apk.static et cles/ (prepare_atelier_ide.sh). Un fichier deja fourni par les
# volumes IDE ou Rust est retire : le noyau refuse un volume qui en remplace un.
set -euo pipefail
ici=$(cd "$(dirname "$0")" && pwd)
travail=$(cd "${1:?travail}" && pwd); out=${2:?sortie neuve}
ide=$(cd "${3:?stage IDE}" && pwd); rust=$(cd "${4:?stage Rust}" && pwd)
alpine=https://dl-cdn.alpinelinux.org/alpine/v3.23
mkdir "$out"; out=$(cd "$out" && pwd)
"$travail/apk.static" --arch x86_64 -X "$alpine/main" -X "$alpine/community" --keys-dir "$travail/cles" \
  --root "$out" --initdb --usermode --no-scripts --no-chown add \
  python3 py3-pip py3-yaml curl gcc musl-dev make patch file openssh-client-default \
  ca-certificates-bundle ssl_client ffmpeg ffplay >/dev/null
# Le nom de la commande amont est ffplay. Accepter aussi ffmplay dans
# le terminal, y compris sans prise en charge des liens symboliques.
for programme in ffmpeg ffprobe ffplay; do
  test -x "$out/usr/bin/$programme" || { echo "Absent : $programme" >&2; exit 1; }
done
printf '%s\n' '#!/bin/sh' 'exec /usr/bin/ffplay "$@"' > "$out/usr/bin/ffmplay"
chmod 755 "$out/usr/bin/ffmplay"
rm -rf "$out"/lib/apk "$out"/etc/apk "$out"/var "$out"/proc "$out"/dev
# `pip install --user` ecrit dans le dossier personnel, pas dans le volume.
rm -f "$out"/usr/lib/python3.*/EXTERNALLY-MANAGED
# La libc partagee est celle du systeme : jamais une seconde copie.
rm -f "$out/usr/lib/libc.so"
echo 'INPUT(/lib/ld-musl-x86_64.so.1)' > "$out/usr/lib/libc.so"
"$ici/materialise_liens.sh" "$out"
python3 - "$ici" "$out" "$ide" "$rust" <<'P'
import sys
from pathlib import Path
sys.path.insert(0, sys.argv[1])
from volume_rustrover import APPLETS, outil_admis, selection_ide, selection_rust
out, ide, rust = map(Path, sys.argv[2:])
def fourni(nom):
    return ((selection_ide(nom) and (ide / nom).is_file()) or (selection_rust(nom) and (rust / nom).is_file())
            or nom in {"usr/bin/" + a for a in APPLETS})
doublons = gardes = 0
for f in sorted(p for p in out.rglob("*") if p.is_file()):
    nom = f.relative_to(out).as_posix()
    if fourni(nom) or not outil_admis(nom):
        f.unlink()
        doublons += fourni(nom)
    else:
        gardes += 1
print(f"OUTILS_TERMINAL fichiers={gardes} deja_fournis={doublons}")
P
find "$out" -type d -empty -delete
du -sm "$out" | sed 's/^/OUTILS_TERMINAL_Mo /'
