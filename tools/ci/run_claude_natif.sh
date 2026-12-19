#!/usr/bin/env bash
# Le binaire OFFICIEL de Claude Code dans l'invite, sous UEFI (BOUCHAUD_FENETRE_BASSE_V1).
#
#   tools/ci/run_claude_natif.sh STAGE VERSION [SORTIE]
#
# STAGE : sortie de tools/paquets/prepare_claude.sh, plus lib/ld-musl-x86_64.so.1,
# usr/bin/{bash,git,rg} et leurs bibliotheques. Exige : sonde d'adresse fixe verte,
# `claude --version` == VERSION, un tour d'agent complet contre une API LOCALE
# factice (outil Bash, Git, ripgrep), le meme en mode interactif dans un vrai
# pseudo-terminal (celui de RustRover) avec un processeur AU REPOS entre deux
# echanges, aucune demande W+X, aucune panique.
#   BO_CN_ELF=noyau.elf BO_CN_ACCEL=kvm|tcg BO_CN_SMP=4 BO_CN_MEM=4096 BO_CN_S=600
set -euo pipefail
cd "$(dirname "$0")/../.."
STAGE=$(realpath "${1:?stage}"); VERSION=${2:?version attendue}; SORTIE=${3:-target/claude-natif}
TOOLCHAIN=$(sed -n 's/^channel *= *"\(.*\)"/\1/p' rust-toolchain.toml)
CIBLE=${CARGO_TARGET_DIR:-target}
OVMF_CODE=${OVMF_CODE:-/usr/share/OVMF/OVMF_CODE_4M.fd}
OVMF_VARS=${OVMF_VARS:-/usr/share/OVMF/OVMF_VARS_4M.fd}
ACCEL=${BO_CN_ACCEL:-$([ -w /dev/kvm ] && echo kvm || echo tcg)}
case "$ACCEL" in kvm) CPU=host ;; *) CPU=max ;; esac
rm -rf "$SORTIE"; mkdir -p "$SORTIE"; SORTIE=$(realpath "$SORTIE")
NOYAU=${BO_CN_ELF:-}
if [ -z "$NOYAU" ]; then
  cargo build --target targets/x86_64-bouchaud_os_uefi.json --no-default-features \
    --features uefi-boot >/dev/null # sans le bureau : seul ce chemin joue l autorun
  NOYAU=$CIBLE/x86_64-bouchaud_os_uefi/debug/bouchaud-os
fi
NOYAU=$(realpath "$NOYAU")
# Garde d'un passage a l'autre. Sans CARGO_TARGET_DIR : le constructeur lance un
# second cargo, qui attendrait sans fin le verrou du premier.
mkdir -p "$CIBLE/constructeur-uefi"
cp -r tools/reference/uefi-image-builder/. "$CIBLE/constructeur-uefi/"
(cd "$CIBLE/constructeur-uefi" && env -u CARGO_TARGET_DIR cargo +"$TOOLCHAIN" build --release -q)
"$CIBLE/constructeur-uefi/target/release/bouchaud-reference-uefi-image-builder" "$NOYAU" "$SORTIE/boot.img" >/dev/null

S=$SORTIE/scenario; mkdir -p "$S/bin"
cp -al "$STAGE/." "$S/" 2>/dev/null || cp -a "$STAGE/." "$S/"
musl-gcc -O2 -static -no-pie -Wall -Wextra -Werror tools/userland/adresse-fixe-probe.c -o "$S/bin/adresse-fixe-probe"
musl-gcc -O2 -static -Wall -Wextra -Werror tools/userland/terminal-probe.c -o "$S/bin/terminal-probe"
PORT=$(python3 -c 'import socket; s=socket.socket(); s.bind(("127.0.0.1",0)); print(s.getsockname()[1])')
rm -f "$S/autorun"
cat > "$S/autorun" <<FIN
ifup
export PATH=/usr/bin:/bin
export HOME=/home/essai
export SHELL=/usr/bin/bash
export ANTHROPIC_API_KEY=factice
export ANTHROPIC_BASE_URL=http://10.0.2.2:$PORT
export CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC=1
echo CN_DEBUT
/bin/adresse-fixe-probe
/usr/bin/claude --version
/usr/bin/claude -p salut --model claude-opus-5-5 --allowedTools Bash
/usr/bin/busybox rm -rf /tmp/depot
/bin/terminal-probe salut REPONSE_FACTICE_OK 60 /usr/bin/claude --model claude-opus-5-5 --permission-mode default --allowedTools Bash
echo CN_FIN
FIN
mkdir -p "$S/home/essai" "$S/tmp"; touch "$S/tmp/.garde"
# Les questions du premier lancement, deja repondues.
cat > "$S/home/essai/.claude.json" <<'FIN'
{"hasCompletedOnboarding": true, "theme": "dark", "customApiKeyResponses": {"approved": ["factice"], "rejected": []},
 "projects": {"/": {"hasTrustDialogAccepted": true, "hasCompletedProjectOnboarding": true, "allowedTools": []}}}
FIN
(cd tools/userland && TMPDIR="$SORTIE" IMAGE="$SORTIE/disque.img" ./mkdisk.sh "$S" >/dev/null)
cp "$OVMF_VARS" "$SORTIE/vars.fd"
python3 tools/ci/api_claude_factice.py "$PORT" "$SORTIE/api.log" & API=$!
LOG=$SORTIE/serie.log; : > "$LOG"
qemu-system-x86_64 -machine pc -accel "$ACCEL" -cpu "$CPU" -smp "${BO_CN_SMP:-4}" -m "${BO_CN_MEM:-4096}" \
  -drive if=pflash,format=raw,unit=0,readonly=on,file="$OVMF_CODE" \
  -drive if=pflash,format=raw,unit=1,file="$SORTIE/vars.fd" \
  -drive if=ide,index=0,media=disk,format=raw,file="$SORTIE/boot.img",snapshot=on \
  -drive if=ide,index=1,media=disk,format=raw,file="$SORTIE/disque.img",snapshot=on \
  -nic user,model=e1000 -vga std -serial file:"$LOG" -monitor none -display none -no-reboot </dev/null & QEMU=$!
arrete() { kill "$QEMU" "$API" 2>/dev/null || true; wait "$QEMU" "$API" 2>/dev/null || true; }
trap arrete EXIT
LIMITE=$((SECONDS + ${BO_CN_S:-600}))
while kill -0 "$QEMU" 2>/dev/null && (( SECONDS < LIMITE )); do
  grep -aEq $'(^|] )(\033\\[[0-9;]*m)*CN_FIN\r?$|KERNEL PANIC' "$LOG" && { sleep 1; break; }
  sleep 1
done
arrete; trap - EXIT
rm -f "$SORTIE/disque.img" "$SORTIE/boot.img"
P=$SORTIE/serie.propre; sed 's/\x1b\[[0-9;]*m//g' "$LOG" | tr -d '\r' > "$P"
grep -aE 'fenetre basse|ADRESSE_FIXE|Claude Code\)|REPONSE_FACTICE|TERMINAL_|WX_REFUSE|non implemente|PROCESS_FAULT|KERNEL PANIC|CN_(DEBUT|FIN)' "$P" | cut -c1-220 | awk 'NR <= 60' || true
cat "$SORTIE/api.log" 2>/dev/null | cut -c1-600 || true
echecs=()
for m in 'fenetre basse ouverte' 'ADRESSE_FIXE_PASS echecs=0' "$VERSION (Claude Code)" REPONSE_FACTICE_OK TERMINAL_OK CN_FIN; do
  grep -aqF "$m" "$P" || echecs+=("absent:${m// /_}")
done
for m in OUTIL_42 COMMITS_1 'git version' ripgrep "claude-cli/$VERSION"; do
  grep -qF "$m" "$SORTIE/api.log" || echecs+=("api_absent:${m// /_}")
done
# Un depot cree par `claude -p`, un autre par le mode interactif.
[ "$(grep -c COMMITS_1 "$SORTIE/api.log")" = 2 ] || echecs+=(outil_en_mode_interactif)
# `PROCESS_FAULT pid=` : un vrai defaut. La ligne PROCESS_DEATH cite ce mot pour
# toute sortie non nulle, meme un `git` hors depot (128) ; Claude, lui, doit finir a 0.
for m in 'KERNEL PANIC' 'PROCESS_FAULT pid=' 'image=/usr/lib/claude-code/claude code='; do
  if [ -n "$(awk -v m="$m" 'index($0, m) && !/PROCESS_EXIT.* code=0 /' "$P")" ]; then echecs+=("present:${m// /_}"); fi
done
# La sonde demande deux fois W+X et doit etre refusee ; Claude, jamais.
if [ -n "$(awk '/ADRESSE_FIXE_/ { apres = 1 } apres && /BOUCHAUD_WX_REFUSE/' "$P")" ]; then echecs+=(wx_demande_par_claude); fi
if [ ${#echecs[@]} -ne 0 ]; then echo "CLAUDE_NATIF_ECHEC accel=$ACCEL ${echecs[*]}"; exit 1; fi
echo "CLAUDE_NATIF_OK accel=$ACCEL version=$VERSION"
