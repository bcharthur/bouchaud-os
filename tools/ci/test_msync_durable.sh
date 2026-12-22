#!/usr/bin/env bash
# Couper la VM des que MS_SYNC est acquitte, relire sans fermer le fichier.
set -euo pipefail
cd "$(dirname "$0")/../.."
boot=${1:?image BIOS}
out=$(mktemp -d)
trap 'rm -rf "$out"' EXIT
mkdir -p "$out/scenario/bin"
for mode in MSYNC FSYNC FDATASYNC; do
echo "$mode"
musl-gcc -D"TEST_$mode" -static-pie -O2 -Wall tools/userland/msync-durable-probe.c -o "$out/scenario/bin/probe"
printf 'console-async off\n/bin/probe\n' >"$out/scenario/autorun"
IMAGE="$out/$mode.img" bash tools/userland/mkdisk.sh "$out/scenario" >/dev/null
python3 - "$boot" "$out/$mode.img" <<'PY'
import os, select, subprocess, sys, time
args = ["qemu-system-x86_64", "-cpu", "max", "-accel", "tcg", "-m", "2048",
        "-smp", "2", "-display", "none", "-no-reboot", "-serial", "stdio"]
for image in sys.argv[1:]:
    args += ["-drive", f"format=raw,file={image}"]
for attendu in [b"MSYNC_DURABLE_ACQUITTE", b"MSYNC_DURABLE_RELU"]:
    vm = subprocess.Popen(args, stdout=subprocess.PIPE)
    fin = time.monotonic() + 90
    journal = b""
    try:
        while attendu not in journal:
            if not select.select([vm.stdout], [], [], max(0, fin - time.monotonic()))[0]:
                raise SystemExit("Delai depasse " + repr(journal[-320:]))
            bloc = os.read(vm.stdout.fileno(), 8192)
            journal += bloc
            if not bloc or b"MSYNC_DURABLE_ECHEC" in journal or b"KERNEL PANIC" in journal:
                raise SystemExit("Relecture impossible " + repr(journal[-320:]))
    finally:
        vm.kill()
        vm.wait()
    print(attendu.decode())
PY
done
