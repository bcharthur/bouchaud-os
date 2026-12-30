# Assets Atelier — provenance et licences

Fabriqués par `tools/assets/fabrique-atelier.py`. Empreintes dans `src/assets/atelier/MANIFEST.json`, vérifiées par `tools/verifie-assets-atelier.py`.

| Asset | Auteur / source | Licence | Fichiers |
|---|---|---|---|
| Glyphes **Lucide** (sous-ensemble de 34 icônes : tuiles, Fichiers ; liste dans `sources/lucide/`) | Lucide Icons et contributeurs, `lucide-static` 1.67.0 (npm) | **ISC** — texte dans `sources/lucide/LICENSE` ; chaque SVG garde son en-tête `@license` | `sources/lucide/*.svg`, glyphes des tuiles, `symboles/*` |
| Glyphes **Fluent System Icons** (sous-ensemble de 24 icônes : îlots, réglages rapides) | Microsoft, `@fluentui/svg-icons` 1.1.348 (npm) | **MIT** — texte dans `sources/fluent/LICENSE` | `sources/fluent/*.svg`, `symboles/fluent-*` |
| Fond **« summer 1am »** | **Risto Saukonpää**, dépôt KDE `plasma-workspace-wallpapers` (`summer_1am`, image 2560×1600) | **LGPL-3.0** (déclarée dans `sources/fond/metadata.json`) — texte dans `sources/fond/LICENSE-LGPL-3.0.txt` (+ GPL-3.0 référencée) | `sources/fond/summer_1am-2560x1600.jpg` (source), `fond/summer_1am-*.png` (recadrages « cover ») |
| Icônes d'application, du lanceur, de la corbeille et des images | Projet Bouchaud OS, dessins vectoriels originaux écrits par `tools/assets/icones.py` | projet | `sources/apps/*.svg`, `apps/*.png`, `fichiers/{corbeille,image}-*.png` (lettrage DOOM : ligne dédiée) |
| Fond **« Soie »** | Projet Bouchaud OS, calculé à chaque démarrage par `src/gui/atelier/soie.rs` | projet | image d'épreuve des tests : `sources/fond/soie.png` (`tools/assets/fond-soie.py`) |
| Icônes de types de fichiers | Projet Bouchaud OS (dossier, page, badge) + glyphe Lucide (ISC) | projet + ISC | `sources/fichiers/*.svg`, `fichiers/*.png` |
| Lettrage **DOOM** officiel (version 2016), intégré dans une tuile Atelier | id Software / Bethesda Softworks ; [Wikimedia Commons](https://commons.wikimedia.org/wiki/File:Doom_%E2%80%93_Game%E2%80%99s_logo.svg) | **PD-textlogo** selon Commons ; **marque déposée**, aucune affiliation ou validation officielle du projet Bouchaud OS | `sources/apps/doom-logo-officiel.svg` (vecteur, ni recoloré ni retouché), `sources/apps/doom.svg` (tuile), `apps/doom-*.png` |
| Marque **Bouchaud OS** | Projet Bouchaud OS, d'après la maquette Atelier | projet — **PROVISOIRE** | `sources/logo/bouchaud-os-provisoire.svg`, `logo/*.png` |

Le logo est **PROVISOIRE** : le dépôt ne contenait aucun logo officiel de Bouchaud OS, et l'ancien logo nautile du navigateur, dessiné en code, avait été retiré. Il ne doit pas être présenté comme l'identité définitive avant validation.

Les icônes MacTahoe (GPL-3.0), dont plusieurs reprenaient des dessins d'Apple, ne sont plus dans le dépôt depuis le 17 décembre 2026.

## Avant une version officielle

Vérifié le 11/12/2026 sur le dépôt d'origine des icônes.

| Élément | Constat | Publiable tel quel ? |
|---|---|---|
| Fond « Soie » | calculé par `src/gui/atelier/soie.rs`, aucune image d'un tiers | oui |
| Icônes d'application | dessins originaux du projet, d'après une planche fournie par Arthur | oui |
| Code repris pour BouchaudVisuels | autorisation écrite de son auteur, conservée hors dépôt (voir `third_party/visuels/PROVENANCE.md`) | garder la trace écrite de l'accord |

Écarté :
- **Papirus / Tela** (GPL-3.0) : style éloigné de la direction BouchaudVisuels.
- Les jeux `sequoia`, `simbolos`, `menubar`, `extra` et `tahoe-macosicons` de l'archive d'origine : dessins d'Apple ou d'auteurs dont aucune licence n'est établie.
- La photo par défaut d'elementary OS : sa licence individuelle n'est pas documentée dans le dépôt (projet GPL-3.0+, photo probablement Unsplash).
- Les fonds polygonaux (KDE Altai).

## Style « Atelier 3 » : inspiration BouchaudVisuels

L'apparence (pastilles de fenêtre à gauche, horloge à droite, gris neutres et
accent bleu, fond de crépuscule) définit l'identité **BouchaudVisuels**. Le code repris l'est avec l'autorisation
écrite de son auteur (décembre 2026).

Les images de l'archive d'origine appartenant à Apple ou sans licence établie (icônes, polices, sons, fonds d'écran) ne sont pas reprises. Voir `docs/current/PORTAGE_VISUELS.md`.

## Logiciels extérieurs

Un logiciel extérieur (DOOM, RustRover) porte le logo de son éditeur, jamais une icône redessinée. Celui de **RustRover** (marque de JetBrains) n'est pas dans le dépôt : il est copié de l'IDE installé à la construction de l'image (`BO_RR_LOGO`).
