#!/usr/bin/env bash
# BOUCHAUD_LIVRAISON_V1 -- le systeme complet d'un slot A/B (le contenu de son ramdisk).
#
#   tools/release/assemble_systeme.sh SORTIE [NATIF_LADYBIRD]
#
# Produit dans SORTIE l'arborescence que le noyau deplie dans son RAMFS au
# demarrage d'un slot, la MEME que la cle de reference Stage 2 (Ladybird,
# certificats, polices, page d'accueil -- tools/reference/prepare-reference-ladybird.ps1)
# plus ce qu'un systeme INSTALLE exige :
#   bin/serviced healthd updated logd   superviseur et services critiques (sante, mise a jour, journal)
#   bin/graphismed                      repartiteur graphique (anneau 3, service non critique)
#   bin/bo-ota                          agent OTA (anneau 3, service non critique)
#   bin/composited                      compositeur ring 3 (disponible ; le bureau par defaut reste l'Atelier)
#   doom, freedoom1.wad                 DOOM (doomgeneric epingle, Freedoom 0.13.0 verifie)
#   bo-navigateur, usr/libexec/ladybird, usr/share/ladybird, etc/ssl/certs
#                                       Ladybird et ses processus (artefact natif CI)
#   etc/bouchaud/version                version, commit, sequence, canal
#   etc/bouchaud/ota.conf               agent OTA : canal stable (GitHub latest/download),
#                                       telechargement automatique, redemarrage SUR CONSENTEMENT
#   etc/bouchaud/composants             ce qui est embarque, et ce qui MANQUE (fail closed)
#
# NATIF_LADYBIRD : le repertoire de l'artefact `bouchaud-ladybird-native-browser`.
# Absent : le systeme est assemble SANS Ladybird et `composants` le dit
# (livrable=non) -- jamais un faux complet.
#
# Variables : BO_VERSION (defaut : dev-<sha12>), BO_SEQUENCE (defaut 0 : build
# de developpement, que l'anti-retour ne confondra jamais avec une release),
# BO_OTA_SOURCE (defaut : releases/latest/download du depot ; plusieurs sources
# separees par des espaces deviennent plusieurs lignes `source=`).
set -euo pipefail
cd "$(dirname "$0")/../.."
SORTIE=${1:?usage: assemble_systeme.sh SORTIE [NATIF_LADYBIRD]}
NATIF=${2:-}
[ ! -e "$SORTIE" ] || [ -z "$(ls -A "$SORTIE")" ] || { echo "SYSTEME_REFUSE sortie_non_vide $SORTIE" >&2; exit 2; }
mkdir -p "$SORTIE"
SORTIE=$(cd "$SORTIE" && pwd)
COMMIT=$(git rev-parse HEAD)
VERSION=${BO_VERSION:-dev-${COMMIT:0:12}}
SEQUENCE=${BO_SEQUENCE:-0}
SOURCE=${BO_OTA_SOURCE:-https://github.com/bcharthur/bouchaud-os/releases/latest/download}
# BOUCHAUD_LAB_PHYSIQUE_V1 : le canal lab (miroir HTTP du laboratoire,
# redemarrage consenti) n'existe que dans une image construite pour le labo.
CANAL=${BO_OTA_CANAL:-stable}
REDEMARRAGE=${BO_OTA_REDEMARRAGE:-demande}
case "$CANAL:$REDEMARRAGE" in
  stable:demande|lab:consenti) ;;
  *) echo "SYSTEME_REFUSE canal_ou_redemarrage_invalide $CANAL:$REDEMARRAGE" >&2; exit 2 ;;
esac
[[ "$SEQUENCE" =~ ^[0-9]{1,19}$ ]] || { echo "SYSTEME_REFUSE sequence_invalide" >&2; exit 2; }
TRAVAIL=$(mktemp -d)
trap 'rm -rf -- "$TRAVAIL"' EXIT
mkdir -p "$SORTIE/bin" "$SORTIE/etc/bouchaud"

# --- services (BOGU, SDK natif) -----------------------------------------------
SDK=userland/libs/bouchaud-sdk/build-program.sh
for s in serviced healthd updated logd graphismed; do
  "$SDK" "$SORTIE/bin/$s" "userland/services/$s/$s.c"
done
# BOUCHAUD_OTA_ANNEAU3_V1 : l'agent OTA (Rust, musl statique), JAMAIS avec la
# CA de banc dans un systeme livre.
if [ -n "${BOUCHAUD_CA_BANC_DEV:-}" ]; then
  echo "SYSTEME_REFUS BOUCHAUD_CA_BANC_DEV pose : un systeme livre ne porte aucune CA de banc" >&2; exit 2
fi
tools/release/build_bo_ota.sh "$SORTIE/bin/bo-ota" >/dev/null
# BOUCHAUD_PAQUETS_V1 : le gestionnaire de paquets (sans la feature `banc`).
tools/release/build_bo_pkg.sh "$SORTIE/bin/bo-pkg" >/dev/null
# BOUCHAUD_FICHIERS_RING3_V1 : le gestionnaire de fichiers (Rust, `userland/libs/bo`).
tools/release/build_fichiers.sh "$SORTIE/bin/fichiers-gui" >/dev/null
# BOUCHAUD_COMMANDE_RING3_V1 : le terminal et son agent.
tools/release/build_commande.sh "$SORTIE/bin/commande-gui" >/dev/null
# BOUCHAUD_INSIGHTS_RING3_V1 : l'arbre des services et ce qu'ils consomment.
tools/release/build_insights.sh "$SORTIE/bin/insights-gui" >/dev/null
# BOUCHAUD_API_NATIVE_V1 : les applications natives livrees avec le systeme.
tools/release/build_application.sh userland/apps/relais "$SORTIE/usr/share/bouchaud/applications/Relais.bo" >/dev/null
tools/release/build_application.sh userland/apps/carnet "$SORTIE/usr/share/bouchaud/applications/Carnet.bo" >/dev/null
tools/release/build_application.sh userland/apps/meteo "$SORTIE/usr/share/bouchaud/applications/Météo.bo" >/dev/null
tools/release/build_application.sh userland/apps/minuteur "$SORTIE/usr/share/bouchaud/applications/Minuteur.bo" >/dev/null
tools/release/build_application.sh userland/apps/catalogue "$SORTIE/usr/share/bouchaud/applications/Catalogue.bo" >/dev/null

# BOUCHAUD_CLE_RETIREE_V1 : les cles d'editeur auxquelles ne plus se fier.
install -Dm644 system/editeurs-retires "$SORTIE/usr/share/bouchaud/editeurs-retires"

# --- compositeur ring 3 ---------------------------------------------------------
(cd userland/services/composited && OUT="$TRAVAIL/composited" bash ./build.sh >/dev/null)
cp "$TRAVAIL/composited/composited-slice" "$SORTIE/bin/composited"

# --- Calculatrice (application ring 3, BOUCHAUD_CALCULATRICE_RING3_V1) -----------
# Le bureau noyau ne dessine plus de calculatrice : il lance celle-ci.
# BOUCHAUD_PAQUETS_V1 : la Bibliotheque d'applications (client GUI ring 3).
musl-gcc -O2 -static-pie -fPIE -I userland/libs/police -o "$SORTIE/bin/bibliotheque-gui" \
  userland/apps/bibliotheque/bibliotheque-gui.c
musl-gcc -O2 -static-pie -fPIE -I userland/libs/police -o "$SORTIE/bin/calculatrice-gui" \
  userland/apps/calculatrice/calculatrice-gui.c
# BOUCHAUD_NOTES_RING3_V1 : Bouchaud Notes est elle aussi une application ring 3.
musl-gcc -O2 -static-pie -fPIE -I userland/libs/police -o "$SORTIE/bin/notes-gui" \
  userland/apps/notes/notes-gui.c
# BOUCHAUD_ESSAI_RUST_V1 : « Executer le programme » de Notes, dans son processus.
rustc --edition 2021 --target x86_64-unknown-linux-musl -C opt-level=2 -C panic=abort -C strip=symbols \
  -o "$SORTIE/bin/essai-rust" userland/apps/essai-rust/essai.rs
# Logiciels non natifs : la fenetre Logiciels, le pont X11 (xbridge) et l'installeur
# (bopkg). bopkg a besoin d'une libz.a musl : BOUCHAUD_LIBZ_A, sinon il est omis et
# la fenetre Logiciels ne pourra pas telecharger.
userland/apps/logiciels/build.sh "$SORTIE/bin/logiciels-gui"
# Logo officiel de RustRover, tel que l'IDE le livre (dock et barre de titre).
if [ -n "${BO_RR_LOGO:-}" ]; then
  mkdir -p "$SORTIE/usr/share/logos"; cp "$BO_RR_LOGO" "$SORTIE/usr/share/logos/rustrover.png"
  # Ses pixels, pour la barre de titre : le noyau ne lit pas de PNG.
  mkdir -p target; rustc --edition 2021 -A dead_code -o target/logo-rvba tools/gui/logo_logiciels.rs
  target/logo-rvba --rvba "$BO_RR_LOGO" "$SORTIE/usr/share/logos/rustrover.rvba"
  chmod 644 "$SORTIE/usr/share/logos/rustrover.png" "$SORTIE/usr/share/logos/rustrover.rvba"
fi
musl-gcc -O2 -static-pie -fPIE -I userland/libs/police -o "$SORTIE/bin/xbridge" userland/apps/xbridge/xbridge.c
# Programmes telecharges (Linux, Windows) : reconnus, installes, lances.
musl-gcc -O2 -static-pie -fPIE -o "$SORTIE/bin/prog" userland/apps/executables/prog.c
mkdir -p "$SORTIE/usr/share/x11-bouchaud"
cp -r assets/x11/. "$SORTIE/usr/share/x11-bouchaud/"
if [ -n "${BOUCHAUD_LIBZ_A:-}" ] && [ -f "$BOUCHAUD_LIBZ_A" ]; then
  userland/apps/bopkg/build.sh "$SORTIE/bin/bopkg" "$BOUCHAUD_LIBZ_A"
  mkdir -p "$SORTIE/usr/share/bouchaud"; cp userland/apps/bopkg/opengl.liste "$SORTIE/usr/share/bouchaud/"
else
  echo "SYSTEME_AVERTISSEMENT BOUCHAUD_LIBZ_A absent : bopkg omis" >&2
fi
# Chargeur dynamique musl : les logiciels installes par bopkg (paquets Alpine) sont
# lies dynamiquement et demandent /lib/ld-musl-x86_64.so.1.
LDMUSL=$(readlink -f /lib/ld-musl-x86_64.so.1 2>/dev/null || true)
if [ -n "$LDMUSL" ] && [ -f "$LDMUSL" ]; then
  mkdir -p "$SORTIE/lib"; cp "$LDMUSL" "$SORTIE/lib/ld-musl-x86_64.so.1"
else
  echo "SYSTEME_AVERTISSEMENT ld-musl absent de l'hote : les logiciels installes ne demarreront pas" >&2
fi
# Bibliotheques glibc des programmes Linux telecharges, preparees par
# tools/release/prepare_glibc.sh. LAB complet seulement.
if [ "${BO_LAB_COMPLET:-0}" = 1 ]; then
  if [ -n "${BOUCHAUD_GLIBC:-}" ] && [ -f "$BOUCHAUD_GLIBC/lib64/ld-linux-x86-64.so.2" ]; then
    mkdir -p "$SORTIE/lib"
    cp -r "$BOUCHAUD_GLIBC/lib64" "$SORTIE/"
    cp -r "$BOUCHAUD_GLIBC/lib/x86_64-linux-gnu" "$SORTIE/lib/"
    if [ -d "$BOUCHAUD_GLIBC/licences" ]; then
      mkdir -p "$SORTIE/usr/share/licences"; cp -r "$BOUCHAUD_GLIBC/licences" "$SORTIE/usr/share/licences/debian"
      cp "$BOUCHAUD_GLIBC/paquets.txt" "$SORTIE/usr/share/licences/debian/"
    else
      echo "SYSTEME_AVERTISSEMENT licences Debian absentes : rejouer tools/release/prepare_glibc.sh ; image a ne pas diffuser" >&2
    fi
    echo "GLIBC inclus : $(du -sk "$BOUCHAUD_GLIBC" | cut -f1) Kio"
  else
    echo "SYSTEME_AVERTISSEMENT BOUCHAUD_GLIBC absent : seuls les programmes Linux statiques ou musl demarreront" >&2
  fi
fi
# Les fonds d'ecran : application et lecteur frame-rust (GPL-3.0-only, programme separe), construit
# par userland/apps/frame/construit.sh. Sans lui, le bureau peint son propre fond.
if [ -n "${BOUCHAUD_FRAME:-}" ] && [ -x "$BOUCHAUD_FRAME/frame-ui" ]; then
  mkdir -p "$SORTIE/usr/lib/frame"; cp -r "$BOUCHAUD_FRAME/." "$SORTIE/usr/lib/frame/"
  musl-gcc -O2 -static-pie -fPIE -o "$SORTIE/bin/fond-frame" userland/apps/frame/lance.c
  cp "$SORTIE/bin/fond-frame" "$SORTIE/bin/fonds-ecran"
else
  echo "SYSTEME_AVERTISSEMENT BOUCHAUD_FRAME absent : fond calcule par le bureau" >&2
fi
# BOUCHAUD_JOURNAL_RING3_V1 : le Journal aussi (trace lue dans /proc/bouchaud).
musl-gcc -O2 -static-pie -fPIE -I userland/libs/police -o "$SORTIE/bin/journal-gui" \
  userland/apps/journal/journal-gui.c
# Moniteur systeme et Gestionnaire de taches : deux applications ring 3 distinctes,
# qui lisent /proc (userland/libs/mesures).
for app in moniteur/moniteur-gui taches/taches-gui osi/osi-gui usb/usb-gui permissions/permissions-gui \
           energie/energie-gui stockage/stockage-gui connexions/connexions-gui \
           personnalisation/personnalisation-gui; do
  musl-gcc -O2 -static-pie -fPIE -I userland/libs/police -I userland/libs/mesures \
    -o "$SORTIE/bin/$(basename "$app")" "userland/apps/$app.c"
done

# BOUCHAUD_ASSISTANT_V1 : la fenetre toujours, le moteur s'il est construit
# (`userland/apps/assistant/construit.sh`). Le modele (1,3 Go) n'est jamais dans
# l'image : elle n'en porte que l'adresse et l'empreinte.
musl-gcc -O2 -static-pie -fPIE -I userland/libs/police -I userland/libs/mesures \
  -o "$SORTIE/bin/assistant-gui" userland/apps/assistant/assistant-gui.c
mkdir -p "$SORTIE/usr/share/assistant"
cp userland/apps/assistant/{assistant.liste,consigne.txt,fiches.txt} "$SORTIE/usr/share/assistant/"
if [ -n "${BOUCHAUD_ASSISTANT:-}" ] && [ -x "$BOUCHAUD_ASSISTANT/assistant-moteur" ]; then
  cp "$BOUCHAUD_ASSISTANT/assistant-moteur" "$SORTIE/bin/assistant-moteur"
  mkdir -p "$SORTIE/usr/share/licences"
  cp "$BOUCHAUD_ASSISTANT/LICENCE-llama.cpp" "$SORTIE/usr/share/licences/LICENCE-llama.cpp.txt"
else
  echo "SYSTEME_AVERTISSEMENT BOUCHAUD_ASSISTANT absent : Assistant sans moteur" >&2
fi

# BOUCHAUD_VISUELS_WIDGETS_V2 : les widgets du bureau, le code C++ de BouchaudVisuels tel quel.
userland/apps/visuels/construit.sh "$SORTIE/bin/visuels-widgets"
userland/apps/visuels/construit_reglages.sh "$SORTIE/bin/visuels-reglages"
mkdir -p "$SORTIE/usr/share/visuels/polices"
cp assets/visuels/polices/*.ttf "$SORTIE/usr/share/visuels/polices/"
userland/apps/visuels/prepare_icones.sh "$SORTIE/usr/share/visuels/icones"

# BOUCHAUD_SMOOTH_V1 : la barre du bureau, avec les propres vues de Smooth.
tools/release/build_smooth.sh "$SORTIE/bin/smooth" >/dev/null
mkdir -p "$SORTIE/usr/share/smooth/icones"
for i in src/assets/atelier/apps/*-72.png; do
  cp "$i" "$SORTIE/usr/share/smooth/icones/$(basename "$i" -72.png).png"
done

# --- Qualification physique (BOUCHAUD_QUALIFICATION_PHYSIQUE_V1) -----------------------------
# Les sondes utilisateur du partage de CPU et de la pression memoire, et le script qui les enchaine
# avec les commandes wifi / bluetooth : `source /etc/bouchaud/qualification-physique.sh`.
musl-gcc -O2 -static-pie -fPIE -o "$SORTIE/bin/cpu-partage" tools/userland/cpu-partage-probe.c
musl-gcc -O2 -static-pie -fPIE -pthread -o "$SORTIE/bin/pression" tools/userland/pression-memoire-probe.c
cp tools/lab/qualification-physique.sh "$SORTIE/etc/bouchaud/qualification-physique.sh"

# --- DOOM ------------------------------------------------------------------------
# Toujours reconstruit (quelques secondes) : un binaire reste d'un commit
# precedent partait dans l'image sans que rien ne le dise.
tools/doom/build-linux.sh >/dev/null
cp target/doom-bouchaud/doom-bouchaud "$SORTIE/doom"
cp tools/doom/wads/freedoom1.wad "$SORTIE/freedoom1.wad"

# --- Licences des composants tiers ---------------------------------------------------
mkdir -p "$SORTIE/usr/share/licences"
cp THIRD_PARTY_NOTICES.md LICENSE LICENSE-MIT LICENSE-APACHE THIRD_PARTY_LICENSES/*.txt "$SORTIE/usr/share/licences/"

# --- Ladybird ----------------------------------------------------------------------
LADYBIRD=absent
if [ -n "$NATIF" ]; then
  for f in BouchaudBrowserHost WebContent RequestServer ImageDecoder Compositor WebWorker; do
    [ -f "$NATIF/$f" ] || { echo "SYSTEME_REFUSE artefact_ladybird_incomplet $f" >&2; exit 2; }
  done
  [ -d "$NATIF/resources" ] || { echo "SYSTEME_REFUSE artefact_ladybird_sans_resources" >&2; exit 2; }
  mkdir -p "$SORTIE/usr/libexec/ladybird" "$SORTIE/usr/share/ladybird/fontconfig" "$SORTIE/etc/ssl/certs"
  # BOUCHAUD_LADYBIRD_PROVENANCE_V1 : chaque fichier utilise doit avoir
  # l'empreinte que le manifeste de l'artefact annonce -- jamais un binaire
  # pris parce qu'il etait la.
  python3 tools/release/verifie_artefact_ladybird.py "$NATIF" > "$SORTIE/etc/bouchaud/ladybird-provenance" \
    || { echo "SYSTEME_REFUSE artefact_ladybird_provenance" >&2; exit 2; }
  if [ "${BO_LADYBIRD_UNIQUE:-0}" = 1 ]; then
    # BOUCHAUD_SERVICES_UNIQUES_V1 (forme livree) : UN executable multi-appels,
    # strippe, et des liens physiques -- six services et /bo-navigateur sur le
    # meme noeud (tar type 1, projete sur un seul jeu de pages par le noyau).
    # C'est ce qui fait tenir Ladybird dans un slot A/B de 107 Mio.
    [ -f "$NATIF/BouchaudServices" ] || { echo "SYSTEME_REFUSE artefact_sans_BouchaudServices" >&2; exit 2; }
    UNIQUE="$SORTIE/usr/libexec/ladybird/BouchaudServices"
    strip --strip-all -o "$UNIQUE" "$NATIF/BouchaudServices"
    for f in BouchaudBrowserHost WebContent RequestServer ImageDecoder Compositor WebWorker; do
      ln -f "$UNIQUE" "$SORTIE/usr/libexec/ladybird/$f"
    done
    ln -f "$UNIQUE" "$SORTIE/bo-navigateur"
    cp "$NATIF/webcontent-bootstrap" "$SORTIE/usr/libexec/ladybird/webcontent-bootstrap"
    printf 'forme=services-uniques strip=all liens=%s sha256_strippe=%s\n' \
      "$(stat -c %h "$UNIQUE")" "$(sha256sum "$UNIQUE" | cut -c1-64)" >> "$SORTIE/etc/bouchaud/ladybird-provenance"
  else
    for f in BouchaudBrowserHost WebContent RequestServer ImageDecoder Compositor WebWorker WebDriver webcontent-bootstrap; do
      [ -f "$NATIF/$f" ] && cp "$NATIF/$f" "$SORTIE/usr/libexec/ladybird/$f"
    done
    cp "$NATIF/BouchaudBrowserHost" "$SORTIE/bo-navigateur"
    printf 'forme=executables-separes strip=non\n' >> "$SORTIE/etc/bouchaud/ladybird-provenance"
  fi
  # BOUCHAUD_CRANELIFT_STATIQUE_V1 : l'auxiliaire du JIT WebAssembly, au
  # chemin exact que LibWasm cherche et que le noyau autorise.
  if [ -f "$NATIF/cranelift-compiler" ]; then
    # Provenance : installe seulement s'il est ANNONCE et verifie par le
    # manifeste (empreinte controlee ci-dessus) ; present sans annonce = refus.
    grep -q '^fichier=cranelift-compiler ' "$SORTIE/etc/bouchaud/ladybird-provenance" \
      || { echo "SYSTEME_REFUSE cranelift_compiler_hors_manifeste" >&2; exit 2; }
    strip --strip-all -o "$SORTIE/usr/libexec/ladybird/cranelift-compiler" "$NATIF/cranelift-compiler"
    printf 'cranelift_compiler=present sha256=%s\n' \
      "$(sha256sum "$SORTIE/usr/libexec/ladybird/cranelift-compiler" | cut -c1-64)" >> "$SORTIE/etc/bouchaud/ladybird-provenance"
  else
    printf 'cranelift_compiler=absent wasm=interpreteur\n' >> "$SORTIE/etc/bouchaud/ladybird-provenance"
  fi
  cp -a "$NATIF/resources/." "$SORTIE/usr/share/ladybird/"
  cp tools/ladybird/fontconfig/fonts.conf "$SORTIE/usr/share/ladybird/fontconfig/fonts.conf"
  cp tools/ladybird/start.html "$SORTIE/usr/share/ladybird/bouchaud-start.html"
  # Le bundle CA de Ladybird (son TLS a lui, en ring 3) ; celui du noyau est compile.
  if [ -f tools/ladybird/certs/cacert.pem ]; then CA=tools/ladybird/certs/cacert.pem; else CA=/etc/ssl/certs/ca-certificates.crt; fi
  [ "$(stat -c %s "$CA")" -ge 1024 ] || { echo "SYSTEME_REFUSE bundle_ca_anormal" >&2; exit 2; }
  cp "$CA" "$SORTIE/etc/ssl/certs/ca-certificates.crt"
  printf 'Stage 2 FINAL V2 Ladybird\n' > "$SORTIE/etc/bouchaud-stage2-ladybird"
  chmod 755 "$SORTIE/bo-navigateur" "$SORTIE/usr/libexec/ladybird/"*
  LADYBIRD=present
fi
chmod 755 "$SORTIE/bin/"* "$SORTIE/doom"
# Les informations de debogage ne servent pas sur la machine et la partition d'un
# slot a une taille fixe (BO_AB_SLOT_OCTETS). La table des symboles reste.
for f in "$SORTIE/bin/"* "$SORTIE/doom"; do
  if [ "$(head -c4 "$f" | od -An -tx1 | tr -d ' \n')" = 7f454c46 ]; then strip --strip-debug "$f"; fi
done

# --- identite et OTA -----------------------------------------------------------------
printf 'version=%s\ncommit=%s\nsequence=%s\ncanal=%s\nmateriel=x86_64-uefi\n' \
  "$VERSION" "$COMMIT" "$SEQUENCE" "$CANAL" > "$SORTIE/etc/bouchaud/version"
# BOUCHAUD_PAQUETS_V1 : cles de confiance de la bibliotheque (une cle publique
# Ed25519 par ligne, 64 hex). Aucune cle livree par defaut : tant qu'un depot
# n'est pas provisionne, tout paquet est refuse.
printf '# cles publiques de depot (Ed25519, 64 hex par ligne)\n' > "$SORTIE/etc/bouchaud/paquets.cles"
cat > "$SORTIE/etc/bouchaud/ota.conf" <<EOF
# BOUCHAUD_OTA_V1 -- agent de mise a jour (/bin/bo-ota, anneau 3 ; le noyau
# garde l'autorite et le redemarrage : src/kernel/update/ota.rs).
# Canal stable : la derniere release NON prerelease du depot, c'est-a-dire une
# release promue testing -> stable (.github/workflows/release-trigkey.yml).
# Canal lab : le miroir du laboratoire physique, redemarrage consenti.
canal=$CANAL
$(for s in $SOURCE; do printf 'source=%s\n' "$s"; done)
# Telecharger et preparer le slot inactif sans demander.
telechargement=consenti
# stable : JAMAIS de redemarrage sans consentement (bo-update consentir).
redemarrage=$REDEMARRAGE
EOF

# BOUCHAUD_FIRMWARE_WIFI_BT_V1 : firmwares Intel (Wi-Fi AX200, Bluetooth) deposes
# par tools/lab/prepare-firmware-wifi-bt.py -- jamais dans le depot (licence
# Intel « Redistributable » : redistribuables avec leur licence, pas versionnes).
if [ -n "${BO_FIRMWARE_WIFI_BT:-}" ] && [ -d "$BO_FIRMWARE_WIFI_BT/lib/firmware" ]; then
  mkdir -p "$SORTIE/lib"
  cp -r "$BO_FIRMWARE_WIFI_BT/lib/firmware" "$SORTIE/lib/"
  echo "FIRMWARE_WIFI_BT inclus : $(find "$SORTIE/lib/firmware" -type f | wc -l) fichiers"
fi

LIVRABLE=oui; [ "$LADYBIRD" = present ] || LIVRABLE=non
{
  printf 'services=serviced,healthd,updated,logd,ota,graphismed\ncomposited=present\ncalculatrice=present\nnotes=present\ndoom=present\nladybird=%s\n' "$LADYBIRD"
  [ "$CANAL" = stable ] || LIVRABLE=non
  printf 'ota=%s\nlivrable=%s\n' "$CANAL" "$LIVRABLE"
} > "$SORTIE/etc/bouchaud/composants"
echo "SYSTEME_ASSEMBLE version=$VERSION commit=${COMMIT:0:12} sequence=$SEQUENCE ladybird=$LADYBIRD livrable=$LIVRABLE fichiers=$(find "$SORTIE" -type f | wc -l) octets=$(du -sb "$SORTIE" | cut -f1)"
