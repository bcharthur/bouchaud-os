#!/usr/bin/env bash
# BOUCHAUD_CANDIDAT_PHYSIQUE_V1 -- prepare le candidat Trigkey COMPLET depuis WSL (Ubuntu 24.04) ou Linux.
#
#   tools/lab/candidat-wsl.sh [COMMIT] [--depose] [--repetition-qemu]
#
# Etapes, dans l'ordre, chacune s'arrete avec une phrase claire :
#   1. prerequis (arbre propre, commit pousse, gh connecte, rustup, labo initialise) ;
#   2. paquets : tools/ci/apt-installe-ubuntu.sh (sources Ubuntu signees ; musl-gcc inclus) ;
#   3. firmwares Intel Wi-Fi/Bluetooth, extraits du paquet `linux-firmware` d'Ubuntu et prepares par
#      tools/lab/prepare-firmware-wifi-bt.py (jamais dans le depot) ;
#   4. artefact Ladybird natif de CI dont les ENTREES DE BUILD sont celles du commit (verifie) ;
#   5. `bplab image COMMIT` : construit l'image LAB A/B -- AUCUNE ecriture de disque ;
#   6. [--repetition-qemu] repetition du cycle complet sous QEMU ;
#   7. [--depose] `bplab file ajoute COMMIT` : depose la demande, sans la traiter.
# Ce script ne deploie rien, ne redemarre rien, n'ecrit sur aucun disque et ne touche pas au NVMe.
set -euo pipefail
cd "$(dirname "$0")/../.."
COMMIT=""; DEPOSE=0; REPETITION=0
for a in "$@"; do
  case "$a" in
    --depose) DEPOSE=1 ;;
    --repetition-qemu) REPETITION=1 ;;
    -*) echo "option inconnue : $a" >&2; exit 2 ;;
    *) COMMIT=$a ;;
  esac
done
COMMIT=$(git rev-parse "${COMMIT:-HEAD}")
CACHE=${BOUCHAUD_CACHE:-$HOME/.cache/bouchaud}
mkdir -p "$CACHE"
dit() { printf '\n== %s\n' "$*"; }
refuse() { echo "CANDIDAT_REFUSE $*" >&2; exit 1; }

dit "1/7 prerequis"
[ -z "$(git status --porcelain)" ] || refuse "arbre sale : committer d'abord (la construction refuse un arbre sale)"
git fetch -q origin
BR=$(git branch -r --contains "$COMMIT" | sed -n '1p' | tr -d ' ')
[ -n "$BR" ] || refuse "le commit ${COMMIT:0:12} n'est sur aucune branche distante : le pousser d'abord"
command -v gh >/dev/null || refuse "gh absent : sudo apt install gh puis gh auth login"
gh auth status >/dev/null 2>&1 || refuse "gh non connecte : gh auth login"
command -v rustup >/dev/null || refuse "rustup absent : https://rustup.rs (la chaine est epinglee par rust-toolchain.toml)"
[ -s "$HOME/.config/bouchaud-lab/lab.json" ] || refuse "laboratoire non initialise : python3 tools/lab/bplab.py init puis editer ~/.config/bouchaud-lab/lab.json"

dit "2/7 paquets (sources Ubuntu signees)"
tools/ci/apt-installe-ubuntu.sh musl-tools build-essential binutils qemu-system-x86 ovmf socat python3-venv curl
command -v musl-gcc >/dev/null || refuse "musl-gcc toujours absent apres installation de musl-tools"

dit "3/7 firmwares Intel Wi-Fi / Bluetooth"
FW="$CACHE/firmware-bo"
if [ ! -s "$FW/lib/firmware/iwlwifi-cc-a0-77.ucode" ] || [ ! -s "$FW/lib/firmware/intel/ibt-20-1-3.sfi" ]; then
  rm -rf "$CACHE/fw-deb" "$FW"; mkdir -p "$CACHE/fw-deb"
  ( cd "$CACHE/fw-deb" && apt-get download linux-firmware && dpkg-deb -x linux-firmware_*.deb . )
  [ -d "$CACHE/venv" ] || python3 -m venv "$CACHE/venv"
  "$CACHE/venv/bin/pip" install -q zstandard
  "$CACHE/venv/bin/python" tools/lab/prepare-firmware-wifi-bt.py "$CACHE/fw-deb/lib/firmware" "$FW"
fi
export BO_FIRMWARE_WIFI_BT=$FW
echo "FIRMWARE_PRET $FW"

dit "4/7 artefact Ladybird natif (entrees de build identiques au commit)"
NAT="$CACHE/native-browser-${COMMIT:0:12}"
if ! [ -s "$NAT/BOUCHAUD_ARTIFACT_MANIFEST.json" ] || ! bash tools/ci/verifie_artefact_ladybird.sh entrees "$NAT" >/dev/null 2>&1; then
  rm -rf "$NAT"
  trouve=0
  for id in $(gh api "repos/bcharthur/bouchaud-os/actions/artifacts?name=bouchaud-ladybird-native-browser&per_page=20" \
              --jq '.artifacts[] | select(.expired==false) | .id'); do
    tmp=$(mktemp -d "$CACHE/lb.XXXXXX")
    gh api "repos/bcharthur/bouchaud-os/actions/artifacts/$id/zip" > "$tmp/a.zip"
    mkdir -p "$tmp/n" && unzip -q "$tmp/a.zip" -d "$tmp/n"
    if bash tools/ci/verifie_artefact_ladybird.sh entrees "$tmp/n" >/dev/null 2>&1; then
      mv "$tmp/n" "$NAT"; rm -rf "$tmp"; trouve=1; echo "ARTEFACT_LADYBIRD artefact=$id"; break
    fi
    rm -rf "$tmp"
  done
  [ "$trouve" = 1 ] || refuse "aucun artefact Ladybird de CI n'a les entrees de build de ${COMMIT:0:12} : attendre le job ladybird-native-browser de ce commit (gh run list --commit ${COMMIT:0:12})"
fi
export BO_NATIF_LADYBIRD=$NAT

dit "5/7 image LAB A/B (BUILD_ONLY, aucune ecriture de disque)"
python3 tools/lab/bplab.py image "$COMMIT"
IMG=$(ls -dt "$HOME"/.local/share/bouchaud-lab/constructions/image-s*-"${COMMIT:0:12}" | sed -n '1p')
echo "IMAGE_PRETE $IMG/disque-ab.img"
sha256sum "$IMG/disque-ab.img"

if [ "$REPETITION" = 1 ]; then
  dit "6/7 repetition QEMU du cycle complet"
  tools/lab/repetition_qemu.sh "$IMG" "$COMMIT"
else
  dit "6/7 repetition QEMU ignoree (--repetition-qemu pour la jouer)"
fi

dit "7/7 depot"
if [ "$DEPOSE" = 1 ]; then
  python3 tools/lab/bplab.py file ajoute "$COMMIT"
  echo "DEPOSE : traite par 'bplab travailleur' (verdict : bplab etat). Aucun deploiement n'a ete lance ici."
else
  echo "NON_DEPOSE (ajouter --depose). Commande : python3 tools/lab/bplab.py file ajoute ${COMMIT:0:12}"
fi
cat <<EOF

QUALIFICATION PHYSIQUE (une seule passe, sur le Trigkey, avec votre autorisation pour le deploiement) :
  1. Atelier 2   : bureau, dock, centre de controle (volume/luminosite), themes ; ouvrir Bouchaud Commande.
  2. Dans Bouchaud Commande :  source /etc/bouchaud/qualification-physique.sh
     (Wi-Fi, Bluetooth, partage CPU ; une douzaine de secondes de calcul)
  3. Ladybird    : lancer le navigateur depuis le dock ; charger une page locale puis un site ;
                   noter le temps jusqu'a l'affichage et toute fenetre noire / figee.
  4. Copier le texte de l'ecran (ou le journal de telemetrie) dans un fichier, puis :
       python3 tools/lab/lit_qualification.py fichier.txt
  PASS / FAIL / NOT_RUN : un controle sans trace reste NOT_RUN, jamais PASS.
EOF
