#!/usr/bin/env bash
# construit.sh DOSSIER : image USB (UEFI) qui releve le GPU sous Linux.
# Telecharge et verifie les sources, compile dans un conteneur, verifie qu'aucun
# acces disque n'est possible. N'ecrit JAMAIS sur une cle : voir PILOTE_AMD_3D.md.
set -euo pipefail
ICI=$(cd "$(dirname "$0")" && pwd)
D=$(mkdir -p "${1:?usage: construit.sh DOSSIER}" && cd "$1" && pwd)
V=6.12.123 SOMME=392e4f76ff9c70efabf4dc6d35ed340934b8b8c58e1c02fe8e19c53d842d37d5
DEPOT=https://gitlab.com/kernel-firmware/linux-firmware/-/raw
mkdir -p "$D/travail/fw/amdgpu" "$D/travail/fw/rtl_nic"
[ -f "$D/linux-$V.tar.xz" ] || curl -sf -o "$D/linux-$V.tar.xz" "https://cdn.kernel.org/pub/linux/kernel/v6.x/linux-$V.tar.xz"
echo "$SOMME  $D/linux-$V.tar.xz" | sha256sum -c -
while read -r _ f; do
    # Les microcodes AMD sont ceux de Bouchaud OS : comparer a microcode egal.
    case $f in amdgpu/*) L=20260519 ;; *) L=20251125 ;; esac
    [ -s "$D/travail/fw/$f" ] || curl -sfL -o "$D/travail/fw/$f" "$DEPOT/$L/$f"
done < "$ICI/microcodes.sha256"
(cd "$D/travail/fw" && sha256sum --quiet -c "$ICI/microcodes.sha256")
cp "$ICI"/{noyau.config,init,dhcp,lit_registres.c} "$ICI/../registres_gfx.txt" "$D/travail/"
docker build -q -t bo-releve-linux - > /dev/null <<'F'
FROM debian:13-slim
RUN apt-get update -qq && apt-get install -qqy --no-install-recommends gcc make flex bison bc cpio xz-utils perl python3 libelf-dev libssl-dev kmod busybox-static rsync libc6-dev mtools dosfstools gdisk > /dev/null
F
docker run --rm --network none -u "$(id -u):$(id -g)" -v "$D:/s" -v "$D/travail:/travail" bo-releve-linux bash -euc "
cd /s; [ -d linux-$V ] || tar xf linux-$V.tar.xz
gcc -O2 -static -Wall -o /travail/lit_registres /travail/lit_registres.c; cp /bin/busybox /travail/busybox
{ for r in bin dev proc sys tmp lib lib/firmware lib/firmware/amdgpu lib/firmware/rtl_nic; do echo dir /\$r 0755 0 0; done
  echo nod /dev/console 0600 0 0 c 5 1
  echo file /init /travail/init 0755 0 0; echo file /dhcp /travail/dhcp 0755 0 0
  echo file /bin/busybox /travail/busybox 0755 0 0; echo file /bin/lit_registres /travail/lit_registres 0755 0 0
  echo file /registres_gfx.txt /travail/registres_gfx.txt 0644 0 0
  cd /travail/fw; for f in */*; do echo file /lib/firmware/\$f /travail/fw/\$f 0644 0 0; done; } > /travail/racine.liste
cd /s/linux-$V; make -s x86_64_defconfig; scripts/kconfig/merge_config.sh -m -s .config /travail/noyau.config > /dev/null 2>&1 || scripts/kconfig/merge_config.sh -m .config /travail/noyau.config > /dev/null; make -s olddefconfig
for c in BLOCK ATA SCSI BLK_DEV_NVME NVME_CORE USB_STORAGE MMC MTD MODULES DEVMEM EFIVAR_FS; do ! grep -q \"^CONFIG_\$c=\" .config || { echo \"REFUS CONFIG_\$c present\"; exit 1; }; done
for c in DRM_AMDGPU DRM_AMD_DC R8169 DEBUG_FS EVENT_TRACING HARDLOCKUP_DETECTOR DETECT_HUNG_TASK SP5100_TCO EFI_STUB CMDLINE_OVERRIDE; do grep -q \"^CONFIG_\$c=y\" .config || { echo \"REFUS CONFIG_\$c absent\"; exit 1; }; done
make -s -j\$(nproc) bzImage
! grep -Eq ' (nvme_probe|ata_host_alloc|scsi_add_host_with_dma|usb_stor_probe1|submit_bio)\$' System.map || { echo 'REFUS code disque present'; exit 1; }
I=/s/releve-linux.img; rm -f \$I; truncate -s 128M \$I
sgdisk -o -n 1:2048:0 -t 1:ef00 -c 1:RELEVE \$I > /dev/null
mkfs.fat -F 32 -n RELEVE --offset 2048 \$I \$(((262144 - 2048 - 34) / 2)) > /dev/null
mmd -i \$I@@1M ::/EFI ::/EFI/BOOT; mcopy -i \$I@@1M arch/x86/boot/bzImage ::/EFI/BOOT/BOOTX64.EFI
# La meme image dans un slot A/B : le prechargeur lance ce fichier EFI.
mkdir -p /s/slot; cp arch/x86/boot/bzImage /s/slot/bootx64.efi
: > /s/slot/kernel-x86_64; echo '{}' > /s/slot/boot.json
"
sha256sum "$D/releve-linux.img"; echo RELEVE_IMAGE_OK
