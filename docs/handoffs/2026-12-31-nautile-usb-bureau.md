# Passation · 31 décembre 2026

Installé sur le Trigkey : `857d53e4` (`features/plus-de-place`, qui réunit les branches ci-dessous), Nautile `8208ef83d`, `QUALIFIE_PHYSIQUE`. `main` est à `d663d694`.

| Branche | Contenu | État |
|---|---|---|
| `features/bureau-ring3` `046e9b65` | Bureau et Wi‑Fi hors du noyau | PR #647, fusion automatique armée |
| `features/usb-ring3` `12bcb3f8` | Entrées USB et Bluetooth hors du noyau | PR à ouvrir une fois #647 fusionnée |
| `fix/nautile-video` | Vidéo et peinture de Nautile | PR ouverte, artefact Ladybird demandé en CI |
| `features/plus-de-place` `857d53e4` | « Donner plus de place à ses fichiers » | PR à ouvrir après les trois autres |

## Nautile : ce qui reste lent

YouTube agrandi, Big Buck Bunny, commandes visibles, **PHYSICAL** :

| | `454d649ce` | `8208ef83d` |
|---|---|---|
| Compositor, par image | 7,57 ms | 7,28 ms |
| Compositor, CPU (100 = un cœur) | 238 % | 238 % |
| Page, par rendu | 18,5 ms | 15,7 ms |
| Page, rendus par seconde | 51 | 58 |
| Page, fil occupé | 93 % | 90 % |

**Le Compositor n'a pas baissé.** Commandes masquées : 7,4 ms aussi. Les calques d'effet ne pèsent que 272 000 pixels par image et ne sont donc pas la cause. Le profil nomme `gather_8888` (31 %), `rect_memset32` (17 %) et deux flous gaussiens (10 %) : chercher quelle commande les appelle, en comptant pixels et durée par type de commande dans `DisplayListPlayerSkia`. Seuls 395 000 pixels par image sont sautés sous la vidéo.

Côté page : styles 198 ms/s (1 000 passages), enregistrement de l'image 170 ms/s, le reste surtout du JavaScript. Outils : `[LB:CADENCE]`, `[LB:CALQUES]`, `[LB:PAGE]`, `[LB:ETAPES]`, `[PERF-RIP]` et `[PERF-RIP-SUITE]`.

`NOT_RUN` : décalage du son au démarrage sur `8208ef83d`, oracle `LADYBIRD_VERIFY_DISPLAY_LIST_CACHE` avec les reconstructions partielles, films à images B rejoués sur cette version (10 sur 10 à `63260ded3`), petit lecteur.

## Autres points ouverts

- Le bureau écrit dans l'image de l'écran : compromis, il pourrait dessiner par-dessus une question du noyau.
- `banc_bluetooth` : sur une machine très chargée, le contrôle du son peut manquer de trames.
- Une seconde installation lancée pendant la qualification de la première fait revenir le Trigkey à la version saine : attendre la fin de `deployer`.
