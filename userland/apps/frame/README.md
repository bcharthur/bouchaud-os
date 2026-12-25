# Fonds d'écran : le portage de frame-rust

[frame-rust](https://github.com/aliumutidiz/frame-rust) (GPL-3.0-only), au commit fixé dans `construit.sh`, est l'application **Fonds d'écran** du Dock : bibliothèque, découverte, téléchargement, essai sur le bureau, import, réglages.

| Programme | Rôle |
|---|---|
| `frame-ui` | L'application. Sa page, servie sur `127.0.0.1`, s'affiche dans une fenêtre de Nautile sans barre d'adresse. |
| `frame-fond` | Le lecteur, ring 3. Il dessine le fond par la carte graphique (OpenGL ; vidéos décodées par libmpv, converties en couleurs par la carte) dans la surface que le bureau lui prête. |
| `frame-tools` | L'outil d'import de frame-rust. |
| `lance.c` | `/bin/fond-frame` et `/bin/fonds-ecran` : préparent les dossiers et le français, puis abandonnent les droits du système. |

**Ce qui marche** : images, GIF, vidéos (H.264, H.265, AV1, VP9), scènes au format Wallpaper Engine ; sources Wallhaven, NASA, Wikimedia, MotionBGs et Wallsflow.

**Au démarrage** : le moteur du fond démarre avant le bureau et le bureau l'attend : la première image visible est déjà en mouvement. Si le moteur tarde, le bureau montre l'image gardée au tour précédent (`premiere-image`), et la vidéo repart d'elle.

**Effets vivants** : chaque nouveau fond, image ou vidéo, est animé tout seul. Un petit réseau de neurones (`src/voit.rs`, calculé sur le processeur, sans réseau ni envoi) repère l'eau, les chutes, le ciel, le feuillage, le sol et les objets ; `src/vivant.wgsl` fait onduler et scintiller l'eau, descendre les chutes, glisser les nuages, balancer les feuilles et rayonner la lumière. Les bâtiments et les personnes ne sont pas déformés. Une vidéo est relue quand le plan change. Le curseur « Effets vivants » les règle fond par fond, de 0 à 200 %. Un fond où rien n'est reconnu ne reçoit qu'un léger relief.

**Sous la souris** : les scènes la reçoivent ; une image ou une vidéo n'y réagit pas.

**Ce qui manque, et que l'application cache** : le son des fonds, les fonds en page web, Musique, YouTube, le Workshop de Steam (il se télécharge avec Wallpaper Engine), les règles par application et les raccourcis globaux.

**Changements apportés à frame-rust** (`portage/`, posés par `applique.py`) : OpenGL au lieu de Vulkan ; `wry`, `tao` et le bureau remplacés par de petites bibliothèques du même nom, qui parlent à Bouchaud OS ; traduction française (`fr.txt`) ; Pango retiré.

**Construire** : `./construit.sh DOSSIER` (Docker), puis `BOUCHAUD_FRAME=DOSSIER` pour l'assemblage de l'image. Sans lui, sans carte graphique ou si le lecteur s'arrête, le bureau peint son propre fond.

**Le modèle** : EfficientViT-Seg B1 (MIT Han Lab, poids sous Apache-2.0, entraîné sur ADE20K). `construit.sh` le télécharge à une empreinte fixée ; `vision/exporte.py` le réduit à 5 Mo (`vision.bin`).

**Licence.** Ce dossier et ses programmes sont sous GPL-3.0-only, comme frame-rust. Ils sont séparés du reste de Bouchaud OS, qui garde sa licence. `fonds/carene`, le fond d'une installation neuve, est une scène originale : la photo « Cosmic Cliffs » de la nébuleuse de la Carène, télescope James Webb — crédit NASA, ESA, CSA, STScI ([carina_nebula](https://images.nasa.gov/details/carina_nebula)) — mise en relief sous la souris (`fonds/carene.py` refait ses textures). Les fonds téléchargés appartiennent à leurs auteurs.
