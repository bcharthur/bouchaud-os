# Portage de WacOS vers Atelier

WacOS (thème Tahoe) est la référence graphique et comportementale d'Atelier.
Autorisation et provenance : `third_party/wacos/AUTORISATION.md`.

## Jalon 1 — Dock

| | |
|---|---|
| Origine | `rust-teste/shell/src/dock.rs` (métriques, `layout`) ; `rust-teste/comum/src/vidro.rs` (`borda`) |
| Bouchaud OS | `src/gui/atelier/dock.rs`, `src/gui/atelier/matiere.rs` (`lisere_wacos`, `plaque_dock`), `src/gui/widgets.rs` |
| Repris | `slot` 1,0625 ; `pad_x` 0,125 ; `pad_top` 0,156 ; `pad_bottom` 0,148 ; `sep_w` 0,484 ; `margin` 0,10 ; rayon 0,40 ; agrandissement `cos²` sur 3,5 cases ; séparateur 40/31 ; teinte sombre (0,11 0,11 0,12 à 30 %) ; contour spéculaire (coefficients identiques) |
| Adaptations | Direct2D remplacé par les segments anticrénelés du compositeur ; `cos` par sa série (pas de libm) ; icône 48 px, dessin à 82 % de la case |
| Préservé | test d'impact sur l'agencement agrandi, infobulle, rebond de lancement, dégâts bornés à la bande du bas |
| Différences restantes | agrandissement maximal 72 px (WacOS : 128) ; pas de lissage temporel de l'entrée/sortie (`mag_amt`, 50 ms) ; pas de glisser pour réordonner, ni de piles, ni de Corbeille ; flou sans réfraction ; contour circulaire et non « squircle » ; icônes Atelier (celles de WacOS ne sont pas redistribuables) |
| Preuves | HOST `test_atelier` (proportions et courbe vérifiées) ; QEMU, comparaison à la même échelle ci-dessous |
| Performances | non mesurées |

![Dock : WacOS et Atelier](wacos/01-dock.png)

## Jalon 2 — Boutons de fenêtre

| | |
|---|---|
| Origine | `rust-teste/janelas/src/mj1.rs` (`lights_layout`, peinture des boutons) ; couleurs de `comum/src/semaforo.rs` |
| Bouchaud OS | `src/gui/windowing/hit_test.rs`, `src/gui/widgets.rs` (`draw_window_controls`, `disque_lisse`) |
| Repris | centres à 16 / 39 / 62, rayon 7 ; couleurs ; cerclage noir 12 % ; inactif blanc 22 % (sombre), noir 18 % (clair) ; symboles noirs 55 %, flèches diagonales Tahoe |
| Adaptations | disque lissé par 16 échantillons à la place de `FillEllipse` |
| Différences restantes | le symbole n'apparaît que sur le bouton survolé (WacOS : les trois) ; pas de barre unifiée (centres 26 / 49 / 72), ni de coins « squircle », ni d'ombres de `sombra.rs` |
| Preuves | HOST `test-fenetrage` 78/78 ; QEMU |

![Boutons : WacOS et Atelier](wacos/02-boutons.png)

## Jalon 3 — Barre du haut

| | |
|---|---|
| Origine | `rust-teste/shell/src/menubar.rs` (voile, fil bas, `highlight`) |
| Bouchaud OS | `src/gui/atelier/matiere.rs` (`barre_wacos`, `capsule_wacos`), `src/gui/widgets.rs` |
| Repris | hauteur 30 (déjà la nôtre) ; voile Tahoe ; fil bas 8 % / 18 % ; capsule en retrait de 2 px, blanc 24 % et contour 18 % |
| Différences restantes | une seule capsule couvre réseau, réglages et horloge (WacOS : un élément chacun) ; libellé réseau en texte ; pas de menus d'application (`menus.rs`), ni de recherche ; couleur du texte selon l'apparence et non selon le fond d'écran |
| Preuves | QEMU |

![Barre : WacOS et Atelier](wacos/03-barre.png)

## À porter
Menus de la barre, reste des décorations (barre unifiée, ombres, squircle), centre de contrôle (`central.rs`), puis Spotlight, Launchpad, Mission Control, notifications, widgets, Quick Look, Genie, applications.
