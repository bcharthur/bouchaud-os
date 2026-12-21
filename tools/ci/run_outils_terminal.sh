#!/usr/bin/env bash
# Les outils du terminal de Claude Code (Python, curl, cc, make) dans l'invite.
#   tools/ci/run_outils_terminal.sh NOYAU_UEFI.elf OUTILS STAGE_IDE STAGE_RUST [--https]
# L'invite recoit OUTILS et, depuis les volumes IDE et Rust, les bibliotheques
# qu'il n'embarque pas : le melange exact de la machine. --https joint Internet.
# UEFI obligatoire : gcc est a adresse fixe (BOUCHAUD_FENETRE_BASSE_V1).
set -euo pipefail
cd "$(dirname "$0")/../.."
NOYAU=$(realpath "${1:?noyau UEFI}"); OUTILS=${2:?outils}; IDE=${3:?stage IDE}; RUST=${4:?stage Rust}
T=$(mktemp -d); trap 'rm -rf "$T"; kill ${SRV:-} 2>/dev/null || true' EXIT
S=$T/s; mkdir -p "$S/bin" "$S/lib" "$S/usr/lib" "$S/usr/bin" "$S/essai" "$S/etc/ssl/certs" "$T/www"
cp -a "$OUTILS/." "$S/"
cp "$IDE/bin/busybox" "$S/bin/busybox"; cp "$IDE/bin/busybox" "$S/bin/sh"
for a in cat chmod wget; do cp "$IDE/bin/busybox" "$S/usr/bin/$a"; done
for f in "$IDE"/usr/lib/*.so*; do n=$(basename "$f"); [ -e "$S/usr/lib/$n" ] || [ ! -f "$f" ] || cp "$f" "$S/usr/lib/"; done
for f in usr/bin/ld usr/lib/libbfd-2.42.so usr/lib/libctf.so.0 usr/lib/libsframe.so.1 usr/lib/libjansson.so.4 usr/lib/libgcc_s.so; do cp "$RUST/$f" "$S/$f"; done
cp "${BO_MUSL:-$IDE/../../stage-cn/lib/ld-musl-x86_64.so.1}" "$S/lib/ld-musl-x86_64.so.1"
cp /etc/ssl/certs/ca-certificates.crt "$S/etc/ssl/certs/"
echo BONJOUR_CURL > "$T/www/a"
PORT=$(python3 -c 'import socket; s=socket.socket(); s.bind(("127.0.0.1",0)); print(s.getsockname()[1])')
python3 -m http.server -b 127.0.0.1 -d "$T/www" "$PORT" >/dev/null 2>&1 & SRV=$!
cat > "$S/essai/essai.sh" <<FIN
export PATH=/usr/bin:/bin HOME=/essai LD_LIBRARY_PATH=/lib:/usr/lib
cd /essai
v() { if [ "\$2" = "\$3" ]; then echo "  ok    \$1"; else echo "  ECHEC \$1 : \$2"; fi; }
v python "\$(python3 -c 'import ssl,sqlite3,json,yaml,ctypes,hashlib; print(sum(range(10)))' 2>&1)" 45
v sous-processus "\$(python3 -c 'import subprocess; print(subprocess.run(["/bin/busybox","echo","x"],capture_output=True,text=True).stdout.strip())' 2>&1)" x
v fils "\$(python3 -c 'from concurrent.futures import ThreadPoolExecutor as T; print(sum(T(8).map(len,["ab"]*50)))' 2>&1)" 100
v pip "\$(python3 -m pip --version 2>&1 | /bin/busybox cut -d' ' -f1)" pip
v curl "\$(curl -sS -m 20 http://10.0.2.2:$PORT/a 2>&1)" BONJOUR_CURL
printf '#include <stdio.h>\n#include <math.h>\nint main(int c,char**v){printf("%%d\\\\n",(int)sqrt(c*1764.0));}\n' > a.c
printf 'a: a.c\n\tcc -O2 -Wall -o a a.c -lm\ns: a.c\n\tcc -static -o s a.c -lm\n' > Makefile
make a s > make.log 2>&1; v make \$? 0
[ -x a ] && [ -x s ] || while read -r l; do echo "  | \$l"; done < make.log
v cc-dynamique "\$(./a 2>&1)" 42
v cc-statique "\$(./s 2>&1)" 42
v file "\$(file -b a | /bin/busybox cut -c1-10)" 'ELF 64-bit'
printf 'un\n' > t; printf -- '--- t\n+++ t\n@@ -1 +1 @@\n-un\n+deux\n' > p
v patch "\$(patch -s t p 2>&1; /bin/busybox cat t)" deux
v ssh "\$(ssh -V 2>&1 | /bin/busybox cut -c1-7)" OpenSSH
$( [ "${5:-}" = --https ] && cat <<'H'
u=https://static.crates.io/crates/cfg-if/cfg-if-1.0.0.crate
v curl-https "$(curl -sS -m 60 -o c -w '%{http_code}' $u 2>&1)" 200
v python-https "$(python3 -c "import urllib.request as r; print(r.urlopen('$u',timeout=60).status)" 2>&1 | /bin/busybox tail -n1)" 200
v wget-https "$(/bin/busybox wget -q -T 60 -O w $u 2>&1; /bin/busybox cmp c w && echo pareil)" pareil
H
)
echo OUTILS_TERMINAL_FIN
FIN
echo 'ifup ; /bin/sh /essai/essai.sh' > "$S/autorun";
TOOLCHAIN=$(sed -n 's/^channel *= *"\(.*\)"/\1/p' rust-toolchain.toml)
C=${CARGO_TARGET_DIR:-target}/constructeur-uefi; mkdir -p "$C"; cp -r tools/reference/uefi-image-builder/. "$C/"
(cd "$C" && env -u CARGO_TARGET_DIR cargo +"$TOOLCHAIN" build --release -q)
"$C/target/release/bouchaud-reference-uefi-image-builder" "$NOYAU" "$T/b.bin" >/dev/null
cp "${OVMF_VARS:-/usr/share/OVMF/OVMF_VARS_4M.fd}" "$T/vars.fd"
(cd tools/userland && TMPDIR=$T IMAGE="$T/p.img" ./mkdisk.sh "$S" >/dev/null)
accel=(-accel tcg -cpu max); [ "${BO_QEMU_KVM:-0}" = 1 ] && accel=(-accel kvm -cpu host)
timeout 600 qemu-system-x86_64 -machine pc \
  -drive if=pflash,format=raw,unit=0,readonly=on,file="${OVMF_CODE:-/usr/share/OVMF/OVMF_CODE_4M.fd}" \
  -drive if=pflash,format=raw,unit=1,file="$T/vars.fd" \
  -drive if=ide,index=0,format=raw,file="$T/b.bin" -drive if=ide,index=1,format=raw,file="$T/p.img" -m 4096 -smp 4 "${accel[@]}" \
  -display none -no-reboot -netdev user,id=n -device e1000,netdev=n -device isa-debug-exit,iobase=0xf4,iosize=0x04 \
  -serial file:"$T/l" || true
sed -e 's/\x1b\[[0-9;]*[A-Za-z]//g' -e 's/^\[[0-9:]*\]\[[^]]*\]\[FPS: [^]]*\] //' "$T/l" | tr -d '\r' > "$T/emis"
[ -z "${OUTILS_JOURNAL:-}" ] || cp "$T/emis" "$OUTILS_JOURNAL"
grep -aE '^  (ok|ECHEC|\|) ' "$T/emis" || true
attendus=$([ "${5:-}" = --https ] && echo 14 || echo 11)
if grep -aq '^OUTILS_TERMINAL_FIN' "$T/emis" && [ "$(grep -acE '^  ok ' "$T/emis")" = "$attendus" ] && ! grep -aqE 'KERNEL PANIC|panicked at' "$T/emis"; then echo OUTILS_TERMINAL_OK; else echo OUTILS_TERMINAL_ECHEC; exit 1; fi
