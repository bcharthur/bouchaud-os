# Atelier : le bureau et son design system

## 0. Le bureau en îlots (BOUCHAUD_ILOTS_V1)

L'interface vient de Smooth (`third_party/smooth/PROVENANCE.md`). Là où les sections suivantes
parlent d'une barre du haut, d'une photo de fond ou de DejaVu, celle-ci fait foi.

- **Une seule rangée, en bas** : processeur, mémoire, état (réseau, date, heure), pastille
  (application active, recherche), puis les applications. Rien n'est réservé en haut.
  Géométrie : `ilots.rs`, `dock.rs` ; bande commune : `disposition::ilots`.
- **La barre est un programme** (BOUCHAUD_SMOOTH_V1) : `/bin/smooth`, les vues d'origine de
  Smooth au-dessus de la bibliothèque `bo`. Le bureau lui envoie son état (`EtatBureau`, à
  chaque changement et une fois par seconde) ; elle rend une image et la place de ses îlots
  (`IlotsBureau`), que `src/gui/smooth.rs` borne à la bande. Le verre et les clics restent au
  bureau, visés d'après ces places. Morte, elle est relancée (cinq fois au plus) ; d'ici là, ou
  sans elle, la barre du noyau sert de repli. Clic droit sur une application : le menu de sa
  fenêtre. Preuve : `tools/ci/banc_smooth.py`, `userland/apps/smooth/tests/barre.rs`.
- **Deux panneaux** : la carte des applications (`lanceur.rs`) et les réglages rapides
  (`centre.rs`). Chacun sort de l'îlot qui l'ouvre.
- **Verre** : fond flouté et ravivé, teinte en dégradé, liseré blanc d'un pixel qui
  s'éteint vers le bas, ombre qui tombe de six pixels (`matiere.rs`, `ombre.rs`). Ce qu'une
  plaque peint tient dans `disposition::empreinte_verre`.
- **Mouvement** : des ressorts (`ressort.rs`), au plus critique en partant ; le mode réduit
  n'en garde aucun déplacement.
- **Couleur** : l'accent est tiré du fond d'écran, ou choisi (`couleur.rs`).
- **Police** : Selawik. **Symboles** : Fluent.

### Personnalisation (BOUCHAUD_PERSONNALISATION_V1)

`/bin/personnalisation-gui` (anneau 3) envoie « perso:clé=valeur » ; le bureau n'écoute que
ce programme, vérifie la valeur (`personnalisation.rs`), l'applique aussitôt et l'écrit une
seconde après le dernier geste dans `/home/atelier/.config/personnalisation`. L'état se lit
dans `/proc/bouchaud/personnalisation`. Épreuve : `tools/ci/banc_personnalisation.py`.

| Page | Choix |
|---|---|
| Apparence | clair ou sombre, couleur, fond d'écran |
| Verre | opacité, flou, ombres, reflet du bord, coins |
| Mouvement | mouvement des fenêtres, vitesse, souplesse, bond au lancement |
| Barre et bureau | loupe, processeur, mémoire, date, horloge et calendrier |
| Applications | celles de la barre, douze au plus, dans l'ordre d'ajout |

## 1. Cartographie du rendu existant

Tout le bureau est un **fil noyau** (`gui::window_manager`) qui compose par **dégâts** dans un double tampon logiciel (`drivers::display::bochs`, BGA 1280×720 en QEMU BIOS, GOP sur matériel). Il ne redessine que sur événement, et au plus `PERIODE_TRAME_MS` par seconde.

| Couche | Fichier | Rôle | Garde-fous / tests qui le lisent |
|---|---|---|---|
| Boucle, entrée, dégâts | `gui/window_manager.rs` (2 431 l.) | événements, focus/z-order, plan de scène, composition | ~15 `verifie-*.py` (entrée souris/clavier, réveil, présentation…) |
| Scène | `gui/scene.rs`, `gui/degats.rs`, `gui/transition.rs` | calques (`plein` / `transparent` / `avec_ombre`), culling, rectangles à invalider par mutation | `test_scene`, `test_degats`, `test_transitions` |
| Disposition | `gui/disposition.rs` | **définition unique** des bandes haute et basse, curseur, menu | `test_disposition`, `test_transitions` |
| Géométrie des fenêtres | `gui/windowing/*` | rendu (`WindowRenderGeometry`), test d'impact, rayon 10, titre 32 px, ombre 8 | `test_fenetrage`, `test_geometrie_arrondie` |
| Primitives | `gui/graphics.rs` | rectangles arrondis par segments, AA, `melange` | `test_anticrenelage`, `test_rendu` |
| Framebuffer | `gui/framebuffer.rs` → `bochs.rs` | `fill_rect_rgb`, `blend_rect_rgb` (mélange sur le tampon), `ligne_mut`, découpe | — |
| Texte | `gui/font.rs`, `polices.rs` | DejaVu via `fontdue`, glyphes en cache par (car., corps) | `test_texte` |
| Icônes | `gui/icones.rs`, `build.rs` | PNG convertis à la construction ; ceux des paquets par `bo-pkg` | `verifie-rendu-professionnel.py` |
| Peintres | `gui/widgets.rs` | fond, barre haute, icônes, fenêtres, dock, menu, curseur | `verifie-lien-reseau`, `verifie-chargement-unique`, `verifie-surface-tampons`, `tools/dev/verifie-v15.py` |
| Applications | `userland/apps/*` | aucune n'est dans le noyau ; leur palette est celle du bureau (`/proc/bouchaud/apparence`, `userland/libs/bo`) | `verifie-rendu-professionnel`, `verifie-fenetre-services` |
| Thème historique | `gui/theme/tokens.rs` | palette sombre (`COLOR_*`) utilisée par les applications | — |
| Clients ring 3 | `gui/client.rs`, `surface*.rs`, `protocole.rs` | navigateur Navigateur, surfaces partagées | `verifie-surface-tampons`, `verifie-protocole-gui` |

Ce qui contraint le design :
- **Une forme = une empreinte déclarée** : tout pixel peint doit être dans les bornes que le plan de scène annonce, sinon il laisse des traînées.
- **Un calque translucide doit être déclaré `transparent`** : déclaré opaque (`plein`), il fait sauter le fond sous lui.

## 2. Architecture du design system `gui::atelier`

```
gui/atelier/
  jetons.rs     PUR   couleurs (encre, verre, surfaces, accent, ombre), rayons,
                      espaces (échelle de 4), corps typographiques, durées
  mouvement.rs  PUR   courbes (linéaire, sortie cubique, entrée-sortie), Interpolation,
                      mélange de couleurs — entier, sans flottant
  dock.rs       PUR   géométrie du dock flottant : cadre, cellules, séparateur, capacité
  fond.rs             paysage d'aube calculé UNE fois par résolution, puis recopié
  matiere.rs          peintres : ombre douce, pavé/filet AA à opacité, plaque de verre,
                      bande de verre, corps de fenêtre
```

Règles :
1. **Les peintres demandent un rôle, pas une valeur** : `jetons::VERRE_DOCK`, pas `0xb4`. Une valeur n'existe qu'une fois.
2. **Pur d'abord** : jetons, mouvement et géométrie sont testés sur l'hôte (`tools/gui/test_atelier.rs`, 49 tests), en incluant les mêmes octets que le noyau.
3. **Une géométrie, trois consommateurs** : `atelier::dock` alimente à la fois le peintre (`widgets::draw_taskbar`), le test d'impact (`window::start_btn(n)`, `window::taskbar_btn(i, n)`) et les dégâts (`disposition::barre_taches`). Des assertions à la compilation (`window.rs`) lient `DOCK_H`, `HAUTEUR_ZONE_DOCK`, `ICONE`/`TAILLE_DOCK` et `OMBRE`/`DEBORD_OMBRE`.
4. **Le coût d'un bureau immobile est nul** : rien n'anime sans demande. Le fond est calculé une fois, et une trame d'horloge ne recompose que la barre du haut.
5. **Mouvement** : durées de 120, 200 ou 240 ms, jamais plus de 320 ; sortie cubique par défaut. Une interpolation finie vaut **exactement** sa valeur d'arrivée.

## 3. Un seul langage, du démarrage à l'extinction

| Couche | Fichier | Ce qu'elle fournit |
|---|---|---|
| Fenêtres du noyau | `src/gui/atelier/composants.rs` | barre, carte, sélection, bouton, jauge, textes |
| Applications ring 3 | `userland/libs/police/composants.h` | les mêmes, plus champ, segments, survol (`at_zone`) |
| Matière | `src/gui/atelier/matiere.rs` | verre, ombre et **un seul** bord de lumière : `lisere_visuels` |
| Démarrage | `src/platform/pc/ecran_faute.rs` | `fond_a`, `place_marque`, `place_jauge` : le décor |
| Arrivée, départ | `src/gui/accueil.rs` | le même décor s'efface, le bureau prend place ; au départ il revient |

Règles : une application ring 3 lit la palette par `at_debut()`
(`/proc/bouchaud/apparence`), jamais une couleur à elle. Une animation est datée
sur l'horloge monotone et suit `reglages::animations()` : `Reduit` garde le
fondu sans déplacement, `Aucun` montre l'état final. L'écran de démarrage
n'alloue rien ; sa marque est tracée par `tools/assets/marque.sh` avec le code
de la barre du haut. L'étape et le temps restent lisibles tout en bas : un
démarrage bloqué dit où.
