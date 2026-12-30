#!/usr/bin/env bash
# BOUCHAUD_TRIGKEY_AB_IMAGE_V1 — image A/B de PRE-QUALIFICATION.
#
# Usage: bash tools/release/build_trigkey_ab_image.sh target/trigkey-ab
# N'écrit JAMAIS sur un disque/USB : produit uniquement des fichiers sous OUT.
# Système initial A=bon, B=bon (non candidat). Les quatre services natifs
# nécessaires au commit de santé sont embarqués dans les deux slots.
# Pas de clé de version de production : updated ne peut pas accepter d'update
# signée tant qu'une vraie politique de confiance n'a pas été configurée.
# PHYSICAL=NOT_RUN, même après compilation réussie.
#
# BO_PROFIL=lab (BOUCHAUD_LAB_PHYSIQUE_V1) : image du LABORATOIRE physique
# (tools/lab/bplab.py), jamais une release. Elle ajoute, sans rien retirer :
#   cle-usb-test   disques internes (NVMe, ATA) en lecture seule ; seule la cle
#                  USB dont le GUID GPT est BO_MEDIA_AUTORISE est inscriptible ;
#   cle-lab        confiance en la seule cle LAB (BOUCHAUD_CLE_LAB, publique) ;
#   BRDP           plan de controle authentifie (BOUCHAUD_DEBUG_TOKEN) ;
#   ota.conf       canal lab, source BO_OTA_SOURCE (miroir HTTP du labo),
#                  redemarrage consenti : un candidat signe LAB s'installe dans
#                  le slot inactif et redemarre seul ; sante ou rollback A/B.
# Les valeurs secretes viennent de l'environnement (bplab les lit dans
# ~/.config/bouchaud-lab) et ne sont jamais ecrites dans OUT.
#
# BO_PROFIL=lab-nvme (BOUCHAUD_LAB_NVME_V1) : le systeme de developpement
# INSTALLE sur le NVMe. L'image produite est un support d'installation ; le
# meme noyau tourne ensuite depuis le disque. Elle ecrit sur le seul disque NVMe
# dont le numero de serie est BO_NVME_SERIE, porte la cle LAB et BRDP, et suit
# le canal LAB (BO_OTA_SOURCE propre a ce profil, jamais celui de la cle USB).
set -euo pipefail
cd "$(dirname "$0")/../.."
OUT=${1:?usage: build_trigkey_ab_image.sh OUT_DIR}
# BOUCHAUD_STATE_AB_V1 : partition des donnees utilisateur (Mio). Un disque
# installe la garde a travers toutes les mises a jour (tools/ci/run_state_ab.sh).
export BO_AB_STATE_MIO=${BO_AB_STATE_MIO:-256}
PROFIL=${BO_PROFIL:-production}
FEATURES=uefi-boot,reference-bringup,reference-desktop
MEDIA=""
case "$PROFIL" in
  production)
    for v in BOUCHAUD_CLE_LAB BOUCHAUD_CLE_PQ BOUCHAUD_DEBUG_TOKEN BO_MEDIA_AUTORISE BO_NVME_SERIE BOUCHAUD_NVME_SERIE; do
      [ -z "${!v:-}" ] || { echo "TRIGKEY_AB_REFUSE $v pose hors profil lab" >&2; exit 2; }
    done
    FEATURES="$FEATURES,installateur" ;;
  lab|lab-nvme)
    [[ "${BOUCHAUD_CLE_LAB:-}" =~ ^[0-9a-f]{64}$ ]] || { echo "TRIGKEY_AB_REFUSE lab_cle_publique_absente" >&2; exit 2; }
    [ "${#BOUCHAUD_DEBUG_TOKEN}" -ge 32 ] 2>/dev/null || { echo "TRIGKEY_AB_REFUSE lab_jeton_brdp_absent_ou_court" >&2; exit 2; }
    if [ "$PROFIL" = lab ]; then
      [[ "${BO_MEDIA_AUTORISE:-}" =~ ^[0-9a-f]{32}$ ]] || { echo "TRIGKEY_AB_REFUSE lab_guid_media_invalide" >&2; exit 2; }
      [ -z "${BO_NVME_SERIE:-}" ] || { echo "TRIGKEY_AB_REFUSE serie_nvme_hors_profil_lab_nvme" >&2; exit 2; }
    else
      [ -z "${BO_MEDIA_AUTORISE:-}" ] || { echo "TRIGKEY_AB_REFUSE guid_media_hors_profil_lab" >&2; exit 2; }
      [[ "${BO_NVME_SERIE:-}" =~ ^[A-Za-z0-9._-]([A-Za-z0-9._\ -]{0,18}[A-Za-z0-9._-])?$ ]] \
        || { echo "TRIGKEY_AB_REFUSE serie_nvme_absente_ou_invalide" >&2; exit 2; }
    fi
    # Une ou plusieurs sources (separees par des espaces) : l'agent essaie chaque `source=`.
    [ -n "${BO_OTA_SOURCE:-}" ] || { echo "TRIGKEY_AB_REFUSE lab_source_ota_absente" >&2; exit 2; }
    for s in $BO_OTA_SOURCE; do
      [[ "$s" =~ ^http://[A-Za-z0-9.:-]+(/[A-Za-z0-9._/-]*)?$ ]] || { echo "TRIGKEY_AB_REFUSE lab_source_ota_invalide" >&2; exit 2; }
    done
    [ "${BO_SEQUENCE:-0}" -gt 0 ] || { echo "TRIGKEY_AB_REFUSE lab_sequence_absente" >&2; exit 2; }
    export BO_OTA_CANAL=lab BO_OTA_REDEMARRAGE=consenti
    if [ "$PROFIL" = lab ]; then
      FEATURES="$FEATURES,cle-usb-test,cle-lab"
      MEDIA=$BO_MEDIA_AUTORISE
      # BOUCHAUD_BLACKBOX_VOLUME_V1 : l'enregistreur de vol sur la cle A/B.
      export BO_AB_BLACKBOX_MIO=${BO_AB_BLACKBOX_MIO:-32}
    else
      FEATURES="$FEATURES,installateur,cle-lab,lab-nvme"
      export BOUCHAUD_NVME_SERIE=$BO_NVME_SERIE
    fi
    # BOUCHAUD_SLOT_TAILLE_FIXE_V1 : les slots de la cle LAB en service
    # (107 Mio). Minimal comme complet : meme disposition, donc OTA possible.
    export BO_AB_SLOT_OCTETS=${BO_AB_SLOT_OCTETS:-112197632} ;;
  *) echo "TRIGKEY_AB_REFUSE profil_inconnu $PROFIL" >&2; exit 2 ;;
esac
# BOUCHAUD_LAB_COMPLET_V1 : deux profils LAB. Minimal (defaut) : noyau,
# services, pilotes, reprise -- rapide. Complet (BO_LAB_COMPLET=1) : le systeme
# utilisable, Ladybird compris, sous forme multi-appels strippee et ramdisk
# zstd (BOUCHAUD_RAMDISK_ZSTD_V1) pour tenir dans le slot de 107 Mio.
LAB_COMPLET=${BO_LAB_COMPLET:-0}
if [ "$LAB_COMPLET" = 1 ]; then
  [ "$PROFIL" != production ] || { echo "TRIGKEY_AB_REFUSE lab_complet_hors_profil_lab" >&2; exit 2; }
  [ -d "${BO_NATIF_LADYBIRD:-}" ] || { echo "TRIGKEY_AB_REFUSE lab_complet_sans_artefact_ladybird" >&2; exit 2; }
  export BO_LADYBIRD_UNIQUE=1
fi
# BOUCHAUD_LAB_CANDIDAT_DEFAILLANT_V1 : un candidat VOLONTAIREMENT defectueux
# pour demontrer la reprise A/B (le noyau panique avant toute sante, a chaque
# demarrage ; en profil lab la panique redemarre, le chargeur decompte ses
# essais et revient au slot sain). Lab seulement, liste fermee.
BANC_AB=${BO_BANC_AB:-}
if [ -n "$BANC_AB" ]; then
  [ "$PROFIL" != production ] || { echo "TRIGKEY_AB_REFUSE banc_ab_hors_profil_lab" >&2; exit 2; }
  case "$BANC_AB" in
    banc-ab-panique) FEATURES="$FEATURES,$BANC_AB" ;;
    *) echo "TRIGKEY_AB_REFUSE banc_ab_inconnu $BANC_AB" >&2; exit 2 ;;
  esac
fi
# BOUCHAUD_DIAG_JALONS_V1 : jalons visuels de l'amorcage (prechargeur, journal
# du chargeur, noyau avant l'ecran de demarrage). Image LAB seulement.
DIAG=${BO_DIAG_JALONS:-0}
SHIM_FEATURES=()
if [ "$DIAG" = 1 ]; then
  [ "$PROFIL" != production ] || { echo "TRIGKEY_AB_REFUSE diag_jalons_hors_profil_lab" >&2; exit 2; }
  FEATURES="$FEATURES,diag-jalons"
  SHIM_FEATURES=(--features diag-jalons)
fi
export BO_DIAG_JALONS=$DIAG
[ -z "$(git status --porcelain --untracked-files=normal)" ] || {
  echo "TRIGKEY_AB_REFUSE arbre_sale : committer les changements d'abord" >&2; exit 2;
}
COMMIT=$(git rev-parse HEAD)
TOOLCHAIN=$(sed -n 's/^channel *= *"\(.*\)"/\1/p' rust-toolchain.toml)
[ -n "$TOOLCHAIN" ] || { echo "TRIGKEY_AB_REFUSE toolchain_absente" >&2; exit 2; }
mkdir -p "$OUT"
OUT=$(cd "$OUT" && pwd)
[ ! -e "$OUT/disque-ab.img" ] || {
  echo "TRIGKEY_AB_REFUSE image_deja_presente (aucun ecrasement)" >&2; exit 2;
}
WORK=$(mktemp -d)
trap 'rm -rf "$WORK"' EXIT

# Les mêmes chemins que le banc A/B de production.
cargo +"$TOOLCHAIN" build --release \
  --manifest-path tools/reference/uefi-preboot-probe/Cargo.toml \
  --target x86_64-unknown-uefi "${SHIM_FEATURES[@]}"
SHIM="$PWD/tools/reference/uefi-preboot-probe/target/x86_64-unknown-uefi/release/bouchaud-uefi-preboot-probe.efi"
BOUCHAUD_BUILD_COMMIT=$(git rev-parse --short=12 HEAD) BOUCHAUD_MEDIA_AUTORISE="$MEDIA" \
  cargo +"$TOOLCHAIN" build --target targets/x86_64-bouchaud_os_uefi.json \
  --no-default-features --features "$FEATURES"
cp target/x86_64-bouchaud_os_uefi/debug/bouchaud-os "$OUT/kernel.elf"
# Le noyau ne lit jamais sa table de symboles : 2 Mio rendus au slot, dont la
# partition est de taille fixe. `kernel.elf`, complet, reste a cote pour
# symboliser les pannes.
strip --strip-all -o "$OUT/kernel-slot.elf" "$OUT/kernel.elf"

cp -r tools/reference/uefi-image-builder "$WORK/builder"
(cd "$WORK/builder" && cargo +"$TOOLCHAIN" build --release -q)
BUILDER="$WORK/builder/target/release/bouchaud-reference-uefi-image-builder"
for slot in a b; do
  "$BUILDER" --charge-installation "$OUT/kernel-slot.elf" "$OUT/slot-$slot"
done
"$BUILDER" --charge-installation "$OUT/kernel-slot.elf" "$OUT/recovery"

# BOUCHAUD_DISQUE_D_ABORD_V1 : le chargeur de chaque slot est enveloppe par
# l'etage qui garde la priorite du disque interne sur une cle branchee.
cp "$OUT/slot-a/bootx64.efi" "$OUT/chargeur.efi"
BOUCHAUD_SUITE="$OUT/chargeur.efi" cargo +"$TOOLCHAIN" build --release \
  --manifest-path tools/reference/uefi-preboot-probe/Cargo.toml \
  --target x86_64-unknown-uefi --features etage-disque --bin bouchaud-etage-disque \
  --target-dir "$WORK/etage"
for slot in slot-a slot-b recovery; do
  cp "$WORK/etage/x86_64-unknown-uefi/release/bouchaud-etage-disque.efi" "$OUT/$slot/bootx64.efi"
done

# BOUCHAUD_LIVRAISON_V1 : le ramdisk de chaque slot est le SYSTEME COMPLET
# (tools/release/assemble_systeme.sh) : services, compositeur, DOOM, Ladybird
# (si BO_NATIF_LADYBIRD designe l'artefact natif), /etc/bouchaud (version, OTA
# stable). Sans Ladybird, l'image est construite mais declaree NON livrable.
bash tools/release/assemble_systeme.sh "$WORK/systeme" ${BO_NATIF_LADYBIRD:+"$BO_NATIF_LADYBIRD"} | tee "$OUT/systeme.txt"
# L'installateur du noyau recopie ces fichiers sur le disque interne. Le noyau
# n'y est pas deux fois : il est lu dans le slot demarre et compare a cette
# empreinte (BOUCHAUD_NOYAU_DU_SLOT_V1).
mkdir -p "$WORK/systeme/install"
cp "$SHIM" "$WORK/systeme/install/bootx64.efi"
cp "$OUT/slot-a/bootx64.efi" "$WORK/systeme/install/bouchaud-loader.efi"
cp "$OUT/slot-a/boot.json" "$WORK/systeme/install/"
sha256sum "$OUT/slot-a/kernel-x86_64" | cut -d' ' -f1 > "$WORK/systeme/install/kernel-x86_64.sha256"
cmp "$OUT/slot-a/kernel-x86_64" "$OUT/slot-b/kernel-x86_64"
# Tar USTAR deterministe (tools/release/tar_systeme.py) : le meme pour A et B.
python3 tools/release/tar_systeme.py "$WORK/systeme" "$OUT/slot-a/ramdisk" "$OUT/slot-b/ramdisk"
if [ "$LAB_COMPLET" = 1 ]; then
  # Deterministe a nombre de fils fixe ; le noyau verifie longueur et somme de
  # controle. --long=24 : fenetre de 16 Mio, le maximum accepte au demarrage
  # (system/ramdisk-core, FENETRE_MAX). Niveau 22 : une minute, et 270 Kio
  # rendus a une partition de taille fixe.
  zstd -q --ultra -22 --long=24 -T4 --check -f "$OUT/slot-a/ramdisk" -o "$OUT/slot-a/ramdisk.zst"
  mv "$OUT/slot-a/ramdisk.zst" "$OUT/slot-a/ramdisk"
  cp "$OUT/slot-a/ramdisk" "$OUT/slot-b/ramdisk"
  grep -q '^ladybird=present' "$WORK/systeme/etc/bouchaud/composants" || { echo "TRIGKEY_AB_REFUSE lab_complet_sans_ladybird" >&2; exit 2; }
fi
cp "$WORK/systeme/etc/bouchaud/composants" "$OUT/composants.txt"

# BOUCHAUD_RELEASE_V1 : l'image d'UN slot, telle que --disque-ab la pose --
# la charge utile d'une mise a jour (ce que `updated` ecrit dans le slot
# inactif et que le manifeste signe nomme).
"$BUILDER" --image-slot "$OUT/slot-a" "$OUT/system-slot.img"
"$BUILDER" --image-slot "$OUT/slot-b" "$WORK/system-b.img"
empreinte() { sha256sum "$1" | cut -d' ' -f1; }
# A actif, B Bon lui aussi : c'est le meme systeme complet. Declare vide, il
# laissait une cle neuve sans aucun retour possible depuis la recovery.
rustc +"$TOOLCHAIN" --edition 2021 -O tools/update/meta.rs -o "$WORK/meta"
"$WORK/meta" b-bon "$OUT/meta.img" "$(empreinte "$OUT/system-slot.img")" "$(empreinte "$WORK/system-b.img")"
"$BUILDER" --disque-ab "$OUT/disque-ab.img" "$SHIM" "$OUT/meta.img" \
  "$OUT/slot-a" "$OUT/slot-b" "$OUT/recovery" > "$OUT/disposition.txt"
# BOUCHAUD_LIVRAISON_V1 : une image de RELEASE (BO_SEQUENCE > 0) porte son
# registre anti-retour : slots A et B = release N, plancher = N (META blocs 3-4,
# encodeur independant d'update-core). Sans lui, un systeme fraichement
# installe se croirait en release 0 et l'agent OTA lui reproposerait sa
# propre release. Build de developpement (sequence 0) : registre vierge.
if [ "${BO_SEQUENCE:-0}" -gt 0 ]; then
  lba_meta=$(sed -n 's/.*nom=BOUCHAUD-META premier_lba=\([0-9]*\).*/\1/p' "$OUT/disposition.txt")
  [ -n "$lba_meta" ] || { echo "TRIGKEY_AB_REFUSE meta_introuvable" >&2; exit 2; }
  python3 tools/update/pose_anti_retour.py "$OUT/disque-ab.img" "$lba_meta" "$BO_SEQUENCE" "$BO_SEQUENCE"
fi
if [ "$PROFIL" = lab ]; then
  # Le GUID grave dans le noyau, pose sur le disque, relu sur le disque : les
  # trois doivent concorder, sinon la cle serait en lecture seule (ou pire,
  # une autre cle serait inscriptible) et l'image ne sort pas.
  python3 tools/release/pose_guid_disque_gpt.py "$OUT/disque-ab.img" "$MEDIA"
  [ "$(python3 tools/release/pose_guid_disque_gpt.py "$OUT/disque-ab.img" --lit)" = "$MEDIA" ] \
    || { echo "TRIGKEY_AB_REFUSE guid_relu_different" >&2; exit 1; }
  python3 -c "import sys; sys.exit(0 if bytes.fromhex(sys.argv[2]) in open(sys.argv[1],'rb').read() else 1)" \
    "$OUT/kernel.elf" "$MEDIA" || { echo "TRIGKEY_AB_REFUSE guid_absent_du_noyau" >&2; exit 1; }
fi
BO_PROFIL=$PROFIL python3 tools/release/verify_trigkey_ab_image.py "$OUT" "$COMMIT"
(cd "$OUT" && sha256sum disque-ab.img > disque-ab.img.sha256)
echo "TRIGKEY_AB_BUILD_ONLY_OK commit=${COMMIT:0:12} profil=$PROFIL image=$OUT/disque-ab.img PHYSICAL=NOT_RUN"
