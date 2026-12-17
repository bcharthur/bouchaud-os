#!/usr/bin/env bash
# Hôte : assembler le chargeur BIOS vendored autour de l'ELF produit dans
# l'invité. KVM : démarrer cet ELF sur un disque vierge et rejouer utimens.
set -euo pipefail
umask 077
cd "$(dirname "$0")/../../.."
source_noyau=$(realpath "${1:?répertoire de résultat de noyau.py}")
mkdir "${2:?répertoire témoin neuf}"
d=$(realpath "$2")
export TMPDIR="$d" CARGO_TARGET_DIR="$d/assemblage"
export KERNEL="$source_noyau/bouchaud-os"
arbre="$source_noyau/invité/os"
export KERNEL_MANIFEST="$arbre/Cargo.toml"
empreinte=$(sha256sum "$KERNEL" | cut -d' ' -f1)
grep -aFq "$empreinte  /persist/noyau" "$source_noyau/serie.log"
commit=$(sed -n 's/^export BOUCHAUD_BUILD_COMMIT=//p' "$source_noyau/invité/os.sh")
[[ $commit =~ ^[0-9a-f]{12}$ ]]
export RUSTUP_TOOLCHAIN=$(python3 -c 'import sys,tomllib; print(tomllib.load(open(sys.argv[1],"rb"))["toolchain"]["channel"])' "$arbre/rust-toolchain.toml")
(
    cd "$arbre/third_party/bootloader-0.9.34"
    cargo build --offline --locked --release --features binary,map_physical_memory \
        --bin bootloader -Zbuild-std=core -Zjson-target-spec --target x86_64-bootloader.json
)
llvm="$(rustc --print sysroot)/lib/rustlib/x86_64-unknown-linux-gnu/bin"
"$llvm/llvm-objcopy" -I elf64-x86-64 -O binary \
    "$CARGO_TARGET_DIR/x86_64-bootloader/release/bootloader" "$d/boot.bin"
truncate -s %512 "$d/boot.bin"
mkdir "$d/scen"
cp "$source_noyau/invité/"{utimens,umask}-probe "$d/scen/"
printf 'console-async off\n/utimens-probe\n/umask-probe\n' >"$d/scen/autorun"
IMAGE="$d/dev.img" tools/userland/mkdisk.sh "$d/scen" >"$d/image.log"
cd "$d"
rc=0
timeout 90 qemu-system-x86_64 -accel kvm -cpu host -smp 4 -m 4096 -display none -nic none \
    -no-reboot -device isa-debug-exit,iobase=0xf4,iosize=0x04 \
    -drive format=raw,snapshot=on,file=boot.bin -drive format=raw,file=dev.img \
    -serial file:serie.log || rc=$?
if [[ "$rc" != 33 ]] || grep -aEq 'KERNEL PANIC|panicked at|PROCESS_FAULT pid=|UTIMENS_ECHEC|UMASK_ECHEC' serie.log; then
    echo "Échec du démarrage ($rc), consulter $d/serie.log" >&2
    exit 1
fi
for marque in "BOUCHAUD_BUILD commit=$commit " UTIMENS_CARGO_OK UMASK_CARGO_OK '=== AUTORUN FIN === statut=0'; do
    grep -aFq "$marque" serie.log || { echo "Absent : $marque" >&2; exit 1; }
done
echo "NOYAU_NATIF_BOOT_KVM_OK $commit $empreinte"
