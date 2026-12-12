# Assets Atelier — provenance et licences

Fabriqués par `tools/assets/fabrique-atelier.py`. Empreintes dans `src/assets/atelier/MANIFEST.json`, vérifiées par `tools/verifie-assets-atelier.py`.

| Asset | Auteur / source | Licence | Fichiers |
|---|---|---|---|
| Glyphes **Lucide** (sous-ensemble de 34 icônes : tuiles, barre haute, centre de contrôle, Fichiers ; liste dans `sources/lucide/`) | Lucide Icons et contributeurs, `lucide-static` 1.67.0 (npm) | **ISC** — texte dans `sources/lucide/LICENSE` ; chaque SVG garde son en-tête `@license` | `sources/lucide/*.svg`, glyphes des tuiles, `symboles/*` |
| Fond **« summer 1am »** | **Risto Saukonpää**, dépôt KDE `plasma-workspace-wallpapers` (`summer_1am`, image 2560×1600) | **LGPL-3.0** (déclarée dans `sources/fond/metadata.json`) — texte dans `sources/fond/LICENSE-LGPL-3.0.txt` (+ GPL-3.0 référencée) | `sources/fond/summer_1am-2560x1600.jpg` (source), `fond/summer_1am-*.png` (recadrages « cover ») |
| Icônes d'application et du lanceur | Thème **MacTahoe** de vinceliuice (https://github.com/vinceliuice/MacTahoe-icon-theme) | **GPL-3.0** — texte dans `third_party/mactahoe-icons/LICENSE` | `third_party/mactahoe-icons/*.png`, `apps/*.png` (sauf DOOM) |
| Fond **« Soie »** | Projet Bouchaud OS, image calculée par `tools/assets/fond-soie.py` | projet | `sources/fond/soie.png`, `fond/soie-1920x1080.png` |
| Icônes de types de fichiers | Projet Bouchaud OS (dossier, page, badge) + glyphe Lucide (ISC) | projet + ISC | `sources/fichiers/*.svg`, `fichiers/*.png` |
| Lettrage **DOOM** officiel (version 2016), intégré dans une tuile Atelier | id Software / Bethesda Softworks ; [Wikimedia Commons](https://commons.wikimedia.org/wiki/File:Doom_%E2%80%93_Game%E2%80%99s_logo.svg) | **PD-textlogo** selon Commons ; **marque déposée**, aucune affiliation ou validation officielle du projet Bouchaud OS | `sources/apps/doom-logo-officiel.svg` (vecteur), `sources/apps/doom.svg` (tuile), `apps/doom-*.png` |
| Marque **Bouchaud OS** | Projet Bouchaud OS, d'après la maquette Atelier | projet — **PROVISOIRE** | `sources/logo/bouchaud-os-provisoire.svg`, `logo/*.png` |

Le logo est **PROVISOIRE** : le dépôt ne contenait aucun logo officiel de Bouchaud OS, et l'ancien logo nautile du navigateur, dessiné en code, avait été retiré. Il ne doit pas être présenté comme l'identité définitive avant validation.

Les icônes MacTahoe restent sous GPL-3.0 : elles sont embarquées comme données dans l'image du système, avec leur licence, et se remplacent sans toucher au code (MIT ou Apache-2.0). Plusieurs reprennent le dessin d'icônes d'Apple (Finder, boussole Safari) : la licence GPL couvre le travail de leur auteur, pas les marques d'Apple. À revoir avant toute diffusion commerciale.

## Avant une version officielle

Vérifié le 11/12/2026 sur le dépôt d'origine des icônes.

| Élément | Constat | Publiable tel quel ? |
|---|---|---|
| Fond « Soie » | calculé par `tools/assets/fond-soie.py`, aucune image d'un tiers | oui |
| Icônes MacTahoe : licence | GPL-3.0 déclarée par le dépôt (`COPYING`) ; ni le README ni la page ne disent « only » ou « or later » | redistribuables avec leur licence et un lien vers leurs sources |
| Icônes MacTahoe : dessin | le dépôt se présente comme « MacOS Tahoe like » et ne dit rien de l'origine des dessins ni des marques ; le sourire du Finder, la boussole de Safari et le « A » de l'App Store sont des dessins d'Apple | **non établi** : à remplacer par des dessins originaux (au moins Fichiers et Navigateur) avant une diffusion officielle |
| Code porté de BouchaudVisuels | autorisation déclarée par Arthur Bouchaud, `third_party/wacos/AUTORISATION.md` ; le README de l'auteur ne la mentionne pas en entier | garder une trace écrite de l'accord de l'auteur |

Écarté :
- **Papirus / Tela** (GPL-3.0) : style éloigné de la direction BouchaudVisuels.
- Les jeux `sequoia`, `simbolos`, `menubar`, `extra` et `tahoe-macosicons` de l'archive WacOS : dessins d'Apple ou d'auteurs dont aucune licence n'est établie.
- La photo par défaut d'elementary OS : sa licence individuelle n'est pas documentée dans le dépôt (projet GPL-3.0+, photo probablement Unsplash).
- Les fonds polygonaux (KDE Altai).

## Style « Atelier 3 » : inspiration BouchaudVisuels

L'apparence (pastilles de fenêtre à gauche, horloge à droite, gris neutres et
accent bleu, fond de crépuscule) s'inspire de **BouchaudVisuels**, de **renzyxx**
(https://github.com/renzyxx/WacOS), avec son autorisation par contrat déclarée
par Arthur Bouchaud (décembre 2026).

Les images de l'archive WacOS appartenant à Apple ou sans licence établie (icônes, polices, sons, fonds d'écran) ne sont pas reprises. Voir `docs/current/PORTAGE_WACOS.md`.
