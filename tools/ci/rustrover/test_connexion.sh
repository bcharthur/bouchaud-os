#!/usr/bin/env bash
# Banc KVM sans réseau. Le noyau fourni doit inclure le profil volume_rr_rust.
set -euo pipefail
umask 077
boot=$(realpath "${1:?bootimage}")
mkdir "${2:?sortie neuve}"
out=$(realpath "$2")
cd "$(dirname "$0")/../../.."
export TMPDIR="$out"
mkdir -p "$out/scen/usr/bin"
for nom in xdg-open boucle-probe; do
    musl-gcc -static-pie -fPIE -O2 -Wall -Werror "tools/userland/$nom.c" -o "$out/scen/usr/bin/$nom"
done
cat >"$out/scen/autorun" <<'EOT'
console-async off
/usr/bin/boucle-probe
/usr/bin/xdg-open https://github.com.invalid/login
/usr/bin/xdg-open http://github.com/login
/usr/bin/xdg-open https://github.com/login
/usr/bin/xdg-open https://auth.openai.com/
/usr/bin/xdg-open https://claude.com/login
/usr/bin/xdg-open https://github.com/login
EOT
IMAGE="$out/dev.img" tools/userland/mkdisk.sh "$out/scen" >"$out/image.log"
cd "$out"
rc=0
timeout 60 qemu-system-x86_64 -accel kvm -cpu host -smp 4 -m 4096 -display none -nic none \
    -no-reboot -device isa-debug-exit,iobase=0xf4,iosize=0x04 \
    -drive format=raw,snapshot=on,file="$boot" -drive format=raw,file=dev.img -serial file:serie.log || rc=$?
grep -aq BOUCLE_LOCALE_OK serie.log
! grep -aEq 'KERNEL PANIC|PROCESS_FAULT pid=|panicked at' serie.log || exit 1
codes=$(grep -a 'PROCESS_EXIT ' serie.log | grep -aoE 'image=/usr/bin/xdg-open code=[0-9]+' | cut -d= -f3 | paste -sd, -)
[[ $codes == 1,1,0,0,0,1 && $rc == 35 ]]
echo BOUCLE_ET_OUVERTURE_OK
