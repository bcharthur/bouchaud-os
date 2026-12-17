#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/../.."
BOOT=${1:?usage: run_ladybird_browser_host.sh BOOTIMAGE NATIVE_DIR}
OUT=${2:?usage: run_ladybird_browser_host.sh BOOTIMAGE NATIVE_DIR}

# DEUX VARIABLES ADDITIVES, POUR POUVOIR APPELER CE BANC DEUX FOIS.
#
# BOUCHAUD_C57_LA_PREMIERE_POSITION_OU_L_ORIGINE
#
# L'experience d'ordre demande DEUX demarrages QEMU froids sur le MEME
# binaire. Sans suffixe, le second ecraserait les journaux du premier ; sans
# `BO_SMOKE_ORDRE`, les deux chargeraient la meme page.
#
# Les deux sont vides par defaut : le smoke de reference ne change ni de nom
# de fichier, ni d'URL, ni de comportement.
SUFFIXE=${BO_SMOKE_SUFFIXE:-}

# BOUCHAUD_VIRTIO_GPU_2D_V1 -- QUEL ECRAN.
#
# `bga` (defaut) : la carte VGA standard de QEMU, rien ne change. `virtio` :
# `-vga none` + virtio-gpu-pci ; le bureau, donc chaque trame du navigateur
# composee par le gestionnaire de fenetres, est presente par
# TRANSFER_TO_HOST_2D + RESOURCE_FLUSH. Le `screendump` du moniteur (sans
# peripherique nomme) capture alors l'ecran virtio : la mire verifiee plus
# bas y a ete presentee. Scanout 2D seulement, aucune acceleration.
#
# BOUCHAUD_GPU_COMPOSITION_V2 -- `virgl` : `virtio-gpu-gl-pci`, VIRGL ; les
# fenetres (donc le navigateur) sont composees par le GPU de l'hote. Exige un
# serveur X ($DISPLAY, Xvfb en CI) pour la sortie GL de QEMU ; le
# `screendump` de QEMU 8 ne lit pas une ressource GL : la capture est celle de
# l'ecran X (`import`), recadree sur l'ecran de la machine.
AFFICHAGE=${BO_SMOKE_AFFICHAGE:-bga}
AFFICHE=(-display none)
CAPTURE_X=0
SKIA_BACKEND=${BO_SMOKE_SKIA_BACKEND:-cpu}
EXIGE_RENDU_SKIA=${BO_SMOKE_EXIGE_RENDU_SKIA:-0}
ACCEL_QEMU=()
case "${BO_SMOKE_ACCEL:-}" in
    "") ;;
    tcg) ACCEL_QEMU=(-accel tcg) ;;
    kvm)
        if [[ ! -c /dev/kvm || ! -r /dev/kvm || ! -w /dev/kvm ]]; then
            echo 'Le banc KVM exige un périphérique /dev/kvm accessible.' >&2
            exit 2
        fi
        ACCEL_QEMU=(-accel kvm) ;;
    *) echo 'BO_SMOKE_ACCEL doit valoir tcg ou kvm.' >&2; exit 2 ;;
esac
case "$AFFICHAGE" in
    bga) ECRAN=() ;;
    virtio) ECRAN=(-vga none -device virtio-gpu-pci) ;;
    virgl)
        ECRAN=(-vga none -device virtio-gpu-gl-pci)
        AFFICHE=(-display sdl,gl=on)
        CAPTURE_X=1 ;;
    venus)
        ECRAN=(-vga none -device virtio-gpu-gl-pci,venus=on,blob=on,hostmem=512M)
        AFFICHE=(-display sdl,gl=on)
        CAPTURE_X=1
        VENUS_SYSROOT=${BO_SMOKE_VENUS_SYSROOT:?Le smoke Venus exige un rootfs ICD Mesa}
        for entree in lib/libvulkan.so.1 lib/libvulkan_virtio.so lib64/ld-linux-x86-64.so.2 venus.json; do
            [ -f "$VENUS_SYSROOT/$entree" ] || { echo "Rootfs Venus incomplet : $entree" >&2; exit 2; }
        done
        case "$SKIA_BACKEND" in cpu|vulkan) ;; *) echo "Backend Skia inconnu" >&2; exit 2 ;; esac ;;
    *) echo "BO_SMOKE_AFFICHAGE inconnu : $AFFICHAGE (bga, virtio, virgl ou venus)" >&2; exit 2 ;;
esac
# Explicit host Vulkan profiles qualify only the selected host ICD. The
# guest receives its own Mesa Venus ICD in the autorun below.
VENUS_HOST_PROFILE=${BO_SMOKE_VENUS_HOST_PROFILE:-}
if [[ -n "$VENUS_HOST_PROFILE" ]]; then
    if [[ "$AFFICHAGE" != venus ]]; then
        echo 'BO_SMOKE_VENUS_HOST_PROFILE exige BO_SMOKE_AFFICHAGE=venus.' >&2
        exit 2
    fi
    case "$VENUS_HOST_PROFILE" in
        hardware|lavapipe) ;;
        *) echo 'Profil Vulkan hôte attendu : hardware ou lavapipe.' >&2; exit 2 ;;
    esac
    icd=${BO_SMOKE_VENUS_HOST_ICD:?Indiquer le manifeste ICD Vulkan hôte}
    [[ -f "$icd" ]] || { echo "ICD Vulkan introuvable : $icd" >&2; exit 2; }
    command -v vulkaninfo >/dev/null || { echo 'vulkaninfo requis pour qualifier le renderer.' >&2; exit 2; }
    properties=$(qemu-system-x86_64 -device virtio-gpu-gl-pci,help 2>&1)
    for property in venus blob hostmem; do
        if ! grep -qE "^[[:space:]]+$property=" <<<"$properties"; then
            echo "QEMU ne fournit pas la propriété $property du transport Venus." >&2
            exit 2
        fi
    done
    unset VK_ICD_FILENAMES VK_ADD_DRIVER_FILES VK_LOADER_DRIVERS_SELECT VK_LOADER_DRIVERS_DISABLE
    if [[ "$VENUS_HOST_PROFILE" = hardware ]]; then
        unset LIBGL_ALWAYS_SOFTWARE
    fi
    export VK_DRIVER_FILES="$(realpath -e "$icd")"
    summary=$(LC_ALL=C vulkaninfo --summary)
    echo "$summary"
    mapfile -t devices < <(sed -nE 's/^[[:space:]]*deviceType[[:space:]]*=[[:space:]]*([A-Z_]+).*/\1/p' <<<"$summary")
    mapfile -t names < <(sed -nE 's/^[[:space:]]*deviceName[[:space:]]*=[[:space:]]*(.+)/\1/p' <<<"$summary")
    if [[ ${#devices[@]} != 1 || ${#names[@]} != 1 ]]; then
        echo 'Le profil Venus exige un seul périphérique Vulkan hôte visible.' >&2
        exit 2
    fi
    case "$VENUS_HOST_PROFILE:${devices[0]}" in
        hardware:PHYSICAL_DEVICE_TYPE_DISCRETE_GPU|hardware:PHYSICAL_DEVICE_TYPE_INTEGRATED_GPU) ;;
        lavapipe:PHYSICAL_DEVICE_TYPE_CPU)
            [[ ${names[0],,} =~ llvmpipe|lavapipe ]] || {
                echo "Le périphérique logiciel choisi n’est pas Lavapipe : ${names[0]}" >&2; exit 2;
            } ;;
        *) echo "Renderer incompatible avec $VENUS_HOST_PROFILE : ${names[0]} (${devices[0]})" >&2; exit 2 ;;
    esac
    echo "LADYBIRD_VENUS_HOST profile=$VENUS_HOST_PROFILE device=${names[0]}"
fi
if [ "$CAPTURE_X" = 1 ] && [ -z "${DISPLAY:-}" ]; then
    echo "Ce mode graphique exige DISPLAY (Xvfb)" >&2
    exit 2
fi
if [ "$AFFICHAGE" != venus ] && [ "$SKIA_BACKEND" != cpu ]; then
    echo "BO_SMOKE_SKIA_BACKEND=vulkan exige BO_SMOKE_AFFICHAGE=venus" >&2
    exit 2
fi

# BOUCHAUD_BANC_PREREQUIS_V1 -- UN OUTIL DE BANC ABSENT N'EST PAS UN MAILLON
# PRODUIT ROUGE.
#
# Nightly 38378134772 (et 38231350694, 38127619243) : le job n'installait ni
# `socat` ni `nc`. Sans `socat`, le moniteur QEMU est injoignable : aucune
# molette n'etait envoyee, en silence, et le verdict accusait le premier
# maillon du produit (`defilement maillon=wm_vers_navigateur`, WM `souris=0`).
# Sans `nc`, le second site (guestfwd) n'existe pas. Le banc refuse donc de
# demarrer sans eux, et le dit -- avant de consommer un demarrage QEMU.
for outil in socat nc; do
  if ! command -v "$outil" >/dev/null 2>&1; then
    echo "banc incomplet : '$outil' absent (moniteur QEMU / second site) -- installer socat et netcat-openbsd" >&2
    echo "LADYBIRD_FUNCTIONAL_SMOKE fail raison=banc_prerequis manque=$outil"
    exit 1
  fi
done

for f in BouchaudBrowserHost WebContent RequestServer ImageDecoder WebWorker Compositor WebDriver cranelift-compiler; do
  if [ "$f" = cranelift-compiler ] && [ ! -f "$OUT/$f" ]; then continue; fi  # BOUCHAUD_CRANELIFT_STATIQUE_V1 : absent des artefacts anterieurs
  test -f "$OUT/$f"
  file "$OUT/$f"
  # BOUCHAUD_PIPEFAIL_SANS_SIGPIPE_V1 : `! a | b` ne declenche jamais `set -e`
  # (bash l'exclut) -- la verification etait inerte. Lue d'un fichier, sans tube.
  readelf -l "$OUT/$f" > "/tmp/entetes-$f.txt"
  if grep -q INTERP "/tmp/entetes-$f.txt"; then
      if [ "$AFFICHAGE" != venus ]; then echo "$f : binaire dynamique (INTERP)" >&2; exit 1; fi
  elif [ "$AFFICHAGE" = venus ]; then
      echo "$f : binaire du profil statique dans la campagne Skia" >&2
      exit 1
  fi
  if [ "$AFFICHAGE" = venus ]; then
      dependances=$(readelf -dW "$OUT/$f" | sed -n 's/.*(NEEDED).*\[\([^]]*\)\].*/\1/p')
      while IFS= read -r bibliotheque; do
          [ -z "$bibliotheque" ] && continue
          if [ ! -f "$VENUS_SYSROOT/lib/$bibliotheque" ] && [ ! -f "$VENUS_SYSROOT/lib64/$bibliotheque" ]; then
              echo "Rootfs Venus incomplet pour $f : $bibliotheque" >&2
              exit 2
          fi
      done <<< "$dependances"
  fi
done

rm -rf scenario-browser-host ladybird-browser-host${SUFFIXE}.img \
       serie-browser-host${SUFFIXE}.log fixture-browser-host${SUFFIXE}.log
python3 tools/health/browser_host_fixture.py > fixture-browser-host${SUFFIXE}.log 2>&1 &
FIXTURE=$!
trap 'kill "$FIXTURE" 2>/dev/null || true' EXIT
sleep 1
kill -0 "$FIXTURE"

SCENARIO=scenario-browser-host
mkdir -p "$SCENARIO/usr/libexec/ladybird" "$SCENARIO/usr/share/ladybird" "$SCENARIO/etc/ssl/certs"
for f in BouchaudBrowserHost WebContent RequestServer ImageDecoder WebWorker Compositor WebDriver; do
  cp "$OUT/$f" "$SCENARIO/usr/libexec/ladybird/$f"
  chmod 755 "$SCENARIO/usr/libexec/ladybird/$f"
done
cp "$OUT/BouchaudBrowserHost" "$SCENARIO/bo-navigateur"
chmod 755 "$SCENARIO/bo-navigateur"
# BOUCHAUD_SERVICES_UNIQUES_V1 : `BO_SMOKE_SERVICES_UNIQUES=1` livre les
# services et `/bo-navigateur` comme liens physiques vers UN executable
# multi-appels (`BouchaudServices`, meme artefact) : l'archive les porte en
# entrees tar de type 1, le noyau les projette sur le meme noeud canonique.
# Vide par defaut : livraison d'avant, octet pour octet.
if [ "${BO_SMOKE_SERVICES_UNIQUES:-0}" = 1 ]; then
  [ -x "$OUT/BouchaudServices" ] || { echo "BO_SMOKE_SERVICES_UNIQUES=1 sans $OUT/BouchaudServices" >&2; exit 2; }
  UNIQUE="$SCENARIO/usr/libexec/ladybird/BouchaudServices"
  cp "$OUT/BouchaudServices" "$UNIQUE"
  chmod 755 "$UNIQUE"
  for f in BouchaudBrowserHost WebContent RequestServer ImageDecoder WebWorker Compositor; do
    ln -f "$UNIQUE" "$SCENARIO/usr/libexec/ladybird/$f"
  done
  ln -f "$UNIQUE" "$SCENARIO/bo-navigateur"
  echo "BO_SMOKE_SERVICES_UNIQUES liens=$(stat -c %h "$UNIQUE") octets=$(stat -c %s "$UNIQUE")"
fi
if [ -d "$OUT/resources" ]; then
  cp -a "$OUT/resources/." "$SCENARIO/usr/share/ladybird/"
fi
cp /etc/ssl/certs/ca-certificates.crt "$SCENARIO/etc/ssl/certs/ca-certificates.crt"
if [ "$AFFICHAGE" = venus ]; then
  mkdir -p "$SCENARIO/usr/share/vulkan/icd.d"
  cp -Lr "$VENUS_SYSROOT/lib" "$VENUS_SYSROOT/lib64" "$SCENARIO/"
  cp "$VENUS_SYSROOT/venus.json" "$SCENARIO/usr/share/vulkan/icd.d/bouchaud_venus.json"
fi

# LA DUREE DE VIE DE LA VM, RENDUE A L'HOTE -- POUR LE DIAGNOSTIC SEULEMENT.
#
# BOUCHAUD_C63_LE_RUNNER_PEUT_POSSEDER_LA_DUREE_DE_VIE
#
# Le noyau cherche ce fichier avant d'eteindre sur fin d'autorun. Vide par
# defaut : le smoke de reference garde exactement son comportement.
if [ "${BO_SMOKE_KEEP_GUEST_ALIVE:-0}" = "1" ]; then
    : > "$SCENARIO/garde-vm-vivante"
    echo "BO_SMOKE_GARDE_VM active=1"
fi
# L'URL EST CONSTRUITE SUR L'HOTE, PAS DANS L'INVITE.
#
# BOUCHAUD_C58_UN_HEREDOC_PROTEGE_N_EXPANSE_RIEN
#
# La premiere version ecrivait, DANS le heredoc a delimiteur protege :
#
#     export BOUCHAUD_M9_URL='...html${BO_SMOKE_ORDRE:+?ordre=$BO_SMOKE_ORDRE}'
#
# Deux erreurs superposees. Le delimiteur `<<'AUTORUN'` interdit toute
# expansion : la chaine partait telle quelle dans l'invite. Et les quotes
# simples auraient de toute facon empeche l'expansion cote hote.
#
# Resultat au run 35900151523 : les DEUX bras ont charge la page sans
# parametre, donc tous les deux en `ordre=blob`, et l'analyseur n'a vu qu'un
# seul bras. Le banc ne testait pas ce qu'il croyait tester.
#
# L'URL est donc assemblee ici, ou les variables existent, puis injectee
# COMME VALEUR dans le script de l'invite.
URL_PAGE='http://10.0.2.2:18082/browser-host.html'
if [ -n "${BO_SMOKE_ORDRE:-}" ]; then
    URL_PAGE="${URL_PAGE}?ordre=${BO_SMOKE_ORDRE}"
fi
# Publiee : un banc doit pouvoir prouver la configuration qu'il pense tester.
echo "BO_SMOKE_URL ordre=${BO_SMOKE_ORDRE:-defaut} url=$URL_PAGE"

# BOUCHAUD_PROFIL_RIP_V1 : `BO_SMOKE_PROFIL_RIP=on|off` fixe le profil RIP du
# noyau des l'autorun (A/B de son cout, et de son role dans une panne).
# Absent : rien n'est ecrit, le smoke de reference garde son autorun.
LIGNE_PROFIL=""
case "${BO_SMOKE_PROFIL_RIP:-}" in
  on|off) LIGNE_PROFIL="profil-rip ${BO_SMOKE_PROFIL_RIP}" ;;
  "") ;;
  *) echo "BO_SMOKE_PROFIL_RIP=${BO_SMOKE_PROFIL_RIP} : on ou off" >&2; exit 2 ;;
esac
echo "BO_SMOKE_PROFIL_RIP valeur=${BO_SMOKE_PROFIL_RIP:-defaut}"

# BOUCHAUD_GUI_SURFACE_DEUX_TAMPONS_V1 (P10+.3d) : `BO_SMOKE_SURFACE=double`
# fait offrir deux tampons au navigateur (`gui-surface double` avant
# `desktop`). Le smoke exige alors que le contrat soit RETENU des deux cotes
# et que le chrome recoive des liberations. Absent : rien n'est ecrit.
LIGNE_SURFACE=""
case "${BO_SMOKE_SURFACE:-}" in
  simple|double) LIGNE_SURFACE="gui-surface ${BO_SMOKE_SURFACE}" ;;
  "") ;;
  *) echo "BO_SMOKE_SURFACE=${BO_SMOKE_SURFACE} : simple ou double" >&2; exit 2 ;;
esac
echo "BO_SMOKE_SURFACE valeur=${BO_SMOKE_SURFACE:-defaut}"

# BOUCHAUD_LADYBIRD_BENCH_V1 : `BO_SMOKE_GPU_COMPOSITION=on|off` (avec
# `BO_SMOKE_AFFICHAGE=virgl`) fixe le compositeur GPU des l'autorun : A/B du
# navigateur reel, meme peripherique, meme page. Absent : rien n'est ecrit.
LIGNE_GPU=""
case "${BO_SMOKE_GPU_COMPOSITION:-}" in
  on|off) LIGNE_GPU="gpu-composition ${BO_SMOKE_GPU_COMPOSITION}" ;;
  "") ;;
  *) echo "BO_SMOKE_GPU_COMPOSITION=${BO_SMOKE_GPU_COMPOSITION} : on ou off" >&2; exit 2 ;;
esac
echo "BO_SMOKE_GPU_COMPOSITION valeur=${BO_SMOKE_GPU_COMPOSITION:-defaut}"

cat > "$SCENARIO/autorun" <<AUTORUN
uname
df
ifconfig
echo "=== Bouchaud BrowserHost interactif ==="
export BO_AUTOSTART_BROWSER=1
export BOUCHAUD_M9=1
export BOUCHAUD_BROWSER_HOST=1
export BOUCHAUD_M11=1
export BOUCHAUD_TIME_ZONE=Europe/Paris
export BOUCHAUD_M9_URL='$URL_PAGE'
# BOUCHAUD_COMPOSITOR_LIEN_V1 : la page B (P9) rejoue la coupure du lien
# Compositor <-> WebContent. Sans cette variable, UI/Bouchaud ignore le titre.
export BOUCHAUD_LB_BANC_COUPE_LIEN=1
echo "AUTORUN_DESKTOP_ENTER"
desktop
echo "AUTORUN_DESKTOP_RETURN statut=\$?"
AUTORUN
if [ "$AFFICHAGE" = venus ]; then
  sed -i "1i export LD_LIBRARY_PATH=/lib\nexport VK_DRIVER_FILES=/usr/share/vulkan/icd.d/bouchaud_venus.json\nexport BOUCHAUD_SKIA_BACKEND=$SKIA_BACKEND" "$SCENARIO/autorun"
  if [ "$SKIA_BACKEND" = vulkan ] && [ -n "$VENUS_HOST_PROFILE" ]; then
    sed -i '1i export VK_LOADER_DEBUG=driver' "$SCENARIO/autorun"
  fi
  if [ "$SKIA_BACKEND" = vulkan ] && [ "${BO_SMOKE_SKIA_PARTIAL_READBACK:-0}" = 1 ]; then
    sed -i '1i export BOUCHAUD_SKIA_PARTIAL_READBACK=1' "$SCENARIO/autorun"
  fi
  if [ "$SKIA_BACKEND" = vulkan ] && [ "${BO_SMOKE_SKIA_READBACK_TRACE:-0}" = 1 ]; then
    sed -i '1i export BOUCHAUD_SKIA_READBACK_TRACE=1' "$SCENARIO/autorun"
  fi
fi
# BOUCHAUD_BANC_SERIE_LENTE_V1 : `BO_SMOKE_SERIE_LENTE_NS=N` fait couter N ns
# de plus a chaque octet COM1 (commande `serie-lente`) : reproduit sous TCG la
# sortie de VM par octet de WHPX/KVM. Vide par defaut : rien ne change.
if [ -n "${BO_SMOKE_SERIE_LENTE_NS:-}" ]; then
  sed -i "1i serie-lente ${BO_SMOKE_SERIE_LENTE_NS}" "$SCENARIO/autorun"
fi
if [ -n "$LIGNE_PROFIL" ]; then
  sed -i "1i $LIGNE_PROFIL" "$SCENARIO/autorun"
fi
if [ -n "$LIGNE_SURFACE" ]; then
  sed -i "1i $LIGNE_SURFACE" "$SCENARIO/autorun"
fi
if [ -n "$LIGNE_GPU" ]; then
  sed -i "1i $LIGNE_GPU" "$SCENARIO/autorun"
fi
(cd tools/userland && IMAGE="$PWD/../../ladybird-browser-host${SUFFIXE}.img" ./mkdisk.sh "$PWD/../../$SCENARIO")

LOG=serie-browser-host${SUFFIXE}.log
: > "$LOG"
# Panique noyau : son contexte en DERNIER (tools/ci/extrait_panique.sh) --
# le journal complet imprime plus haut depasse ce que l'API rend.
trap 'kill "$FIXTURE" 2>/dev/null || true; tools/ci/extrait_panique.sh "$LOG" "$OUT"' EXIT

# LE MONITEUR QEMU, POUR REGARDER L'ECRAN.
#
# BOUCHAUD_C29_SURFACE_PRESENTEE
#
# Le banc de page lit ses pixels dans un canvas : cela prouve que le
# decodeur rend les bons octets, pas qu'ils arrivent a l'ecran. Le defaut
# observe sur la machine physique est justement une image qui se decode et
# reste BLANCHE dans la frame presentee.
#
# Aucune interface de page ne permet de relire la surface composee. On
# regarde donc l'ecran de la machine, par `screendump`.
MONITEUR=$PWD/moniteur-browser-host${SUFFIXE}.sock
CAPTURE=$PWD/surface-browser-host${SUFFIXE}.ppm
rm -f "$MONITEUR" "$CAPTURE"

# Les jalons du navigateur, dans l'ordre ou il les franchit.
#
# UNE seule liste. Elle servait deux fois -- trois markers cables dans la
# condition d'arret, dix dans la verification finale -- et les deux ne
# pouvaient pas etre lues ensemble. Elle sert maintenant aussi a DATER
# l'avancee, ce qui est le seul moyen de distinguer un invite lent d'un
# invite bloque.
JALONS=(
  '[ladybird-bouchaud] BROWSER_HOST_START'
  '[ladybird-bouchaud] BROWSER_HOST_INITIALIZED'
  '[ladybird-bouchaud] M11_GUI_HANDSHAKE_OK'
  # BOUCHAUD_UI_V1 : le navigateur (UI/Bouchaud) tient la fenetre ; WebContent
  # n'a ni chrome ni canal GUI, et chaque service verifie son confinement.
  'BOUCHAUD_UI_CHROME_OWNER browser'
  'BOUCHAUD_UI_WEBCONTENT_CHROME 0'
  'BOUCHAUD_UI_V1_READY'
  '[LB:SANDBOX] service=WebContent role=rendu'
  # BOUCHAUD_PROFIL_XDG_V1 : base SQL et cache HTTP actifs, profil sous
  # /persist (le smoke n'exporte pas BOUCHAUD_LADYBIRD_EPHEMERAL).
  '[LB:PROFILE] config=/persist/ladybird/config/Ladybird/Profiles/default'
  '[LB:CACHE] disque=oui'
  '[LB:NAV] onglet=1 document_charge'
  'BOUCHAUD_UI_FIRST_FRAME onglet=1'
  # P3 : le premier releve de presentation (degat du Compositor, pixels
  # copies, trames partielles/completes) -- emis a la 16e trame.
  '[LB:PERF] trames=16 '
  'HOST_CANVAS OK'
  'HOST_IMAGE OK 1x1'
  'HOST_IFRAME OK'
  # LES DEUX BANCS QUI VERIFIENT UN COMPORTEMENT, ET NON UNE CAPACITE.
  #
  # `HOST_IMAGE OK 1x1` ci-dessus prouve qu'un PNG d'un pixel se decode. Ce
  # n'est pas « les images fonctionnent » : le defaut observe sur la machine
  # physique est une image qui arrive en HTTP 200, que l'ImageDecoder traite,
  # et qui reste BLANCHE. Il faut relire les PIXELS pour le voir, sur les
  # quatre codecs, et c'est ce que `HOST_IMAGES_OK` affirme.
  #
  # `HOST_CANVAS OK` prouve qu'un peu de JS tourne. `HOST_JS_OK` exige que
  # dix-sept comportements soient reellement EXECUTES -- boucle d'evenements,
  # micro-taches, minuteries, fetch, DOM, cadres.
  'HOST_IMAGES_OK codecs=11/11 fond=1 echelle=1 reutilise=1'
  'HOST_JS_OK'
  # LES TROIS VERDICTS DE WORKER SONT SEPARES, ET LE GLOBAL EST UNE
  # CONJONCTION.
  #
  # `HOST_WORKER OK pong` etait satisfait par `http || blob`. La CI est donc
  # passee au vert avec le chargement de script par le RESEAU casse :
  #
  #     HOST_WORKER_BLOB OK pong
  #     HOST_WORKER_HTTP FAIL
  #     HOST_WORKER      OK pong      <- faux vert
  #
  # Un jalon qui peut etre vert alors qu'une moitie de la fonction ne marche
  # pas ne mesure pas cette fonction.
  #
  # BOUCHAUD_C30_CAPACITE_ET_PERFORMANCE : la CI exige la CAPACITE. La
  # performance a ses propres lignes (`_PERF`), lues par le rapport mais pas
  # par les jalons -- un budget de performance ne doit pas eteindre une
  # capacite qui marche, sans quoi « le worker est casse » et « le worker est
  # lent » deviennent le meme echec.
  'HOST_WORKER_HTTP_FUNCTIONAL OK'
  'HOST_WORKER_BLOB_FUNCTIONAL OK'
  'HOST_WORKER_FUNCTIONAL_GLOBAL OK pong'
  # LA MIRE N'EST PAS UN JALON SERIE, ET L'Y METTRE LA RENDAIT INATTEIGNABLE.
  #
  # `HOST_SURFACE_VERDICT` est ecrit par CE script, sur sa propre sortie, apres
  # le `screendump`. Les jalons, eux, sont cherches par `grep` dans
  # `serie-browser-host.log`. La ligne n'y a jamais figure et n'y figurera
  # jamais : le jalon comptait donc comme manquant a CHAQUE run -- un faux
  # rouge permanent, qui plus est sur le point que ce chantier devait fermer.
  #
  # Le verdict de surface est teste directement, plus bas, sur `MIRE_VERDICT`.
  'HOST_SMOKE_OK canvas=1 worker=1 image=1 frame=1'
)
# Ce qui suffit a conclure : le verdict de la page, plus les deux jalons cote
# Ladybird que le JavaScript n'implique pas.
#
# BOUCHAUD_SMOKE_VERDICT_RENDU_V1 : on attendait la ligne de SUCCES. Une page
# qui echoue ecrit `HOST_SMOKE_FAIL`, une reponse tout aussi definitive -- mais
# la boucle continuait de guetter une ligne qui ne viendrait jamais. Sur le run
# 33901806167 la page avait conclu a T+236 s ; le script a tourne jusqu'a
# 901 s, soit onze minutes a attendre une reponse deja donnee.
#
# La conclusion, c'est le PREFIXE. Ce que la page a repondu se lit ensuite dans
# le rapport, ou les jalons manquants deviennent alors de vrais echecs et non
# un manque de temps. Le prefixe `HOST_SMOKE_` vit desormais dans
# tools/ci/smoke_terminal.py, avec la regle de sortie entiere.
DOCUMENT='[LB:NAV] onglet=1 document_charge'
TRAME='BOUCHAUD_UI_FIRST_FRAME onglet=1'

# BOUCHAUD_SMOKE_BUDGET_MESURE_V1
#
# Le plafond valait 300 s. Sur le run 33681042470, l'invite a mis 124,7 s
# pour atteindre HOST_CANVAS OK -- soit 42 % du budget consomme avant le
# premier des quatre sous-tests. Les trois suivants demandent, entre autres,
# de LANCER UN PROCESSUS de plus : WebWorker est un binaire Ladybird complet,
# et il est arrive a 7 fils et 48 Mio residents avant que le delai ne tombe.
# Le test ne mesurait donc pas si le navigateur fonctionne, mais s'il tient
# dans une enveloppe que personne n'avait rapportee a son cout reel.
#
# Le plafond est desormais large et ce n'est PAS lui qui decide : c'est le
# silence. Un invite qui progresse a le temps qu'il lui faut ; un invite
# bloque echoue vite, et le rapport dit ou. Le job dispose de 35 minutes et
# la construction du noyau en consomme deux.
PLAFOND=${BO_SMOKE_PLAFOND_S:-900}
# Secondes d'attente d'une trame composee APRES l'insertion de la mire.
TRAME_ATTENTE_MAX=${BO_SMOKE_TRAME_S:-45}
# Le verdict de performance echoue-t-il le script ? Faux par defaut : il a
# son propre travail de CI, et une machine lente n'est pas une machine
# cassee. Dans ce travail-la il vaut 1, et il bloque.
PERF_BLOQUANT=${BO_SMOKE_PERF_BLOQUANT:-0}
SILENCE_MAX=${BO_SMOKE_SILENCE_S:-120}

# `-smp 4` : tous les autres lanceurs de CI en donnent quatre, et `run.ps1`
# aussi. Celui-ci etait le seul a n'en donner aucun, donc un. Le journal du
# run 33681042470 le montre sans ambiguite -- `load=[97]` a une seule case,
# `[SMP-PF] c1=0 c2=0 c3=0` -- : le navigateur saturait un coeur pendant que
# trois autres n'existaient pas. Un test qui fait tourner le produit dans une
# configuration que personne n'expedie ne mesure pas le produit.
# BOUCHAUD_BANC_PERF_V2 : `BO_SMOKE_QEMU_ARGS` ajoute des arguments QEMU
# (p. ex. un second moniteur pour l'echantillonneur hote
# tools/perf/echantillonneur_qemu.py). Vide par defaut : rien ne change.
read -r -a QEMU_EXTRA <<< "${BO_SMOKE_QEMU_ARGS:-}"
# BOUCHAUD_BANC_SMP_V1 : `BO_SMOKE_SMP=1` reproduit la configuration WHPX a
# un vCPU (banc Windows). Defaut 4 : rien ne change.
SMP=${BO_SMOKE_SMP:-4}
case "$SMP" in 1|2|4) ;; *) echo "BO_SMOKE_SMP=$SMP : 1, 2 ou 4" >&2; exit 2 ;; esac
qemu-system-x86_64 "${ACCEL_QEMU[@]}" ${QEMU_EXTRA[@]+"${QEMU_EXTRA[@]}"} \
  -drive format=raw,file="$BOOT" \
  -drive format=raw,file=ladybird-browser-host${SUFFIXE}.img \
  -m 8192 -smp "$SMP" -cpu max "${AFFICHE[@]}" -no-reboot \
  -netdev "user,id=net0,guestfwd=tcp:10.0.2.100:18082-cmd:nc 127.0.0.1 18082" -device e1000,netdev=net0 \
  -audiodev none,id=muet -device AC97,audiodev=muet \
  ${ECRAN[@]+"${ECRAN[@]}"} \
  -monitor "unix:$MONITEUR,server,nowait" \
  -serial file:"$LOG" &
PID=$!

# ============================================================================
# BOUCHAUD_C41_CAPTURE_VIVANTE -- la preuve se prend pendant que QEMU vit
# ============================================================================
#
# Le run #347 a pose sa mire vers 211 s et QEMU a vecu jusqu'a 342 s. Cent
# trente secondes pendant lesquelles la capture etait possible -- et le banc ne
# la tentait qu'APRES sa boucle, donc apres la mort de la machine. Le verdict
# rendu etait `moniteur_muet` : une panne du banc presentee comme une panne du
# produit.
#
# La decision « est-ce le moment ? » vit dans `surface_declencheur.py`, ou elle
# est mise en echec sur des journaux synthetiques -- notamment celui ou la mire
# est posee, deux trames suivent, puis la machine meurt.

maintenant_ms() { date +%s%3N; }

MIRE_VERDICT=en_attente
MIRE_CLASSE=""
# BOUCHAUD_SURFACE_POIGNEE_DE_MAIN_V1 : une ligne par tentative,
# « seq resultat », relue par surface_declencheur.py a chaque tour.
TENTATIVES=$PWD/surface-tentatives${SUFFIXE}.txt
rm -f "$TENTATIVES" "$PWD"/surface-browser-host"${SUFFIXE}"-t*.ppm

# Prend UNE capture pour la trame que surface_declencheur.py a certifiee, et
# en garde la preuve : fichier propre a la tentative, seq, date de la trame,
# pompe du bureau, comptes de pixels. La premiere est aussi copiee sous le nom
# historique `$CAPTURE`, que le workflow publie.
capture_mire() {
    local seq=$1 t_trame=$2 pompe=$3 n=$4
    local fichier="$PWD/surface-browser-host${SUFFIXE}-t${n}.ppm"
    local t_capture_ms resultat
    t_capture_ms=$(maintenant_ms)

    if [ "$CAPTURE_X" = 1 ]; then
        # Ecran X -> PPM de l'ecran de la machine (zone non noire).
        if import -window root "$fichier.png" 2>/dev/null \
            && python3 -c 'import sys; from PIL import Image; i=Image.open(sys.argv[1]).convert("RGB"); b=i.getbbox(); (i.crop(b) if b else i).save(sys.argv[2])' "$fichier.png" "$fichier"; then
            :
        fi
    fi
    if [ "$CAPTURE_X" = 0 ] && ! echo "screendump $fichier" | socat - "unix-connect:$MONITEUR" >/dev/null 2>&1; then
        resultat=moniteur_muet
    elif [ "$CAPTURE_X" = 1 ] && [ ! -s "$fichier" ]; then
        resultat=capture_vide
    else
        # `screendump` rend la main avant que le fichier soit entierement
        # ecrit. On attend que sa TAILLE CESSE DE BOUGER, ce qui est une
        # observation ; un sommeil fixe est un pari.
        local taille taille_precedente=-1
        for _ in $(seq 1 15); do
            taille=$(wc -c < "$fichier" 2>/dev/null || echo 0)
            if [ "$taille" -gt 0 ] && [ "$taille" -eq "$taille_precedente" ]; then
                break
            fi
            taille_precedente=$taille
            sleep 1
        done
        if [ ! -s "$fichier" ]; then
            resultat=capture_vide
        elif python3 tools/ci/analyse-surface-mire.py "$fichier"; then
            resultat=ok
        else
            resultat=absente
        fi
        [ "$n" = 1 ] && cp -f "$fichier" "$CAPTURE" 2>/dev/null || true
    fi
    echo "$seq $resultat" >> "$TENTATIVES"
    echo "HOST_SURFACE_CAPTURE tentative=$n seq=$seq t_trame=$t_trame pompe=$pompe t=$t_capture_ms etat=$resultat"
}

declare -A VU=()
DEBUT=$SECONDS
taille_vue=0
derniere_avancee=$SECONDS
verdict=inconnu

echo "== avancee de l'invite (plafond ${PLAFOND}s, silence max ${SILENCE_MAX}s) =="
while kill -0 "$PID" 2>/dev/null; do
  for jalon in "${JALONS[@]}"; do
    if [ -z "${VU[$jalon]:-}" ] && grep -aFq "$jalon" "$LOG"; then
      VU[$jalon]=$((SECONDS - DEBUT))
      printf '  T+%-4ss %s\n' "${VU[$jalon]}" "$jalon"
    fi
  done

  # LA CAPTURE, PENDANT QUE LA MACHINE VIT -- ET SEULEMENT QUAND ELLE EST PROUVEE.
  #
  # surface_declencheur.py lit le journal et les tentatives, et rend une
  # action. `capturer` n'arrive que pour une trame lancee apres l'ancre de
  # PEINTURE et deja composee par le bureau ; `conclure` fige le verdict. Une
  # preuve acquise ne peut plus etre effacee : seul `en_attente` est revise.
  if [ "$MIRE_VERDICT" = "en_attente" ] && command -v socat >/dev/null 2>&1; then
    ETAT_MIRE=$(python3 tools/ci/surface_declencheur.py "$LOG" "$TENTATIVES" 2>/dev/null || true)
    if [ -n "$ETAT_MIRE" ]; then
      eval "$ETAT_MIRE"
      if [ "$surf_seq_ancre" != "-1" ] && [ -z "${ANCRE_ANNONCEE:-}" ]; then
        ANCRE_ANNONCEE=1
        echo "HOST_SURFACE_ANCRE seq_ancre=$surf_seq_ancre voulue=$surf_voulue decodees=$surf_decodees t=$(maintenant_ms)"
      fi
      if [ "$surf_action" = "capturer" ]; then
        capture_mire "$surf_seq" "$surf_t_trame" "$surf_pompe" "$surf_tentative"
      elif [ "$surf_action" = "conclure" ]; then
        MIRE_CLASSE=$surf_verdict
        case "$surf_verdict" in
          ok|latence_publication*) MIRE_VERDICT=ok ;;
          *) MIRE_VERDICT=$surf_verdict ;;
        esac
      fi
    fi
  fi

  # LA SORTIE DE BOUCLE N'A LIEU QUE SUR UN VERDICT TERMINAL.
  #
  # BOUCHAUD_C62_ATTENDRE_UN_VERDICT_PAS_UNE_FIN_D_AUTORUN,
  # BOUCHAUD_SMOKE_TERMINAL_V1
  #
  # La regle vit dans tools/ci/smoke_terminal.py, ou elle est mise en echec
  # sur un journal livre par morceaux. `HOST_WORKER_AB_COMPLETE` n'est plus
  # terminal : au #382 la boucle sortait dessus et tuait la VM avant que les
  # verdicts FUNCTIONAL/GLOBAL/SMOKE, ecrits APRES, n'aient atteint la
  # console. Et aucune sortie avant que la poignee de main de surface n'ait
  # conclu.
  surface_conclue=0
  if [ "$MIRE_VERDICT" != "en_attente" ] || ! command -v socat >/dev/null 2>&1; then
    surface_conclue=1
  fi
  sortie=$(python3 tools/ci/smoke_terminal.py "$LOG" "${BO_SMOKE_ATTEND_AB:-0}" \
    "$([ -n "${VU[$DOCUMENT]:-}" ] && echo 1 || echo 0)" \
    "$([ -n "${VU[$TRAME]:-}" ] && echo 1 || echo 0)" "$surface_conclue" 2>/dev/null || true)
  if [ -n "$sortie" ]; then
    verdict=$sortie
    break
  fi

  # Le noyau emet ses releves periodiques tant qu'il vit : un journal qui
  # cesse de grossir n'est pas un navigateur lent, c'est une machine morte.
  taille=$(wc -c < "$LOG")
  if [ "$taille" -ne "$taille_vue" ]; then
    taille_vue=$taille
    derniere_avancee=$SECONDS
  elif (( SECONDS - derniere_avancee >= SILENCE_MAX )); then
    verdict=muet
    break
  fi

  # LE NAVIGATEUR EST MORT : rien ne viendra plus.
  #
  # BOUCHAUD_SMOKE_NAVIGATEUR_MORT_V1 -- run 37581515158 : le navigateur et
  # ses services sont morts vers T+19 s (zombies=9, plus un seul processus
  # Ladybird vivant), et la boucle a attendu le plafond, 900 s, en
  # rapportant « le navigateur progressait trop lentement ». La mort du
  # processus /bo-navigateur est un verdict terminal, et elle est nommee.
  if [ -z "${VU[$DOCUMENT]:-}" ] && grep -aqE 'PROCESS_DEATH .*image=/bo-navigateur ' "$LOG"; then
    verdict=navigateur_mort
    break
  fi

  if (( SECONDS - DEBUT >= PLAFOND )); then
    verdict=plafond
    break
  fi
  sleep 2
done
ECOULE=$((SECONDS - DEBUT))
# La boucle s'est aussi terminee parce que QEMU ne vivait plus : c'est un
# verdict a part entiere, pas un « inconnu ».
if [ "$verdict" = "inconnu" ] && ! kill -0 "$PID" 2>/dev/null; then
  verdict=qemu_morte
fi

# UNE PREUVE ACQUISE NE SE PERD PLUS.
#
# Tout ce qui precede s'est joue PENDANT que QEMU vivait. Ce bloc ne fait que
# NOMMER ce qui n'a pas pu l'etre : il ne retente rien contre une machine
# morte, et surtout il n'ecrase jamais un verdict deja rendu. L'ancienne
# version recalculait tout ici, apres la boucle -- c'est-a-dire toujours trop
# tard, et elle transformait une capture reussie en `moniteur_muet`.
if [ "$MIRE_VERDICT" = "en_attente" ]; then
    if ! command -v socat >/dev/null 2>&1; then
        MIRE_VERDICT=socat_absent
    else
        # QEMU ne vit plus : plus aucune trame ne viendra. Le module rend le
        # verdict de ce qui a ete observe -- sans rien capturer de plus.
        surf_verdict=en_attente
        eval "$(python3 tools/ci/surface_declencheur.py "$LOG" "$TENTATIVES" --fin 2>/dev/null || true)"
        MIRE_CLASSE=$surf_verdict
        case "$surf_verdict" in
          ok|latence_publication*) MIRE_VERDICT=ok ;;
          *) MIRE_VERDICT=$surf_verdict ;;
        esac
    fi
fi
echo "HOST_SURFACE_TENTATIVES $(tr '\n' ',' < "$TENTATIVES" 2>/dev/null || true)"
echo "HOST_SURFACE_VERDICT $MIRE_VERDICT classe=${MIRE_CLASSE:-$MIRE_VERDICT}"

# ============================================================================
# BOUCHAUD_DEFILEMENT_ASYNC_V1 (P4) -- UNE VRAIE MOLETTE, APRES LE VERDICT
# ============================================================================
#
# Le defilement asynchrone n'est plus desactive (ni par Stage 2, ni ici). Le
# prouver demande une molette qui traverse TOUTE la chaine : souris PS/2
# IntelliMouse emulee -> pilote -> WM (`[GUI-WHEEL-TX]`) -> chrome
# (`WEB_WHEEL_DISPATCH`) -> `ViewImplementation::enqueue_input_event`, qui la
# confie au Compositor quand le defilement asynchrone est actif -> WebContent
# -> evenement `scroll` de la page (`HOST_SCROLL OK`), et une trame presentee
# apres elle (`[LB:FRAME] apres_molette=1`).
#
# APRES le verdict : la page ne s'allonge qu'une fois la mire capturee.
# Calibrage (QEMU local, ecran 1280x720) : le pointeur nait au CENTRE
# (640,360), qui tombe dans la zone de page de la fenetre du navigateur ; un
# `mouse_move 0 0 -1` est un cran vers le BAS (`dy=-1` cote WM). Le pointeur
# n'est donc pas deplace -- un deplacement de plusieurs milliers de pixels
# saturait la file PS/2 de QEMU.
DEFILEMENT=${BO_SMOKE_DEFILEMENT:-1}
DEFILEMENT_VERDICT=non_joue
if [ "$DEFILEMENT" = "1" ] && kill -0 "$PID" 2>/dev/null && command -v socat >/dev/null 2>&1; then
  DEFILEMENT_VERDICT=page_pas_prete
  # La page annonce HOST_SCROLL_PRET APRES la batterie de workers (P5), qui
  # lance onze processus WebWorker : ~1,3 s de demarrage chacun en QEMU.
  for _ in $(seq 1 240); do
    grep -aq 'HOST_SCROLL_PRET' "$LOG" && break
    kill -0 "$PID" 2>/dev/null || break
    sleep 1
  done
  if grep -aq 'HOST_SCROLL_PRET' "$LOG"; then
    DEFILEMENT_VERDICT=sans_defilement
    T_MOLETTE=$(maintenant_ms)
    for _ in 1 2 3; do
      echo "mouse_move 0 0 -1" | socat - "unix-connect:$MONITEUR" >/dev/null 2>&1 || true
      sleep 0.4
    done
    # 60 s : au run 37488566594 la page a defile 22 s apres la molette, sur
    # une machine que des workers « termines » (P5) chargeaient encore. Le
    # delai est une borne de banc ; l'exigence -- defilement ET trame -- reste.
    for _ in $(seq 1 60); do
      if grep -aq 'HOST_SCROLL OK' "$LOG"; then
        DEFILEMENT_VERDICT=ok
        break
      fi
      sleep 1
    done
    # LA TRAME QUI SUIT LA MOLETTE. Le run 37487376035 tuait la VM moins
    # d'une seconde apres `HOST_SCROLL OK` : la page avait defile, la trame
    # n'avait pas encore eu le temps d'etre rasterisee et presentee, et le
    # maillon manquait pour une raison qui etait celle du BANC. On l'attend
    # donc, borne, sans relacher l'exigence.
    if [ "$DEFILEMENT_VERDICT" = "ok" ]; then
      for _ in $(seq 1 20); do
        grep -aq 'apres_molette=1' "$LOG" && break
        sleep 1
      done
      echo "HOST_SCROLL_TRAME attente_s=$(( $(maintenant_ms) / 1000 - ${T_MOLETTE:-0} / 1000 ))"
    fi
  fi
fi

# BOUCHAUD_AUDIO_DSP_V1 (P8) -- UN VRAI CLIC, PUIS DU SON SUR /dev/dsp.
#
# `play()` exige une activation par l'utilisateur ; la page attend un clic
# (HOST_AUDIO_PRET). Le pointeur est toujours au centre, dans la page. Le son
# doit traverser LibMedia et PlaybackStreamBouchaud jusqu'a /dev/dsp (AC'97
# emule, `-audiodev none` : consomme comme s'il etait joue).
AUDIO_VERDICT=non_joue
if [ "$DEFILEMENT" = "1" ] && [ "$DEFILEMENT_VERDICT" = "ok" ] && kill -0 "$PID" 2>/dev/null; then
  AUDIO_VERDICT=page_pas_prete
  for _ in $(seq 1 60); do
    grep -aq 'HOST_AUDIO_PRET' "$LOG" && break
    grep -aq 'HOST_AUDIO FAIL' "$LOG" && break
    sleep 1
  done
  if grep -aq 'HOST_AUDIO_PRET' "$LOG"; then
    AUDIO_VERDICT=sans_lecture
    echo "mouse_button 1" | socat - "unix-connect:$MONITEUR" >/dev/null 2>&1 || true
    sleep 0.2
    echo "mouse_button 0" | socat - "unix-connect:$MONITEUR" >/dev/null 2>&1 || true
    for _ in $(seq 1 30); do
      if grep -aq 'HOST_AUDIO OK' "$LOG"; then AUDIO_VERDICT=ok; break; fi
      if grep -aq 'HOST_AUDIO FAIL' "$LOG"; then AUDIO_VERDICT=echec_page; break; fi
      sleep 1
    done
  elif grep -aq 'HOST_AUDIO FAIL' "$LOG"; then
    AUDIO_VERDICT=echec_page
  fi
fi
echo "HOST_AUDIO_VERDICT $AUDIO_VERDICT"

# BOUCHAUD_ISOLATION_SITE_V1 (P9) -- UN AUTRE SITE, UN AUTRE PROCESSUS.
#
# La page part vers http://10.0.2.100:18082/site-b.html (second site : un
# `guestfwd` QEMU vers la meme fixture, `nc` par connexion). Le navigateur est
# lance en `--site-isolation top-level` : la page B doit s'executer dans un
# AUTRE processus WebContent que la page A, et ce processus doit verifier son
# propre confinement.
ISOLATION_VERDICT=non_joue
if [ "$DEFILEMENT" = "1" ] && kill -0 "$PID" 2>/dev/null; then
  ISOLATION_VERDICT=site_b_absent
  for _ in $(seq 1 120); do
    grep -aq 'HOST_SITE_B OK' "$LOG" && { ISOLATION_VERDICT=charge; break; }
    kill -0 "$PID" 2>/dev/null || break
    sleep 1
  done
  sleep 2
fi
# BOUCHAUD_COMPOSITOR_LIEN_V1 (convergence P1) -- LE LIEN COMPOSITOR COUPE.
#
# La page B fait fermer par son WebContent le lien vers le Compositor, puis
# cree dix cadres (dix `create_context`) et anime son fond huit secondes.
# C'est la condition du crash `ConnectionFromClient.cpp:68 VERIFICATION
# FAILED: connection`. On attend la fin de la page, puis une trame presentee
# APRES la reprise du lien (borne : 20 s).
LIEN_VERDICT=non_joue
if [ "$ISOLATION_VERDICT" = "charge" ] && kill -0 "$PID" 2>/dev/null; then
  LIEN_VERDICT=page_sans_fin
  for _ in $(seq 1 60); do
    grep -aq 'HOST_LIEN_FIN' "$LOG" && { LIEN_VERDICT=fin; break; }
    kill -0 "$PID" 2>/dev/null || break
    sleep 1
  done
  if [ "$LIEN_VERDICT" = "fin" ]; then
    LIEN_VERDICT=sans_trame_apres_reprise
    for _ in $(seq 1 20); do
      # Compter plutot que `grep -q` : sous pipefail, un SIGPIPE de sed ferait
      # passer une ligne TROUVEE pour un echec.
      if [ "$(sed -n '/\[LB\] COMPOSITOR_LINK_RECOVERED/,$p' "$LOG" | grep -ac '\[LB:FRAME\] onglet=' || true)" -gt 0 ]; then
        LIEN_VERDICT=ok
        break
      fi
      sleep 1
    done
  fi
fi
echo "HOST_LIEN_VERDICT $LIEN_VERDICT"
sed -E 's/\x1b\[[0-9;]*m//g' "$LOG" | tr -d '\r' \
  | grep -aoE '\[LB\] (LINK_CUT_[A-Z]+|CONNECTION_[A-Z]+|PEER_CLOSE|LATE_MESSAGE|COMPOSITOR_LINK_[A-Z_]+|CONTEXT_CREATE).*|HOST_LIEN_[A-Z_]+.*' \
  | tail -40 | sed 's/^/  /' || true
# Le journal BRUT colore le nom du processus et « (js log) »
# (`\e[33;1mWebContent(19)\e[0m: \e[32;1m(js log)\e[0m "HOST_SMOKE_OK...`) :
# les PID se lisent sur le journal SANS codes ANSI (run 37522655079 :
# `pid_introuvable` alors que les PID 19 et 20 etaient dans le journal).
PID_SITE_A=$(sed -E 's/\x1b\[[0-9;]*m//g' "$LOG" | grep -aoE 'WebContent\(([0-9]+)\): \(js log\) "HOST_SMOKE_' | head -1 | grep -oE '[0-9]+' | head -1 || true)
PID_SITE_B=$(sed -E 's/\x1b\[[0-9;]*m//g' "$LOG" | grep -aoE 'WebContent\(([0-9]+)\): \(js log\) "HOST_SITE_B OK' | head -1 | grep -oE '[0-9]+' | head -1 || true)
echo "HOST_ISOLATION_VERDICT $ISOLATION_VERDICT pid_site_a=${PID_SITE_A:-?} pid_site_b=${PID_SITE_B:-?}"
sed -E 's/\x1b\[[0-9;]*m//g' "$LOG" | tr -d '\r' \
  | grep -aoE 'HOST_SITE_[AB].*|\[LB:NAV\] onglet=1 document_charge url=http://10\.0\.2\.100.*|PERF_EXECVE .*image=/usr/libexec/ladybird/WebContent pid=[0-9]+' \
  | head -10 | sed 's/^/  /' || true
sed -E 's/\x1b\[[0-9;]*m//g' "$LOG" | tr -d '\r' \
  | grep -aoE '\[LB:AUDIO\].*|HOST_AUDIO[A-Z_]* .*' | head -12 | sed 's/^/  /' || true
echo "HOST_SCROLL_VERDICT $DEFILEMENT_VERDICT t_molette=${T_MOLETTE:-0}"
# BOUCHAUD_WORKER_BATTERIE_V1 (P5) : dix comportements, une ligne chacun.
sed -E 's/\x1b\[[0-9;]*m//g' "$LOG" | tr -d '\r' \
  | grep -aoE 'HOST_WORKER_(TEST|BATTERIE) .*' | sed 's/^/  /' || true
sed -E 's/\x1b\[[0-9;]*m//g' "$LOG" | tr -d '\r' \
  | grep -aoE '\[GUI-WHEEL-(TX|DROP|APP)\].*|WEB_WHEEL_DISPATCH.*|\[LB:FRAME\] apres_molette.*|HOST_(WHEEL_EVENT|SCROLL_PRET|SCROLL OK).*' \
  | head -16 | sed 's/^/  /' || true

# DIAGNOSTIC IPC -- toujours imprime, borne. Le run 37518121906 a perdu
# RequestServer a t=20,9 s (`RequestServerDied`, RequestServer vivant) sans
# que la sortie du banc ne dise pourquoi : les lignes d'erreur de LibIPC et
# les fautes de processus sont maintenant extraites ici.
echo "== diagnostic IPC et fautes =="
sed -E 's/\x1b\[[0-9;]*m//g' "$LOG" | tr -d '\r' \
  | grep -aE 'IPC::ConnectionBase|Failed to parse IPC|Disconnecting misbehaving|did misbehave|TransportSocket|Failed to receive message_id|Transport shutdown|RequestServer is currently unavailable|PROCESS_FAULT|faute de [a-z ]+ en ring 3|\[LB\] (CONNECTION_REMOVE|PEER_CLOSE|LATE_MESSAGE|COMPOSITOR_LINK_[A-Z_]+)' \
  | head -30 | sed 's/^/  /' || true

# POURQUOI LA SESSION S'EST-ELLE ARRETEE ?
#
# BOUCHAUD_C40_AUCUN_ARRET_SILENCIEUX
#
# Le run #347 s'est arrete vers 342 s, en pleine matrice de workers, et le
# journal ne le disait pas. Tous les chemins d'arret volontaire -- fin
# d'autorun, menu Quitter, commande shell, banc d'entree/sortie -- ainsi que
# le gestionnaire de panique emettent desormais la meme ligne.
#
# Cette lecture a lieu AVANT que le banc ne tue QEMU : apres, on ne saurait
# plus distinguer « la session s'est arretee toute seule » de « c'est nous qui
# l'avons tuee », ce qui est justement la question.
if kill -0 "$PID" 2>/dev/null; then
    echo "BOUCHAUD_SESSION_FIN etat=vivante raison=tuee_par_le_banc"
else
    # Meme piege que plus bas, et il a survecu a sa propre correction : en
    # expression reguliere, `\r` dans une classe vaut « ni backslash ni r ».
    # La ligne etait coupee au premier `r`, donc juste apres le nom du
    # marqueur, et le run 35907201865 n'a affiche que :
    #
    #     BOUCHAUD_SESSION_FIN etat=arretee BOUCHAUD_SYSTEM_EXIT
    #
    # La raison -- `autorun_termine` -- etait dans le journal et invisible ici.
    FIN=$(grep -ao 'BOUCHAUD_SYSTEM_EXIT .*' "$LOG" | tr -d '\r' | tail -1 || true)
    if [ -n "$FIN" ]; then
        echo "BOUCHAUD_SESSION_FIN etat=arretee $FIN"
    else
        # Un arret sans marqueur n'est PAS une information manquante : c'est un
        # chemin d'arret qu'on ne connait pas. Triple faute, reinitialisation,
        # QEMU tue de l'exterieur, coupure d'alimentation emulee.
        echo "BOUCHAUD_SESSION_FIN etat=arretee raison=SANS_MARQUEUR"
        echo "  QEMU est mort sans qu'aucun chemin connu ne l'annonce." >&2
        echo "  Dernieres lignes du journal serie :" >&2
        tail -c 2000 "$LOG" | sed -E 's/\x1b\[[0-9;]*m//g' | tail -12 | sed 's/^/    /' >&2
    fi
fi

# BOUCHAUD_SYSRQ_RELEVE_FILS_V1 (#283) : une VM encore vivante sans verdict
# terminal est figee ; avant de la tuer, on lui demande qui attend quoi.
case "$verdict" in
  plafond|muet)
    if kill -0 "$PID" 2>/dev/null; then tools/ci/releve_fils_qemu.sh "$MONITEUR" "$LOG" 30; fi ;;
esac

kill -TERM "$PID" 2>/dev/null || true
sleep 1
kill -KILL "$PID" 2>/dev/null || true
wait "$PID" 2>/dev/null || true
cat "$LOG"

# Relecture finale. La boucle s'arrete des que QEMU meurt, et les jalons
# ecrits juste avant sa mort n'ont alors jamais ete cherches. Sans cette
# passe, le rapport declarerait « JAMAIS ATTEINT » des lignes qui sont dans
# le journal -- il l'a fait, sur le banc d'essai de cette boucle.
for jalon in "${JALONS[@]}"; do
  if [ -z "${VU[$jalon]:-}" ] && grep -aFq "$jalon" "$LOG"; then
    VU[$jalon]=tardif
  fi
done

# La page ecrit ses echecs dans la meme forme que ses reussites : « X OK ... »
# devient « X FAIL <raison> ». Le rapport disait « JAMAIS ATTEINT » et taisait
# la raison, alors qu'elle etait dans le journal deux lignes plus haut -- c'est
# la difference entre « le worker n'a pas repondu » et « worker timeout ».
motif_echec() {
  case "$1" in
    HOST_SMOKE_OK*) printf 'HOST_SMOKE_FAIL' ;;
    *' OK '*|*' OK') printf '%s FAIL' "${1%% OK*}" ;;
    *) printf '' ;;
  esac
}

echo
echo "== jalons apres ${ECOULE}s (verdict: $verdict) =="
manquants=0
for jalon in "${JALONS[@]}"; do
  if [ "${VU[$jalon]:-}" = tardif ]; then
    printf '  atteint (dernier souffle) %s\n' "$jalon"
  elif [ -n "${VU[$jalon]:-}" ]; then
    printf '  atteint a T+%-4ss %s\n' "${VU[$jalon]}" "$jalon"
  else
    printf '  JAMAIS ATTEINT     %s\n' "$jalon"
    motif=$(motif_echec "$jalon")
    if [ -n "$motif" ]; then
      # `|| true` sur les DEUX : le script tourne sous `set -e` avec
      # `pipefail`. `grep` rend 1 quand il ne trouve rien, et un
      # `[ ... ] && printf` rend 1 quand le test est faux. L'un ou l'autre
      # tuait le rapport en plein milieu -- il s'est arrete sur
      # « JAMAIS ATTEINT HOST_IFRAME OK », emportant la ligne de verdict et
      # le compte des jalons manquants, c'est-a-dire ce qui explique
      # l'echec. Un rapport de diagnostic ne doit jamais pouvoir se taire
      # parce qu'il n'a rien trouve a dire sur une ligne.
      raison=$(grep -aF "$motif" "$LOG" | head -1 | sed 's/\r//g; s/\x1b\[[0-9;]*m//g') || true
      if [ -n "$raison" ]; then
        printf '                     la page a dit : %s\n' "$raison"
      fi
    fi
    manquants=$((manquants + 1))
  fi
done

if [ "$manquants" -ne 0 ]; then
  # BOUCHAUD_LADYBIRD_FORENSIQUE_V1 (#283) : un demarrage fige (1 sur ~50)
  # ne laissait dans le job que la fin de sortie ; l'etat de l'ordonnanceur,
  # que le noyau ecrit toutes les 30 s PENDANT le gel, restait dans un
  # artefact. Le bloc ci-dessous le recopie : taches pretes/bloquees/sur
  # coeur, tache et appel systeme courants par coeur, verrous tenus, futex.
  # Lecture seule du journal ; aucun jalon, aucun seuil ne change.
  tools/ci/forensique_ladybird.sh "$LOG" "verdict=$verdict, ${ECOULE}s" >&2
  case "$verdict" in
    muet)
      echo "l'invite a cesse d'ecrire sur la console serie pendant ${SILENCE_MAX}s :" >&2
      echo "la machine est bloquee, pas lente. Le dernier jalon atteint dit ou." >&2
      ;;
    navigateur_mort)
      echo "le processus /bo-navigateur est MORT apres ${ECOULE}s, avant le document :" >&2
      sed -E 's/\x1b\[[0-9;]*m//g' "$LOG" | tr -d '\r' \
        | grep -aoE '(PROCESS_(DEATH|EXIT|FAULT)|FAULT_FATAL) .*(bo-navigateur|ladybird/[A-Za-z]+|pid=[0-9]+ reason=).*' \
        | awk 'NR <= 30 { print "  " substr($0, 1, 220) }' >&2 || true
      ;;
    plafond)
      echo "plafond de ${PLAFOND}s atteint alors que l'invite ecrivait encore :" >&2
      echo "le navigateur progressait trop lentement, il n'etait pas bloque." >&2
      ;;
    rendu|ab_verdict_complete)
      echo "la page a rendu son verdict TERMINAL ($verdict) en ${ECOULE}s, puis le banc" >&2
      echo "a arrete la VM : les jalons manquants ci-dessus sont de vrais echecs," >&2
      echo "pas un manque de temps ni une ligne encore en route." >&2
      ;;
    qemu_morte)
      echo "QEMU s'est arrete AVANT le verdict terminal, apres ${ECOULE}s." >&2
      # LA SESSION S'EST-ELLE ARRETEE, ET POURQUOI ?
      #
      # Le run 35830736815 s'est eteint a T+342 s en plein milieu de la
      # matrice de workers, sans un mot. Le bureau dit desormais lequel de ses
      # deux chemins de sortie a ete pris ; le rapport le repete ici, ou on
      # le lit.
      raison_bureau=$(grep -aF "BOUCHAUD_BUREAU_FIN" "$LOG" | head -1 | sed 's/\r//g; s/\x1b\[[0-9;]*m//g') || true
      if [ -n "$raison_bureau" ]; then
        echo "  le bureau a rendu la main : $raison_bureau" >&2
      else
        echo "  aucune ligne BOUCHAUD_BUREAU_FIN : la session n'est pas sortie par le bureau" >&2
      fi
      ;;
    *)
      # Jamais « QEMU s'est arrete de lui-meme » par defaut : un verdict que ce
      # rapport ne connait pas est un defaut du BANC, et il le dit.
      echo "BANC : verdict de boucle inconnu ($verdict) apres ${ECOULE}s." >&2
      echo "       Voir BOUCHAUD_SESSION_FIN plus haut pour savoir qui a arrete la VM." >&2
      ;;
  esac
  echo "$manquants jalon(s) manquant(s)." >&2
  # BOUCHAUD_SMOKE_DIAGNOSTIC_DEMARRAGE_V1 -- le journal serie complet est
  # imprime plus haut (`cat "$LOG"`), mais l'API des journaux de job n'en rend
  # que les 5000 DERNIERES lignes : au run 37581515158 (navigateur fige
  # avant M11_GUI_HANDSHAKE_OK, 900 s), ce n'etaient que des releves d'une
  # machine au repos, et l'artefact n'est pas toujours lisible. L'extrait du
  # demarrage est donc imprime EN DERNIER : qui a ete lance, qui est mort et
  # de quoi, qui a ete refuse, ou en est la poignee de main GUI.
  echo
  echo "== diagnostic de demarrage (extrait du journal serie, 160 lignes au plus) =="
  sed -E 's/\x1b\[[0-9;]*m//g' "$LOG" | tr -d '\r' \
    | grep -aE 'PERF_EXECVE|PERF_FORK .*ladybird|PROCESS_(EXIT|DEATH|FAULT)|FAULT_FATAL|KERNEL PANIC|VERIFICATION FAILED|ASSERTION|BROWSER_HOST_|M11_|BOUCHAUD_UI_|\[LB(:[A-Z]+)?\] |\[SECURITY-DENY\]|SPAWN_ETAPE|WORKER_ETAPE|BOUCHAUD_BUREAU|BOUCHAUD_SYSTEM_EXIT|GUI-(HANDSHAKE|SESSION|CLIENT)|Unable to|Failed to|error' \
    | grep -avE '\[LB\] PRESENT|\[LB:FRAME\]|\[LB:PERF\]|\[LB:JS\]|bouchaud-confinement|op=raw-socket' \
    | awk 'NR <= 160 { print "  " substr($0, 1, 240) }' || true
  echo "LADYBIRD_FUNCTIONAL_SMOKE fail raison=jalons manquants=$manquants"
  exit 1
fi
grep -F "BROWSER_HOST_FIXTURE_OK path=/browser-host.html" fixture-browser-host${SUFFIXE}.log
grep -F "BROWSER_HOST_FIXTURE_IMAGE_OK path=/pixel.png" fixture-browser-host${SUFFIXE}.log
grep -F "BROWSER_HOST_FIXTURE_FRAME_OK path=/frame.html" fixture-browser-host${SUFFIXE}.log

for forbidden in 'VERIFICATION FAILED:' 'UNEXPECTED ERROR' 'ASSERTION FAILED' IMAGE_DECODER_ABSENT M11_GUI_STREAM_DESYNC 'instruction illegale dans le programme utilisateur' '[LB:SANDBOX] ECHEC' 'sans_image_cpu=1' '[LB:CRASH]' 'Unable to create disk cache' 'BOUCHAUD_PERSIST_DEBORDE' 'op=fs-fchown' 'op=fs-create detail=0x1 path=/persist reason' '[LB] COMPOSITOR_LINK_GIVE_UP'; do
  if grep -aFq "$forbidden" "$LOG"; then
    echo "diagnostic interdit detecte: $forbidden" >&2
    echo "LADYBIRD_FUNCTIONAL_SMOKE fail raison=diagnostic_interdit"
    exit 1
  fi
done
# ====================================================================
# LA BATTERIE DE WORKERS (P5), TESTEE POUR ELLE-MEME.
# ====================================================================
if [ "$DEFILEMENT" = "1" ]; then
  if ! grep -aq 'HOST_WORKER_BATTERIE OK 10/10' "$LOG"; then
    echo "batterie de workers incomplete :" >&2
    grep -aoE 'HOST_WORKER_TEST nom=[^ ]+ etat=FAIL.*' "$LOG" | tr -d '\r' | sed 's/^/  /' >&2 || true
    echo "LADYBIRD_FUNCTIONAL_SMOKE fail raison=batterie_workers"
    exit 1
  fi
fi
# ====================================================================
# LE DEFILEMENT (P4), TESTE POUR LUI-MEME -- maillon par maillon.
# ====================================================================
if [ "$DEFILEMENT" = "1" ]; then
  maillon_manquant=""
  grep -aqE '\[GUI-WHEEL-TX\].*transmis=1' "$LOG" || maillon_manquant="wm_vers_navigateur"
  [ -z "$maillon_manquant" ] && { grep -aq 'WEB_WHEEL_DISPATCH' "$LOG" || maillon_manquant="chrome_vers_vue"; }
  [ -z "$maillon_manquant" ] && { [ "$DEFILEMENT_VERDICT" = "ok" ] || maillon_manquant="page_${DEFILEMENT_VERDICT}"; }
  [ -z "$maillon_manquant" ] && { grep -aq 'apres_molette=1' "$LOG" || maillon_manquant="trame_apres_molette"; }
  if [ -n "$maillon_manquant" ]; then
    echo "defilement : maillon manquant $maillon_manquant" >&2
    echo "LADYBIRD_FUNCTIONAL_SMOKE fail raison=defilement maillon=$maillon_manquant"
    exit 1
  fi
  echo "HOST_SCROLL_CHAINE OK wm=1 chrome=1 page=1 trame=1 defilement_async=$(grep -aq 'defilement_async=oui' "$LOG" && echo oui || echo non)"
fi
# ====================================================================
# L'AUDIO (P8), TESTE POUR LUI-MEME.
# ====================================================================
if [ "$DEFILEMENT" = "1" ]; then
  maillon_audio=""
  grep -aq '\[LB:AUDIO\] /dev/dsp ouvert' "$LOG" || maillon_audio="dsp_non_ouvert"
  [ -z "$maillon_audio" ] && { grep -aq '\[LB:AUDIO\] premiere_ecriture' "$LOG" || maillon_audio="aucune_ecriture"; }
  [ -z "$maillon_audio" ] && { [ "$AUDIO_VERDICT" = "ok" ] || maillon_audio="page_${AUDIO_VERDICT}"; }
  if grep -aq 'repli sur la sortie nulle' "$LOG"; then maillon_audio="repli_sortie_nulle"; fi
  if [ -n "$maillon_audio" ]; then
    echo "audio : maillon manquant $maillon_audio" >&2
    echo "LADYBIRD_FUNCTIONAL_SMOKE fail raison=audio maillon=$maillon_audio"
    exit 1
  fi
  echo "HOST_AUDIO_CHAINE OK dsp=1 ecriture=1 page=1"
fi
# ====================================================================
# L'ISOLATION DE SITE (P9), TESTEE POUR ELLE-MEME.
# ====================================================================
if [ "$DEFILEMENT" = "1" ]; then
  maillon_isolation=""
  [ "$ISOLATION_VERDICT" = "charge" ] || maillon_isolation="site_b_${ISOLATION_VERDICT}"
  [ -z "$maillon_isolation" ] && { grep -aqE '\[LB:NAV\] onglet=1 document_charge url=http://10\.0\.2\.100:18082/site-b\.html' "$LOG" || maillon_isolation="navigation_non_vue_par_le_navigateur"; }
  if [ -z "$maillon_isolation" ]; then
    if [ -z "${PID_SITE_A:-}" ] || [ -z "${PID_SITE_B:-}" ]; then
      maillon_isolation="pid_introuvable"
    elif [ "$PID_SITE_A" = "$PID_SITE_B" ]; then
      maillon_isolation="meme_processus_pid_${PID_SITE_A}"
    elif ! grep -aqF ".bouchaud-confinement-WebContent-${PID_SITE_B}" "$LOG"; then
      maillon_isolation="site_b_sans_verification_de_confinement"
    fi
  fi
  if [ -n "$maillon_isolation" ]; then
    echo "isolation de site : maillon manquant $maillon_isolation" >&2
    echo "LADYBIRD_FUNCTIONAL_SMOKE fail raison=isolation maillon=$maillon_isolation"
    exit 1
  fi
  echo "HOST_ISOLATION_CHAINE OK site_a_pid=$PID_SITE_A site_b_pid=$PID_SITE_B confine=1"
fi
# ====================================================================
# LE LIEN COMPOSITOR <-> WebContent COUPE (convergence P1), maillon par maillon.
# ====================================================================
if [ "$DEFILEMENT" = "1" ]; then
  maillon_lien=""
  grep -aq '\[LB\] LINK_CUT_TEST page=[0-9]* lien=true' "$LOG" || maillon_lien="coupure_non_jouee"
  [ -z "$maillon_lien" ] && { grep -aq '\[LB\] CONNECTION_REMOVE' "$LOG" || maillon_lien="compositor_sans_retrait"; }
  [ -z "$maillon_lien" ] && { grep -aqE "\\[LB\\] COMPOSITOR_LINK_RECOVERED pid=${PID_SITE_B:-x} " "$LOG" || maillon_lien="pas_de_reprise_pour_le_site_b"; }
  # BOUCHAUD_LISTES_RETENUES_V1 : la connexion de remplacement retient les
  # listes d'affichage jusqu'a compositor_process_reconnected, puis les relache.
  [ -z "$maillon_lien" ] && { grep -aq '\[LB\] DISPLAY_LISTS_HELD raison=connexion_remplacee' "$LOG" || maillon_lien="listes_non_retenues"; }
  [ -z "$maillon_lien" ] && { grep -aqE '\[LB\] DISPLAY_LISTS_RELEASED retenues=[0-9]+' "$LOG" || maillon_lien="listes_jamais_relachees"; }
  [ -z "$maillon_lien" ] && { [ "$LIEN_VERDICT" = "ok" ] || maillon_lien="page_${LIEN_VERDICT}"; }
  [ -z "$maillon_lien" ] && { grep -aq 'HOST_LIEN_FIN rafs=[0-9]* cadres=10 ' "$LOG" || maillon_lien="cadres_incomplets"; }
  if [ -n "$maillon_lien" ]; then
    echo "lien compositor : maillon manquant $maillon_lien" >&2
    echo "LADYBIRD_FUNCTIONAL_SMOKE fail raison=lien_compositor maillon=$maillon_lien"
    exit 1
  fi
  echo "HOST_LIEN_CHAINE OK coupe=1 reprise=1 trame=1 tardifs=$(grep -ac '\[LB\] LATE_MESSAGE' "$LOG") $(grep -aoE 'DISPLAY_LISTS_RELEASED retenues=[0-9]+' "$LOG" | head -1 | cut -d' ' -f2 || true)"
fi
# ====================================================================
# LE VERDICT DE SURFACE, TESTE POUR LUI-MEME
#
# Il etait dans `JALONS`, donc cherche dans le journal serie, ou il n'a
# jamais pu figurer : ce script l'ecrit sur SA sortie. Le jalon comptait
# manquant a chaque run. Il se teste ici, sur la variable qui le porte.
# ====================================================================
if [ "$MIRE_VERDICT" != ok ]; then
  echo "surface : la mire n'a pas ete retrouvee dans la frame presentee ($MIRE_VERDICT)" >&2
  case "$MIRE_VERDICT" in
    socat_absent)   echo "  socat manque : le moniteur QEMU est injoignable, la mesure n'a pas eu lieu" >&2 ;;
    non_posee)      echo "  la page n'a jamais pose son ancre de peinture (HOST_SURFACE_MIRE_PEINTE)" >&2 ;;
    non_prouvee)    echo "  l'ancre est venue par le delai, pas par deux etapes de rendu : aucune peinture prouvee" >&2 ;;
    sans_trame_posterieure)
                    echo "  aucune trame lancee apres l'ancre n'a ete remise : rien a capturer" >&2 ;;
    non_composee)   echo "  la trame retenue n'a jamais ete datee comme composee par le bureau" >&2 ;;
    trame_non_datee) echo "  BANC : [LB:FRAME] sans t= ; le maillon de composition est impossible" >&2 ;;
    moniteur_muet)  echo "  le moniteur n'a pas repondu a screendump" >&2 ;;
    capture_vide)   echo "  screendump a rendu un fichier vide" >&2 ;;
    absente)        echo "  la mire manque dans 1 + 3 captures certifiees (voir HOST_SURFACE_CAPTURE) : vrai defaut" >&2 ;;
    en_attente)     echo "  BANC : le verdict n'a jamais ete rendu -- ni capture, ni raison." >&2
                    echo "         C'est un defaut du banc, pas du navigateur." >&2 ;;
    *)              echo "  verdict inconnu du banc : $MIRE_VERDICT" >&2 ;;
  esac
  echo "FONCTIONNEL" >&2
  echo "LADYBIRD_FUNCTIONAL_SMOKE fail raison=surface"
  exit 1
fi

if [ "$AFFICHAGE" = venus ] && ! grep -aFq "[LB:SKIA] backend=$SKIA_BACKEND" "$LOG"; then
  echo "LADYBIRD_FUNCTIONAL_SMOKE fail raison=backend_skia attendu=$SKIA_BACKEND" >&2
  exit 1
fi
if [ "$AFFICHAGE" = venus ] && [ "$SKIA_BACKEND" = vulkan ]; then
  if ! grep -aFq '[LB:SKIA] readback=vulkan' "$LOG" || grep -aFq '[LB:SKIA] readback=failed' "$LOG"; then
    echo "LADYBIRD_FUNCTIONAL_SMOKE fail raison=readback_skia" >&2
    exit 1
  fi
  if [ "${BO_SMOKE_SKIA_PARTIAL_READBACK:-0}" = 1 ] && ! grep -aFq '[LB:SKIA] readback=partial' "$LOG"; then
    echo "LADYBIRD_FUNCTIONAL_SMOKE fail raison=aucune_lecture_partielle" >&2
    exit 1
  fi
fi

# For the completed-frame qualification, also require the new compositor
# marker. Older artifacts can still run the pre-existing smoke.
if [ "$AFFICHAGE" = venus ] && [ "$EXIGE_RENDU_SKIA" = 1 ]; then
  rendu_vulkan=0
  if grep -aFq 'LADYBIRD_RENDER_BACKEND=vulkan' "$LOG"; then
    rendu_vulkan=1
  fi
  if { [ "$SKIA_BACKEND" = vulkan ] && [ "$rendu_vulkan" = 0 ]; } ||
     { [ "$SKIA_BACKEND" = cpu ] && [ "$rendu_vulkan" = 1 ]; }; then
    echo "LADYBIRD_FUNCTIONAL_SMOKE fail raison=trame_skia_achevee attendu=$SKIA_BACKEND" >&2
    exit 1
  fi
fi

# For the completed-frame qualification, also require the new compositor
# marker. Older artifacts can still run the pre-existing smoke.
if [ "$AFFICHAGE" = venus ] && [ "$EXIGE_RENDU_SKIA" = 1 ]; then
  rendu_vulkan=0
  if grep -aFq 'LADYBIRD_RENDER_BACKEND=vulkan' "$LOG"; then
    rendu_vulkan=1
  fi
  if { [ "$SKIA_BACKEND" = vulkan ] && [ "$rendu_vulkan" = 0 ]; } ||
     { [ "$SKIA_BACKEND" = cpu ] && [ "$rendu_vulkan" = 1 ]; }; then
    echo "LADYBIRD_FUNCTIONAL_SMOKE fail raison=trame_skia_achevee attendu=$SKIA_BACKEND" >&2
    exit 1
  fi
fi

if [[ "$SKIA_BACKEND" = vulkan && -n "$VENUS_HOST_PROFILE" ]]; then
  if ! grep -aFq -- "Using \"Virtio-GPU Venus (${names[0]})\"" "$LOG" ||
     ! grep -aFq 'LADYBIRD_RENDER_BACKEND=vulkan' "$LOG"; then
    echo "LADYBIRD_FUNCTIONAL_SMOKE fail raison=renderer_venus_non_confirme attendu=${names[0]}" >&2
    exit 1
  fi
fi

echo "LADYBIRD_FUNCTIONAL_SMOKE ok"

# ====================================================================
# LA CHRONOLOGIE DU DEMARRAGE A FROID
#
# Les mesures existaient, eparpillees dans trois vocabulaires -- jalons de
# l'hote, `WORKER_ETAPE`, `PERF_FORK`/`PERF_EXECVE`/`[PERF-PROC]` du noyau.
# On pouvait lire chacune sans rien conclure : le seul chiffre qui interesse
# est une soustraction entre deux d'entre elles.
#
# Le rapport ne juge pas -- pas de budget, pas de verdict. Il rassemble.
# ====================================================================
echo
echo "== chronologie du demarrage =="
python3 tools/ci/analyse-demarrage.py "$LOG" || true

# ====================================================================
# LE VERDICT DE PERFORMANCE, INDEPENDANT DU FONCTIONNEL
#
# BOUCHAUD_C32_DEUX_VERDICTS
#
# Separer capacite et performance etait juste, mais incomplet : les lignes
# `_PERF` n'etaient lues par PERSONNE. Un verdict que rien ne consulte est
# decoratif, et une regression de performance repassait inapercue.
#
# Le resultat est publie a part et, dans le travail de CI qui pose
# `BO_SMOKE_PERF_BLOQUANT=1`, il bloque. Ailleurs il informe : une machine
# lente n'est pas une machine cassee, mais elle doit se voir.
# ====================================================================
# La logique vit dans `verifie_ladybird_perf.sh`, qui est le verdict autoritaire
# et porte son PROPRE statut de CI. Ici elle n'informe que le lecteur du banc :
# `BO_SMOKE_PERF_BLOQUANT=1` reste honore pour les appelants qui s'en servent,
# mais la CI ne depend plus de cette variable pour voir une regression.
if tools/ci/verifie_ladybird_perf.sh "$LOG"; then
  :
elif [ "$PERF_BLOQUANT" = 1 ]; then
  exit 1
else
  echo "  (verdict de performance non bloquant ici ; voir le travail de CI dedie)"
fi

# ====================================================================
# LES PREUVES, EN FIN DE SORTIE
#
# BOUCHAUD_C53_LISIBLE_DANS_LA_CI
#
# Un journal serie de cinq mille lignes est un artefact, pas un rapport. Les
# outils qui lisent la CI n'en voient que la fin -- et c'est precisement la que
# les lignes qui decident manquaient. Les republier ici coute trois `grep` et
# evite de telecharger l'artefact pour repondre a « la mire a-t-elle ete
# capturee » ou « pourquoi la session s'est-elle arretee ».
# ====================================================================
echo
echo "== preuves du demarrage a froid =="
# `[^\r]*` ETAIT UN PIEGE, ET IL A COUTE UN RUN.
#
# Dans une expression reguliere etendue, `\r` a l'interieur d'une classe ne
# designe PAS un retour chariot : il vaut « ni backslash ni r ». Le motif
# coupait donc chaque ligne au premier `r` rencontre, et le bloc de preuves du
# run 35888970521 a rendu :
#
#     BACKING_PROBE path=/bo-navigateu
#     FAULT_FILE_BREAKDOWN t=353624 pid=15 sou
#     FAULT_WAIT count=0 total_us=0 wo
#
# Les controles `source=` et `faults=` etaient impossibles sur ce journal. Le
# meme piege avait deja ete corrige dans le balayage de tranche ; il restait
# ici. `.*` suffit, et `tr -d` retire les retours chariot pour de vrai.
for motif in \
    'BACKING_PROBE .*' \
    'JS_CONSOLE log HOST_SURFACE_MIRE_[A-Z]+ .*' \
    'GUI_COMPOSITION_NAVIGATEUR .*' \
    'BOUCHAUD_SESSION_FIN .*' \
    'BOUCHAUD_SYSTEM_EXIT .*' \
    'FAULT_FILE_BREAKDOWN .*' \
    'FAULT_FILE_SNAPSHOT .*' \
    'CPU_CUMUL .*' \
    'SYSCALL_TEMPS .*' \
    'CACHE_BALAYAGE .*' \
    'FAULT_REPRISE .*' \
    'BACKING_DISK_GLOBAL .*' \
    'BACKING_DISK_DECOMP .*' \
    'ATA_CONTROLEUR .*' \
    'ATA_DMA .*' \
    'BACKING_MEMORY_GLOBAL .*' \
    'CLEAN_PAGE_CACHE_GLOBAL .*' \
    'FAULT_WAIT .*'
do
    grep -aoE "$motif" "$LOG" 2>/dev/null | tr -d '\r' | awk '!vu[$0]++' | tail -10 \
        | sed 's/^/  /' || true
done
echo "  (une famille absente ci-dessus n'a pas ete emise par ce noyau)"

# Qui lit le disque : le dernier releve ENTIER de BACKING_DISK_ATTRIB, joint
# aux images (PERF_EXEC_PRET) et aux chemins (BACKING_PROBE). `tail -10` ne
# convient pas ici : un releve fait une ligne par couple (pid, fichier).
# BOUCHAUD_DMA32_V1 -- QUEL CHEMIN DISQUE A SERVI CE RUN ?
#
# Le run #371 a ete lu comme « apres DMA » alors que son journal portait
# `ATA_DMA indisponible raison=adresses-hors-contraintes` et `lots_dma=0` :
# tout en PIO. Une mesure n'est « apres DMA » que si le journal le PROUVE :
# dma_pret=1, lots_dma > 0, et aucune desactivation. Sinon elle est PIO, et
# le resume le dit en toutes lettres. Informatif : le repli PIO est un
# fonctionnement legitime, il ne fait pas echouer le smoke.
echo
echo "== chemin disque =="
python3 - "$LOG" <<'PY' | sed 's/^/  /' || true
import re, sys
texte = open(sys.argv[1], "rb").read().decode("latin-1").replace("\r", "")
lignes = re.findall(r"ATA_CONTROLEUR [^\n\x1b]*", texte)
desactive = re.findall(r"ATA_DMA indisponible raison=\S+", texte)
if not lignes:
    print("LADYBIRD_DISQUE_MODE inconnu -- aucune ligne ATA_CONTROLEUR")
    sys.exit(0)
champs = dict(re.findall(r"(\w+)=(\d+)", lignes[-1]))
pret, lots, replis = (int(champs.get(k, 0)) for k in ("dma_pret", "lots_dma", "replis_pio"))
mode = "dma" if pret == 1 and lots > 0 and not desactive else "pio"
print(f"LADYBIRD_DISQUE_MODE {mode} dma_pret={pret} lots_dma={lots} replis_pio={replis} "
      f"desactivation={desactive[0].split('=')[1] if desactive else 'aucune'}")
PY

echo
echo "== lectures disque, par service et par fichier =="
python3 tools/ci/attribue-lectures-disque.py "$LOG" 2>&1 | sed 's/^/  /' || true

echo
echo "== les six services, cote a cote =="
python3 tools/ci/analyse-demarrage.py "$LOG" 2>/dev/null \
    | sed -n '/six services/,/^$/p' | head -12 || true

# BOUCHAUD_VIRTIO_GPU_2D_V1 : en mode virtio, que ce soit BIEN le scanout
# virtio-gpu qui ait presente, sans jamais abandonner ni echouer.
if [ "$AFFICHAGE" = virtio ]; then
    echo
    echo "== affichage virtio-gpu =="
    sed -E 's/\x1b\[[0-9;]*m//g' "$LOG" \
        | grep -aE 'BOUCHAUD_VIRTIO_GPU_SCANOUT_ACTIF|VIRTIO_GPU_SCANOUT|\[GUI-VIRTIO-GPU\]' \
        | tail -4 | sed 's/^/  /' || true
    if ! grep -aq 'BOUCHAUD_VIRTIO_GPU_SCANOUT_ACTIF' "$LOG"; then
        echo "LADYBIRD_VIRTIO_ECHEC le scanout virtio-gpu n'a jamais ete actif" >&2
        exit 1
    fi
    if grep -aq 'VIRTIO_GPU_SCANOUT_ABANDON' "$LOG"; then
        echo "LADYBIRD_VIRTIO_ECHEC le scanout virtio-gpu a abandonne" >&2
        exit 1
    fi
    derniere=$(sed -E 's/\x1b\[[0-9;]*m//g' "$LOG" \
        | grep -aoE '\[GUI-VIRTIO-GPU\] presents_ok=[0-9]+ presents_echec=[0-9]+ pixels_transferes=[0-9]+ ns_total=[0-9]+ us_par_present=[0-9]+' \
        | tail -1 || true)
    if ! echo "$derniere" | grep -qE 'presents_ok=[1-9][0-9]* presents_echec=0 '; then
        echo "LADYBIRD_VIRTIO_ECHEC presentations : ${derniere:-aucun releve [GUI-VIRTIO-GPU]}" >&2
        exit 1
    fi
    echo "LADYBIRD_VIRTIO_OK $derniere"
fi

# BOUCHAUD_GUI_SURFACE_DEUX_TAMPONS_V1 : sous `BO_SMOKE_SURFACE=double`, le
# contrat a deux tampons doit etre retenu par le noyau ET par le chrome, et le
# chrome doit avoir recu des liberations (sinon il aurait peint sans jamais
# changer de tampon -- ou se serait fige).
if [ "${BO_SMOKE_SURFACE:-}" = double ]; then
    echo
    echo "== contrat de surface a deux tampons =="
    propre=$(sed -E 's/\x1b\[[0-9;]*m//g' "$LOG")
    grep -aE 'GUI_SURFACE_CONTRAT|\[LB:UI\] tampons|M11_RENDER_STATS' <<< "$propre" | tail -4 | sed 's/^/  /' || true
    # Le bit 0 de `capacites` (tampons multiples) doit etre annonce ; les autres bits
    # (0x2 : onglets, depuis ddbf3353) sont d'autres capacites, sans rapport avec ce contrat.
    if ! grep -aqE 'GUI_SURFACE_CONTRAT pid=[0-9]+ offerts=2 capacites=0x[0-9a-f]*[13579bdf] tampons=2' <<< "$propre"; then
        echo "LADYBIRD_SURFACE_ECHEC le noyau n'a pas retenu deux tampons" >&2
        exit 1
    fi
    if ! grep -aqE '\[LB:UI\] tampons offerts=2 retenus=2' <<< "$propre"; then
        echo "LADYBIRD_SURFACE_ECHEC le chrome n'a pas retenu deux tampons" >&2
        exit 1
    fi
    stats=$(grep -aoE 'M11_RENDER_STATS .* tampons=2 liberations=[0-9]+ attentes=[0-9]+ rejeu_px=[0-9]+' <<< "$propre" | tail -1 || true)
    if ! grep -qE 'liberations=[1-9][0-9]* ' <<< "$stats"; then
        echo "LADYBIRD_SURFACE_ECHEC aucune liberation recue par le chrome (${stats:-aucun releve})" >&2
        exit 1
    fi
    echo "LADYBIRD_SURFACE_DOUBLE_OK $stats"
fi

# BOUCHAUD_P13_VERDICT_CONVERGENCE
python3 tools/ci/ladybird_runtime_verdict.py "$LOG" \
    --surface "$MIRE_VERDICT" \
    --json-out "convergence-browser-host${SUFFIXE}.json"
# BOUCHAUD_DRAIN_MESURE_V1 : voir run_ladybird_endurance.sh.
awk '{ gsub(/\x1b\[[0-9;]*m/, "") } match($0, /M9_BODY_DRAIN_DONE total=[0-9]+ deja_livre=[0-9]+ recupere=[0-9]+/) { s = substr($0, RSTART, RLENGTH); sub(/.*recupere=/, "", s); n++; if (s + 0 > 0) { k++; o += s } } END { printf "  DRAIN_MESURE drains=%d recupere_non_nul=%d octets_recuperes=%d\n", n, k, o }' "$LOG"
if [[ ${BO_SMOKE_CANVAS_TRANSFERTS:-0} == 1 ]]; then
  for preuve in 'CANVAS_TRANSFERTS_OK lectures=48 ms=' 'CANVAS_BORDS_OK' 'CANVAS_DEPOTS_OK partiels=24 hors_cadre=1 ms='; do
    grep -aEq "\[LB:JS\] onglet=[0-9]+ log $preuve" "$LOG" || { echo "LADYBIRD_CANVAS_ECHEC preuve=$preuve"; exit 1; }
  done
  if grep -aEq '\[LB:JS\] onglet=[0-9]+ log CANVAS_TRANSFERTS_ECHEC ' "$LOG"; then
    echo "LADYBIRD_CANVAS_ECHEC pixels"
    exit 1
  fi
fi
echo LADYBIRD_BROWSER_HOST_OK
