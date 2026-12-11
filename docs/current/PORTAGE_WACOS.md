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

## À porter
Barre supérieure et menus, décorations de fenêtres (`janelas/`, `semaforo.rs`), centre de contrôle (`central.rs`), puis Spotlight, Launchpad, Mission Control, notifications, widgets, Quick Look, Genie, applications.
