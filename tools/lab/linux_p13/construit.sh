#!/usr/bin/env bash
# construit.sh DOSSIER SHA40 ADRESSE:PORT -- Linux natif sans disque, qui joue la
# qualification P13 officielle sur le Trigkey, en candidat A/B a un seul essai.
#   DOSSIER/slot/        contenu du slot (EFI)
#   DOSSIER/racine.tgz   environnement charge en memoire, servi par recoit.py
set -euo pipefail
ICI=$(cd "$(dirname "$0")" && pwd); RACINE=$(cd "$ICI/../../.." && pwd)
D=$(mkdir -p "${1:?DOSSIER}" && cd "$1" && pwd); SHA=${2:?SHA40}; HOTE=${3:?ADRESSE:PORT}
V=6.12.123 SOMME=392e4f76ff9c70efabf4dc6d35ed340934b8b8c58e1c02fe8e19c53d842d37d5
FW=https://gitlab.com/kernel-firmware/linux-firmware/-/raw/20251125
mkdir -p "$D/travail/fw/rtl_nic"
[ -f "$D/linux-$V.tar.xz" ] || curl -sf -o "$D/linux-$V.tar.xz" "https://cdn.kernel.org/pub/linux/kernel/v6.x/linux-$V.tar.xz"
echo "$SOMME  $D/linux-$V.tar.xz" | sha256sum -c -
grep rtl_nic "$ICI/../../gpu/linux_releve/microcodes.sha256" > "$D/travail/fw/sommes"
while read -r _ f; do [ -s "$D/travail/fw/$f" ] || curl -sfL -o "$D/travail/fw/$f" "$FW/$f"; done < "$D/travail/fw/sommes"
(cd "$D/travail/fw" && sha256sum --quiet -c sommes)
cp "$ICI"/{noyau.config,init,dhcp} "$D/travail/"; printf %s "$HOTE" > "$D/travail/hote"

docker build -q -t bo-p13-noyau - > /dev/null <<'F'
FROM debian:13-slim
RUN apt-get update -qq && apt-get install -qqy --no-install-recommends gcc make flex bison bc cpio xz-utils perl python3 libelf-dev libssl-dev kmod busybox-static rsync libc6-dev > /dev/null
F
docker run --rm --network none -u "$(id -u):$(id -g)" -v "$D:/s" -v "$D/travail:/travail" bo-p13-noyau bash -euc "
cd /s; [ -d linux-$V ] || tar xf linux-$V.tar.xz; cp /bin/busybox /travail/busybox
{ for r in bin dev proc sys tmp r lib lib/firmware lib/firmware/rtl_nic; do echo dir /\$r 0755 0 0; done
  echo nod /dev/console 0600 0 0 c 5 1
  for f in init dhcp; do echo file /\$f /travail/\$f 0755 0 0; done; echo file /hote /travail/hote 0644 0 0
  echo file /bin/busybox /travail/busybox 0755 0 0
  cd /travail/fw; for f in rtl_nic/*; do echo file /lib/firmware/\$f /travail/fw/\$f 0644 0 0; done; } > /travail/racine.liste
cd /s/linux-$V; make -s x86_64_defconfig; scripts/kconfig/merge_config.sh -m .config /travail/noyau.config > /dev/null; make -s olddefconfig
for c in BLOCK ATA SCSI BLK_DEV_NVME NVME_CORE USB_STORAGE MMC MTD MODULES DEVMEM EFIVAR_FS; do ! grep -q \"^CONFIG_\$c=\" .config || { echo \"REFUS CONFIG_\$c present\"; exit 1; }; done
for c in KVM_AMD R8169 CGROUPS TMPFS SP5100_TCO EFI_STUB CMDLINE_OVERRIDE; do grep -q \"^CONFIG_\$c=y\" .config || { echo \"REFUS CONFIG_\$c absent\"; exit 1; }; done
make -s -j\$(nproc) bzImage
! grep -Eq ' (nvme_probe|ata_host_alloc|scsi_add_host_with_dma|usb_stor_probe1|submit_bio)\$' System.map || { echo 'REFUS code disque present'; exit 1; }
rm -rf /s/slot; mkdir -p /s/slot; cp arch/x86/boot/bzImage /s/slot/bootx64.efi
: > /s/slot/kernel-x86_64; echo '{}' > /s/slot/boot.json"

# L'environnement : Debian, QEMU, et le depot au SHA exact avec son image.
rm -rf "$D/env"; mkdir -p "$D/env"
git clone -q --no-hardlinks "$RACINE" "$D/env/depot"; git -C "$D/env/depot" checkout -q "$SHA"
[ "$(git -C "$D/env/depot" rev-parse HEAD)" = "$SHA" ]
(cd "$D/env/depot" && tools/ci/build_kernel.sh > "$D/noyau-bouchaud.log" 2>&1 && tools/ci/fabrique-scenario-endurance.sh endurance-scenario kvm > "$D/scenario.log" 2>&1)
(cd "$D/env/depot/target" && find . -type f ! -name 'bootimage-bouchaud-os.bin' -delete && find . -type d -empty -delete)
cp "$ICI/campagne.sh" "$D/env/campagne.sh"
cat > "$D/env/Dockerfile" <<'F'
FROM debian:13-slim
RUN apt-get update -qq && apt-get install -qqy --no-install-recommends qemu-system-x86 python3 gcc libc6-dev musl-tools git curl ca-certificates systemd procps util-linux file xz-utils > /dev/null && git config --system --add safe.directory '*' && rm -rf /var/lib/apt/lists /usr/share/doc /usr/share/man /usr/share/locale
COPY depot /depot
COPY campagne.sh /campagne.sh
RUN chmod 755 /campagne.sh && touch /pret
F
docker build -q -t bo-p13-racine "$D/env" > /dev/null
# `.dockerenv` est un reste de l'export : cette racine ne tourne pas dans un
# conteneur, et systemd-detect-virt doit juger la machine, pas ce fichier.
c=$(docker create bo-p13-racine)
docker export "$c" | tar --delete -f - .dockerenv | gzip -1 > "$D/racine.tgz"; docker rm "$c" > /dev/null
ls -la "$D/racine.tgz" "$D/slot"; echo P13_LINUX_NATIF_OK
