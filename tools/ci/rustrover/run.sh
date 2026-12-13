#!/usr/bin/env bash
# Banc KVM isolé. Le clone et HOME ne survivent pas à la VM.
# Ne monte ni dépôt hôte, ni répertoire personnel, ni image de disque physique.
set -euo pipefail
umask 077
cd "$(dirname "$0")/../../.."
boot=$(realpath "${1:?bootimage BIOS}")
stage=$(realpath "${2:?stage graphique avec git et codex}")
sha=${3:?commit attendu de la branche par défaut}
out=${4:?répertoire de résultat neuf}
mkdir "$out"
out=$(realpath "$out")
s="$out/scen"
rr=opt/rustrover
mkdir -p "$s"/{bin,lib,etc/ssl/certs,usr/bin,usr/lib,usr/share,usr/libexec/git-core} \
    "$s/$rr"/{lib,plugins}
cp -L "${BO_MUSL:-/lib/ld-musl-x86_64.so.1}" "$s/lib/ld-musl-x86_64.so.1"
cp "${BO_CA:-/etc/ssl/certs/ca-certificates.crt}" "$s/etc/ssl/certs/ca-certificates.crt"
cp "$stage"/bin/{sh,busybox} "$s/bin/"
cp "$stage"/usr/bin/{git,codex} "$s/usr/bin/"
cp "$stage/usr/libexec/git-core/git-remote-https" "$s/usr/libexec/git-core/"
cp -r "$stage/usr/share/git-core" "$s/usr/share/"
cp -r "$stage"/usr/lib/{jvm,*.so.[0-9],libnghttp2.so.14} "$s/usr/lib/"
cp -r "$stage/$rr"/plugins/{jna-plugin,pty4j-plugin} "$s/$rr/plugins/"
cp "$stage/$rr"/lib/{util-8.jar,util.jar,intellij.libraries.jetbrains.annotations.jar} "$s/$rr/lib/"
tools/ci/rustrover/prepare.sh "$s" "$sha"
musl-gcc -O2 -Wall -Werror -static-pie -fPIE tools/userland/pty-probe.c -o "$s/pty-probe"
musl-gcc -O2 -Wall -Werror -static-pie -fPIE -pthread tools/userland/unix-name-probe.c -o "$s/unix-name"
musl-gcc -O2 -Wall -Werror -static-pie -fPIE tools/userland/sigsuspend-shell-probe.c -o "$s/sigsuspend"
cat > "$s/job.sh" <<'JOB'
/bin/busybox sleep 1 &
pid=$!
wait "$pid" && echo SHELL_JOB_OK
JOB
cat > "$s/push.sh" <<'PUSH'
set -eu
export PATH=/usr/bin:/bin
git init -q --bare /temoin.git
git init -q /editeur
cd /editeur
echo atelier > exemple
git add exemple
git -c user.name=Atelier -c user.email=atelier@example.invalid commit -q -m Essai
git push -q /temoin.git HEAD:refs/heads/codex/test
source=$(git rev-parse HEAD)
cible=$(git -C /temoin.git rev-parse refs/heads/codex/test)
test -n "$source" && test "$source" = "$cible" && echo GIT_PUSH_LOCAL_OK
PUSH
cat > "$s/autorun" <<'GUEST'
console-async off
/unix-name
/sigsuspend
/bin/sh /job.sh
/bin/sh /push.sh
/pty-probe
ifup
/bin/sh /usr/share/bouchaud/pty/test.sh
GUEST
IMAGE="$out/dev.img" tools/userland/mkdisk.sh "$s" >"$out/image.log"
log="$out/serie.log"
rc=0
timeout 240 qemu-system-x86_64 -accel kvm -cpu host -smp 2 -m 6144 -display none \
    -nic user,model=e1000 -no-reboot -device isa-debug-exit,iobase=0xf4,iosize=0x04 \
    -drive "format=raw,snapshot=on,file=$boot" -drive "format=raw,file=$out/dev.img" \
    -serial "file:$log" || rc=$?
if [[ "$rc" != 33 ]] || grep -aEq 'KERNEL PANIC|panicked at|PROCESS_FAULT pid=|PTYJ_DELAI' "$log"; then
    echo "Echec KVM ($rc), consulter $log" >&2
    exit 1
fi
for marque in UNIX_GETSOCKNAME_OK UNIX_RELANCE_OK SIGSUSPEND_SHELL_OK SHELL_JOB_OK \
    GIT_PUSH_LOCAL_OK PTY_INTERACTIF_OK PTYJ_SHELL_OK \
    "PTYJ_CLONE_OK $sha" PTYJ_CODEX_ACCUEIL PTYJ_CODEX_BAS PTYJ_CODEX_HAUT 'PTYJ_FIN 0'; do
    grep -aFq "$marque" "$log" || { echo "Absent : $marque ($log)" >&2; exit 1; }
    echo "$marque"
done
