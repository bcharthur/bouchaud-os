# Canvas2D et composition à deux tampons

La référence de cette série est `23a4c593c1fdc0ce7f8adb45e4a3699d26b8e04c`. Le navigateur de référence et le candidat exécutent le même JavaScript dans Bouchaud OS. Le banc utilise QEMU 10.2.1, quatre vCPU TCG, Venus dans l’invité et Lavapipe dans WSL. La qualification physique reste ouverte.

Sur trois paires de démarrages à froid, la médiane des 48 relectures de 8 × 8 passe de **3 659,1 à 21,8 ms**. Pour les 24 dépôts partiels suivis d’un dépôt hors cadre et de la lecture de contrôle, elle passe de **2 564,6 à 1 726,5 ms**. Les trois candidats et les trois témoins affichent 4 608 pixels rouges, 4 096 verts et 8 704 bleus sur la mire. [Relevés de chaque démarrage](transferts-wsl.tsv)

Le démarrage avec rendu CPU dans le même paquet donne 20,1 ms pour les lectures et 64,7 ms pour les dépôts, avec les mêmes couleurs et 110 libérations. Sur cet hôte logiciel, le coût du chemin Venus reste visible.

## Du GPU vers ImageData

`getImageData` peut réutiliser le dernier rectangle lu par la connexion WebContent. Le cache conserve au plus un bitmap partagé de 16 Kio par connexion. Chaque appel produit sa propre matrice JavaScript. Le contrôle d’origine précède la lecture. Les consommateurs susceptibles de modifier le bitmap et les appels WebGL conservent des résultats indépendants.

Avant la lecture, WebContent vide le flux de commandes. Toute écriture envoyée au canvas concerné invalide le rectangle. Une présentation seule préserve les pixels. Une destruction de contexte ou une perte du lien libère la référence. Le compositeur ne retourne un bitmap que si Skia a effectivement copié les pixels demandés.

L’épreuve modifie le résultat JavaScript entre deux appels, peint à nouveau dans le canvas, change de rectangle, copie entre deux canvas et redimensionne la source. Elle vérifie aussi les marges transparentes d’une lecture débordant en haut à gauche et en bas à droite. Les deux extrémités du domaine signé de l’API sont aussi vérifiées. Le témoin étire les pixels bleus jusque dans la marge et échoue sur ce nouveau contrôle après avoir passé la mire et la convergence du navigateur.

## D’ImageData vers le compositeur

Pour `putImageData`, WebContent intersecte le rectangle source avec le bitmap puis la destination avec le canvas, dans des coordonnées signées sur 64 bits. Il place seulement les pixels visibles dans le bitmap partagé envoyé par descripteur. Il prend la copie pendant l’appel, avant que JavaScript puisse modifier à nouveau le tableau. Une destination entièrement extérieure termine l’opération après validation du tampon source.

L’épreuve enregistre 24 dépôts d’une image de 512 × 256 sur un canvas de 17 × 19 avec un décalage de (−505, −250), puis un dépôt hors cadre. Seuls 7 × 6 pixels peuvent apparaître à chaque dépôt partiel. Le test contrôle la dernière valeur enregistrée, le remplacement d’un pixel opaque par un pixel transparent, la conservation du fond extérieur, un rectangle sale de dimensions négatives et la destruction du contenu au redimensionnement.

Les deux démarrages instrumentés comptent les appels dans leurs processus respectifs. Les octets des dépôts mesurent la charge utile des bitmaps destinés à l’IPC. Les quatre lectures restantes portent sur des états ou des régions effectivement redemandés après invalidation.

| Compteur sur la fixture complète | Référence | Candidat |
| --- | ---: | ---: |
| Appels Skia à `readPixels` pour le rectangle de 8 × 8 à (4, 5) | 52 | 4 |
| Pixels lus pour cette zone, en octets BGRA | 13 312 | 1 024 |
| Bitmaps de 512 × 256 préparés pour les dépôts | 25 | 0 |
| Bitmaps de 7 × 6 préparés pour les dépôts | 1 | 25 |
| Charge utile totale de ces bitmaps | 13 107 368 octets | 4 200 octets |

Le dernier dépôt avec un rectangle sale négatif compte dans les deux colonnes. Il intervient après la mesure de durée. [Sonde Skia](temoin-lectures-canvas.cpp) · [Sonde WebContent](temoin-depots-canvas.cpp)

## Textures et tampons de fenêtre

Lorsqu’un segment Canvas2D dessine et publie dans la même opération synchrone, le registre relâche son ancienne image avant la première écriture. Un lecteur qui possède encore un `sk_sp<SkImage>` conserve sa référence. Un segment qui diffère la présentation maintient l’image publiée. Le banc suit l’identité de la texture Ganesh sur 48 dessins de 16 × 16. Il conserve l’image de la trame 24 pendant les trames suivantes, retire le canvas du registre et vérifie les pixels de cette image après leur réutilisation pour composer.

Le banc relève **48 changements de texture** avec l’ancienne politique et **un** avec la libération avant dessin. Ce changement correspond au lecteur qui conserve la trame 24. Huit exécutions par politique, en ordre alterné, donnent 62,64 et 28,34 ms en médiane jusqu’à la lecture de contrôle incluse. Avant cette lecture, la composition a produit les 48 images sans appel à la surcharge instrumentée de `readPixels`. La couche Khronos a été chargée dans l’instance et le périphérique sur un passage supplémentaire, y compris le scénario de reprise après échec d’une lecture partielle. Aucune erreur de validation n’a été signalée. [Relevés des textures](textures-wsl.tsv)

Le chrome soustrait la zone qui va être repeinte du rectangle de retard du tampon arrière. Il copie les bandes restantes une seule fois, y compris lors de la première utilisation du tampon. Les annonces manquées gardent le tampon en cours de préparation. Le test de soustraction vérifie les 5 184 combinaisons de position et de dimensions sur un rectangle de 5 × 5, en plus des 200 séquences aléatoires de changements et d’annonces.

| Rejeu face-arrière, 240 trames de 960 × 640 | Référence | Candidat |
| --- | ---: | ---: |
| Page sous une barre fixe de 36 pixels | 2 457 600 octets | 138 240 octets |
| Rectangle de page décalé alternativement d’une colonne | 553 890 272 octets | 715 664 octets |

Chaque surface publiée est comparée intégralement à une surface de référence à chaque trame. [Banc avec les deux scénarios](mesure-defilement.cpp)

## Reproduire

Construire la recette Vulkan pour chaque révision et conserver les répertoires de binaires. Utiliser le même noyau `banc-gpu-venus`, le même sysroot invité et un serveur X11 pour les deux versions. La fixture et le lanceur doivent provenir de la version qui contient le nouveau scénario, y compris pour mesurer l’ancien navigateur. Le scénario `cpu` utilise les mêmes binaires avec le repli de rendu. [Construction et préparation du sysroot](README.md) · [JavaScript de qualification](../../../tools/ladybird/test-canvas-transferts.js)

```bash
BOUCHAUD_P10_GPU_VULKAN=1 BO_JOBS=5 bash tools/ladybird/native-browser-final.sh --cible
VK_DRIVER_FILES=/usr/share/vulkan/icd.d/lvp_icd.json \
  bash tools/ladybird/test-vulkan-surfaces.sh third_party/build-ladybird-browser-bouchaud-vulkan/bin/BouchaudSurfaceTest

cp "$BOOTIMAGE" "$REPERTOIRE/boot-copie.bin"
BO_SMOKE_CANVAS_TRANSFERTS=1 BO_SMOKE_SURFACE=double BO_SMOKE_ACCEL=tcg \
  BO_SMOKE_AFFICHAGE=venus BO_SMOKE_SKIA_BACKEND=vulkan BO_SMOKE_SKIA_PARTIAL_READBACK=1 \
  BO_SMOKE_EXIGE_RENDU_SKIA=1 BO_SMOKE_VENUS_SYSROOT="$SYSROOT" BO_SMOKE_SUFFIXE=-canvas \
  tools/ci/run_ladybird_browser_host.sh "$REPERTOIRE/boot-copie.bin" "$NAVIGATEUR"
```

Pour compter indépendamment les transferts, prendre une copie du paquet et y installer les deux témoins ci-dessous. Ils sont reliés aux objets Ninja de la révision mesurée. Le premier observe le véritable `SkSurface::readPixels` sur la zone de 8 × 8 à (4, 5). Le second mesure les bitmaps partageables de 512 × 256 et de 7 × 6 créés par WebContent. Un démarrage supplémentaire avec ces témoins fournit les compteurs. Les durées proviennent des binaires de livraison.

```bash
d=docs/ladybird/gpu-fabric-391
python3 "$d/sonde-lectures.py" "$BUILD" "$COPIE/Compositor.sonde"
python3 "$d/sonde-lectures.py" --depots "$BUILD" "$COPIE/WebContent.sonde"
mv "$COPIE/Compositor.sonde" "$COPIE/Compositor"
mv "$COPIE/WebContent.sonde" "$COPIE/WebContent"
```

## Artefact de référence exécuté

GitHub Actions a construit le SHA `23a4c593c1fdc0ce7f8adb45e4a3699d26b8e04c`. L’archive 15312163415 téléchargée compte 499 782 228 octets. Son SHA-256 est `03ad5310d98d61069a4ccb0e1fc3e4c5de594a04b99abedc3bc99fc52bf40b1f`. Le tar intérieur a passé sa vérification SHA-256 (`0c767a1666dd5e5ea9033136d481f6de033bc2381d1d9d736fc560c40a9c762c`). [Compilation Vulkan et artefacts](https://github.com/bcharthur/bouchaud-os/actions/runs/46259207994)

Les sept ELF extraits utilisent l’interpréteur x86-64. Le compositeur dépend de `libvulkan.so.1`. Dans une VM TCG/Venus avec Lavapipe, ces binaires ont passé la mire (4 608 pixels rouges, 4 096 verts, 8 704 bleus), le défilement, l’audio, les workers et la convergence des onze codecs. Le chrome a signalé deux tampons, 78 libérations et aucune attente. Le verdict final est `LADYBIRD_BROWSER_HOST_OK`.
