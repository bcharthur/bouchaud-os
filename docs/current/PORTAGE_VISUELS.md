# Portage de BouchaudVisuels vers Atelier

BouchaudVisuels (thème Tahoe) est la référence graphique et comportementale d'Atelier.
Autorisation et provenance : `third_party/visuels/AUTORISATION.md`.

## Jalon 1 — Dock

| | |
|---|---|
| Origine | `rust-teste/shell/src/dock.rs` (métriques, `layout`) ; `rust-teste/comum/src/vidro.rs` (`borda`) |
| Bouchaud OS | `src/gui/atelier/dock.rs`, `src/gui/atelier/matiere.rs` (`lisere_visuels`, `plaque_dock`), `src/gui/widgets.rs` |
| Repris | `slot` 1,0625 ; `pad_x` 0,125 ; `pad_top` 0,156 ; `pad_bottom` 0,148 ; `sep_w` 0,484 ; `margin` 0,10 ; rayon 0,40 ; agrandissement `cos²` sur 3,5 cases ; séparateur 40/31 ; teinte sombre (0,11 0,11 0,12 à 30 %) ; contour spéculaire (coefficients identiques) |
| Adaptations | Direct2D remplacé par les segments anticrénelés du compositeur ; `cos` par sa série (pas de libm) ; icône 48 px, dessin à 82 % de la case |
| Préservé | test d'impact sur l'agencement agrandi, infobulle, rebond de lancement, dégâts bornés à la bande du bas |
| Différences restantes | agrandissement maximal 72 px (BouchaudVisuels : 128) ; pas de lissage temporel de l'entrée/sortie (`mag_amt`, 50 ms) ; pas de glisser pour réordonner, ni de piles, ni de Corbeille ; flou sans réfraction ; contour circulaire et non « squircle » ; icônes Atelier (celles de BouchaudVisuels ne sont pas redistribuables) |
| Preuves | HOST `test_atelier` (proportions et courbe vérifiées) ; QEMU, comparaison à la même échelle ci-dessous |
| Performances | non mesurées |

![Dock : BouchaudVisuels et Atelier](visuels/01-dock.png)

## Jalon 2 — Boutons de fenêtre

| | |
|---|---|
| Origine | `rust-teste/janelas/src/mj1.rs` (`lights_layout`, peinture des boutons) ; couleurs de `comum/src/semaforo.rs` |
| Bouchaud OS | `src/gui/windowing/hit_test.rs`, `src/gui/widgets.rs` (`draw_window_controls`, `disque_lisse`) |
| Repris | centres à 16 / 39 / 62, rayon 7 ; couleurs ; cerclage noir 12 % ; inactif blanc 22 % (sombre), noir 18 % (clair) ; symboles noirs 55 %, flèches diagonales Tahoe |
| Adaptations | disque lissé par 16 échantillons à la place de `FillEllipse` |
| Différences restantes | le symbole n'apparaît que sur le bouton survolé (BouchaudVisuels : les trois) ; pas de barre unifiée (centres 26 / 49 / 72), ni de coins « squircle », ni d'ombres de `sombra.rs` |
| Preuves | HOST `test-fenetrage` 78/78 ; QEMU |

![Boutons : BouchaudVisuels et Atelier](visuels/02-boutons.png)

## Jalon 3 — Barre du haut

| | |
|---|---|
| Origine | `rust-teste/shell/src/menubar.rs` (voile, fil bas, `highlight`) |
| Bouchaud OS | `src/gui/atelier/matiere.rs` (`barre_visuels`, `capsule_visuels`), `src/gui/widgets.rs` |
| Repris | hauteur 30 (déjà la nôtre) ; voile Tahoe ; fil bas 8 % / 18 % ; capsule en retrait de 2 px, blanc 24 % et contour 18 % |
| Différences restantes | une seule capsule couvre réseau, réglages et horloge (BouchaudVisuels : un élément chacun) ; libellé réseau en texte ; pas de menus d'application (`menus.rs`), ni de recherche ; couleur du texte selon l'apparence et non selon le fond d'écran |
| Preuves | QEMU |

![Barre : BouchaudVisuels et Atelier](visuels/03-barre.png)

## Jalon 4 — Le bureau

| | |
|---|---|
| Référence | `docs/screenshots/desktop.png`, `dock-icon-styles.png` de BouchaudVisuels |
| Fait | fond original « Soie », tissé à chaque démarrage (`gui/atelier/soie.rs`) ; titre central, raccourcis, ancien widget et badge de version retirés ; widgets horloge et calendrier (date réelle) ; icônes originales (`tools/assets/icones.py`) ; Dock à l'échelle 4/3 pour le 1080p (64 px, 104 px agrandi) ; lien réseau réduit à son glyphe, adresse dans le centre de contrôle |
| Différences restantes | widgets météo, fuseaux et soleil absents (aucun service derrière) ; pas de menus d'application ; icônes inspirées d'Apple, pas identiques à la référence |
| Preuves | HOST, gardes, QEMU 1280×720 |
| Performances | fond préparé une fois au démarrage : 555 ms en QEMU émulé à 1280×720 (27 ms pour l'ancien fond calculé) |

![Bureau avec Fichiers ouvert](visuels/04-bureau.png)

## Jalon 5 — Centre de contrôle

| | |
|---|---|
| Origine | `rust-teste/shell/src/central.rs` (grille Tahoe `T_W`, `T_G`, `T_CAP`) ; `docs/screenshots/control-center.png` |
| Bouchaud OS | `src/gui/atelier/centre.rs`, `src/gui/widgets.rs` (`draw_centre`, `tuile_verre`) |
| Repris | tuiles de verre sans panneau de fond, quatre colonnes, pilules, ronds, grands curseurs |
| Fonctionnel (QEMU) | thème clair/sombre, animations ; réseau et Bluetooth affichés d'après les pilotes ; FPS, luminosité, volume, alimentation, vérification des mises à jour câblés sur les mêmes actions qu'avant |
| Différences restantes | pas de réfraction ; Bluetooth non commutable ; ni AirDrop, ni Focus, ni lecteur (aucun service derrière) ; pas d'animation d'ouverture ; pas de mode « modifier les commandes » |
| Performances | QEMU émulé : environ 9 ms par trame en moyenne pour le centre |

![Centre de contrôle](visuels/05-centre.png)

## État par composant

| Composant | État |
|---|---|
| Bureau (fond, widgets) | PARTIELLEMENT PORTÉ |
| Dock | PARTIELLEMENT PORTÉ (manquent Corbeille, menus contextuels, Génie) |
| Boutons de fenêtre | PARTIELLEMENT PORTÉ |
| Barre du haut | PARTIELLEMENT PORTÉ (aucun menu) |
| Centre de contrôle | PARTIELLEMENT PORTÉ, fonctionnel en QEMU |
| Spotlight, Launchpad, Mission Control, notifications, bureaux virtuels, applications | NON PORTÉ |

## Prochain
Menus de la barre, Launchpad, Spotlight.
