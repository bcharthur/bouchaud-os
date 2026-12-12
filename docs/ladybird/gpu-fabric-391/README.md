# Mesures GPU Fabric sous WSL

La série suivante mesure les lectures et dépôts Canvas2D, la réutilisation des textures GPU et la recopie des zones de défilement qui se chevauchent. [Résultats et reproduction](transferts-canvas.md)

Le 29 novembre 2026, le banc a tourné sur Ubuntu 26.04 sous WSL2, avec Clang 20.1.8, le loader Vulkan 1.4.350, le pilote logiciel Lavapipe et le port Navigateur épinglé à `cdfe5f858eb5fc64a8d9d3fcc247d71b03fbd1f6`.

## Lectures des tampons du compositeur

Le banc utilise `BackingStoreManager`, `PaintingSurface` et les bitmaps exportés par `SharedImageBuffer`. Deux fenêtres successives de 641 × 480 et 800 × 480 reçoivent chacune 120 trames. Les deux tampons alternent. Les dommages combinent de petites mises à jour, des trames sans changement et une réécriture complète toutes les 30 trames. Le banc compare chaque ligne publiée à une image témoin indépendante. Il intercepte la surcharge SkPixmap de `SkSurface::readPixels` à l’édition de liens de l’exécutable de test.

| WSL, lecture partielle activée | Appels pour 240 trames | Octets transférés | Soumission et lecture, médiane |
| --- | ---: | ---: | ---: |
| Avant, `55d2727e` | 240 | 155 072 640 | 159,49 ms |
| Après, `ad1a76f` | 144 | 22 270 080 | 141,50 ms |

Le scénario, les bibliothèques, les options Clang et le pilote étaient identiques dans les deux bras. Pour le bras initial, le test attendait une lecture complète sur un dommage vide, conformément au comportement de cette révision. Les quatre paires ont alterné l’ordre de passage pendant une compilation en arrière-plan. Les durées cumulent la soumission synchrone et la lecture sur 240 trames. Elles excluent le dessin et la vérification des pixels. [Relevés individuels](lectures-wsl.tsv)

## Copies du chrome pendant le défilement

Le client de la surface à deux tampons a composé 240 trames de 960 × 640 avec une barre fixe de 36 pixels. Après une première peinture complète, le banc repeint la page entière à chaque trame, rend l’ancienne face et vérifie chaque pixel publié, barre comprise. Avec l’en-tête de `55d2727e`, le client a recopié 554 465 280 octets de la face vers l’arrière. Avec celui de `052aa39`, il en a recopié 2 457 600, soit une seule initialisation intégrale. Cette mesure compte uniquement le rejeu entre tampons. [Source du banc](mesure-defilement.cpp)

```bash
c++ -O2 -std=c++20 -Itools/ladybird/chrome docs/ladybird/gpu-fabric-391/mesure-defilement.cpp -o /tmp/mesure-defilement
/tmp/mesure-defilement
```

## Exécution sous Bouchaud OS

QEMU 10.2.1 en TCG, deux vCPU, noyau construit avec `banc-gpu-venus`. L’ICD Mesa de l’invité a ouvert `/dev/dri/renderD128` et utilisé Venus avec Lavapipe sur l’hôte. Les quatre processus du banc de surfaces se sont terminés avec le code 0.

| Mode, 240 trames par processus | Appels | Octets transférés |
| --- | ---: | ---: |
| Vulkan, lectures complètes | 240 | 332 006 400 |
| Vulkan, lectures partielles | 144 | 22 270 080 |
| Vulkan, deux échecs de sous-rectangle injectés dans la sonde | 146 | 25 034 880 |
| CPU après échec de création du contexte Vulkan | 0 | 0 |

Le même banc a publié deux instantanés Canvas successifs, rouge puis vert. Après libération de la surface source et retrait du registre, le compositeur a échantillonné les deux couleurs attendues. L’instrumentation a compté zéro appel à la surcharge mesurée de `readPixels` pendant cette publication et cette composition. Le même test sous Linux avec la couche Khronos de validation Vulkan a terminé sans erreur de validation.

Dans un démarrage distinct, la sonde Skia a vérifié 1 024 pixels RGBA, puis présenté la mire au bureau Bouchaud. La capture X11 contient les 2 500 pixels exacts exigés dans le carré affiché à 64 × 64. [Capture du bureau invité](mire-venus.png)

Le banc de déchirure en TCG/SMP2 a validé quatre tours. La médiane du témoin à un tampon était de 258 compositions mixtes. À deux tampons, le banc en a observé zéro, avec 99,0 lectures/s contre 104,3 pour le témoin. Les résultats WSL couvrent un GPU virtuel avec rendu logiciel hôte. La qualification physique native reste à réaliser.

## Navigateur complet

La construction `84a9a56d` a produit les sept exécutables du profil Vulkan et l’exécutable multi-appels. Les sept contiennent un segment ELF `INTERP`. Le compositeur déclare `libvulkan.so.1` dans ses dépendances. La charge utile occupe 1 366 829 934 octets. Le SHA-256 du compositeur livré est `6c10f443e1e4b65745151c4861276fb66af79187f5a71ae1dcdfc3eac47abbc9`.

Les trois paires CPU/Vulkan ont démarré à froid, avec le même noyau, les mêmes exécutables, le même rootfs et la même page. Les six smokes ont terminé avec le code 0. Chaque bras a négocié deux tampons, reçu leurs libérations, décodé les onze formats, exécuté JavaScript et les workers HTTP et blob, puis relié la molette à une nouvelle trame. Le test a coupé le lien du compositeur et observé la reprise de la présentation. Chaque capture de 1120 × 720 contient 4 608 pixels rouges, 4 096 verts et 8 704 bleus. Les trois bras Vulkan ont confirmé la première trame GPU et au moins une lecture de sous-rectangle. [Capture HTML](ladybird-html-venus.png) · [Relevés par démarrage](navigation.tsv) · [Marqueurs et verdicts](verdicts-navigation.txt)

| Même révision, trois démarrages par mode | Première trame depuis l’amorçage, médiane | Présentation du chrome, moyenne sur les 16 premières trames puis médiane des trois passages |
| --- | ---: | ---: |
| CPU | 6,286 s | 5,028 ms |
| Vulkan avec lectures partielles | 8,333 s | 5,340 ms |

Une première campagne a perdu son serveur X11 pendant le quatrième démarrage. Trois bras avaient réussi. Le bras interrompu et les deux suivants ont échoué. Le tableau porte sur la campagne suivante, relancée intégralement avec le serveur X11 sous la supervision du banc. Les horodatages de première trame proviennent de `[LB:FRAME] seq=1 t=` sur l’horloge monotone invitée. Le coût de présentation provient de `[LB:PERF] trames=16`. La zone peinte peut varier avec le calendrier des workers et du compositeur.

### Même backend, deux révisions

Les trois paires suivantes utilisent Vulkan, deux tampons et la lecture complète dans les deux bras. L’ordre de passage alterne. Les six smokes ont terminé avec le code 0.

| Médianes de trois démarrages | Première trame | Présentation du chrome sur les 16 premières trames |
| --- | ---: | ---: |
| Avant, `55d2727e` | 8,384 s | 5,267 ms |
| Après, `84a9a56d` | 8,177 s | 5,383 ms |

La première trame a gagné 207 ms dans ces trois paires et le temps moyen de présentation a augmenté de 116 µs. Le nombre et la surface des dommages varient entre démarrages. Sur cet échantillon, le gain déterministe porte sur les octets transférés dans les bancs à dommages imposés. Le SHA-256 du noyau utilisé dans les douze démarrages est `55e149d02b1d5c50921bd4d85eae2831a9d84ec124680f2e375e016596856756`.

### Échec d’une lecture complète dans le navigateur

Un dernier démarrage utilise une copie du compositeur, rééditée avec un témoin de panne au lien. Il refuse la première lecture de fenêtre d’au moins 1000 × 500 et trace l’appel à `ContextState::disable_gpu_publication`. La lecture de 1534 × 794 a échoué. Le contexte est passé à la publication CPU, la mire HTML est apparue, la molette a produit une nouvelle trame et le lien du compositeur a repris. Le même smoke strict a rendu le code 1 avec `raison=readback_skia`, comme attendu pour une lecture GPU défaillante. Le témoin appartient uniquement à ce démarrage. [Code du témoin](temoin-echec.cpp) · [Marqueurs de reprise](verdicts-navigation.txt)

### Non-régression

Les 218 garde-fous d’architecture ont réussi. Le banc hôte du chrome a comparé les pixels de 200 séquences de trames, y compris des annonces abandonnées. Les 59 tests de dommages, 78 tests des interfaces d’affichage et des tampons, et 81 tests des analyseurs Navigateur ont réussi.

## Rejouer le contrôle de surfaces

Depuis la racine du dépôt, le workflow Vulkan construit le navigateur et la cible de test dans le même graphe CMake. Sur Ubuntu, choisir le manifeste Lavapipe installé par Mesa.

```bash
BOUCHAUD_P10_GPU_VULKAN=1 BO_JOBS=5 bash tools/ladybird/native-browser-final.sh --cible
icds=(/usr/share/vulkan/icd.d/lvp_icd*.json)
VK_DRIVER_FILES="${icds[0]}" bash tools/ladybird/test-vulkan-surfaces.sh \
  third_party/build-ladybird-browser-bouchaud-vulkan/bin/BouchaudSurfaceTest
```

## Rejouer la navigation sous WSL

Sur l’hôte x86-64 Ubuntu 26.04 du relevé, Mesa fournit le pilote invité dans `libvulkan_virtio.so` et le pilote hôte dans `lvp_icd.json`. La construction Vulkan fournit le loader lié au navigateur. Pour réunir les dépendances ELF dans un dossier invité neuf, utiliser Bash depuis la racine du dépôt.

```bash
set -euo pipefail
natif="$PWD/third_party/native-browser-bouchaud-vulkan"
vcpkg_lib="$PWD/third_party/vcpkg-browser-installed/x64-linux/lib"
rootfs="$PWD/target/rootfs-ladybird-venus"
mkdir "$rootfs"
mkdir "$rootfs/lib" "$rootfs/lib64"
cp -L "$vcpkg_lib/libvulkan.so.1" /usr/lib/x86_64-linux-gnu/libvulkan_virtio.so "$rootfs/lib/"
cp -L /lib64/ld-linux-x86-64.so.2 "$rootfs/lib64/"
cp /usr/share/vulkan/icd.d/virtio_icd.json "$rootfs/venus.json"
for elf in "$natif"/{BouchaudBrowserHost,WebContent,RequestServer,ImageDecoder,WebWorker,Compositor,WebDriver} "$rootfs"/lib/*; do
    deps=$(LD_LIBRARY_PATH="$vcpkg_lib" ldd "$elf")
    if [[ $deps == *"not found"* ]]; then echo "$deps" >&2; exit 1; fi
    awk '$2 == "=>" && $3 ~ /^\// {print $1, $3}' <<< "$deps"
done | sort -u | while read -r nom chemin; do
    cp -L "$chemin" "$rootfs/lib/$nom"
done
```

La campagne utilise un affichage X11 isolé de 1600 × 1000, QEMU 10.2.1 avec Venus, quatre vCPU TCG et 8 Gio de mémoire invitée. Le lanceur préserve son image d’amorçage et exige un nouveau dossier de résultats. `DISPLAY` et `XAUTHORITY` désignent le serveur X11 du banc.

```bash
cargo bootimage --features banc-gpu-venus
export SDL_VIDEODRIVER=x11 GDK_BACKEND=x11 LIBGL_ALWAYS_SOFTWARE=1
export VK_DRIVER_FILES=/usr/share/vulkan/icd.d/lvp_icd.json
BO_SMOKE_ACCEL=tcg BO_SMOKE_SURFACE=double BO_SMOKE_SKIA_PARTIAL_READBACK=1 \
  tools/ci/run_ladybird_skia_ab.sh target/x86_64-bouchaud_os/debug/bootimage-bouchaud-os.bin \
  "$natif" "$rootfs" target/resultats-ladybird-venus 3
```

## Textures de fenêtre du bureau Atelier

Le pilote encode les groupes de pages contiguës directement dans le tampon DMA du périphérique. Il économise une allocation de 32 Kio à la création d’une texture de fenêtre. Sur WSL x86-64, un banc hôte de 2 048 pages, épinglé au CPU 13, mesure 2 184 → 1 832 ns par liste contiguë et 4 050 → 2 688 ns par liste fragmentée (médianes ABBA de dix lots de 10 000 par bras). Le coût mesuré porte sur les descripteurs. Pour reproduire, placer le banc à côté du fichier `src/drivers/display/composition_gpu.rs` de chaque révision, compiler avec `rustc --edition=2021 -O`, ajouter `--cfg historique` pour `927ee97`, puis exécuter les binaires dans l’ordre ABBA. [Banc hôte](mesure-descripteurs.rs) · [Durées des lots](descripteurs-tcg-hote.tsv)

Sous QEMU 10.2.1 TCG SMP2 avec VirGL et llvmpipe, les deux noyaux passent la mire de 640 × 400 (254 934 pixels exacts, 1 066 blancs de l’animation, zéro pixel faux), l’occlusion DOOM et le repli 2D. L’A/B interne de composition réduit le temps de dessin CPU de 1 934,5 à 92,5 µs par trame sur le candidat. Entre les deux noyaux en VirGL, la présentation mesurée passe de 2 984,5 à 3 118 µs, avec 2 104,5 trames par intervalle de 30 s dans les deux cas. Le banc ne démontre pas de gain de cadence du bureau entre ces noyaux.

Au point de rattachement d’une texture déjà adossée aux pages du client, le noyau de banc demande au périphérique une seconde création du même identifiant. QEMU refuse cette commande par `ERR_INVALID_RESOURCE_ID`. Après le détachement confirmé, le noyau rend la référence partagée et détruit la ressource. Le bureau passe au CPU, reprend le GPU après 5 s et réutilise l’identifiant `0xb200`. Sa capture retrouve les mêmes 254 934 pixels exacts. Un premier témoin utilisant un contexte absent avait reçu un acquittement de QEMU malgré une erreur VirGL ultérieure. Le verdict de refus exige donc la réponse numérique 4611, les libérations, la reprise dans l’ordre et les pixels. [Lanceur et analyse de la mire](../../../tools/ci/run_gpu_composition.sh)

### Portabilité du témoin de refus (qualification à venir)

Les deux jobs GitHub du run 46271282494 emploient QEMU 8.2.2 : la création 3D dupliquée est acquittée malgré le retour d'erreur du renderer, contrairement au témoin local QEMU 10.2.1. Le code amont v8.2.2 de `virgl_cmd_set_scanout` contrôle explicitement l'identifiant de ressource avant de modifier le scanout. Le banc substitue donc, au même point d'acquisition, un SET_SCANOUT 1 × 1 avec l'identifiant réservé inexistant RESSOURCE_INCONNUE. Ce n'est pas un refus natif de CTX_ATTACH_RESOURCE, mais une réponse négative réelle du périphérique avant tout rattachement de la texture au contexte. Aucun acquittement incorrect de l'injection ne peut publier une texture non rattachée. Le contrat 4611, la restitution, le repli, la reprise, la réutilisation de l'identifiant et la vérification des pixels restent inchangés. Résultat TCG/KVM à établir sur le nouveau SHA.
