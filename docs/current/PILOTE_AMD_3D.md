# Pilote AMD 3D : architecture et étapes

État au 23/12/2026 : **une application OpenGL dessine par la carte AMD, à l'écran, sur le Trigkey**, avec le pilote `radeonsi` de Mesa, non modifié. Le bureau lui-même reste dessiné par le processeur, copié par le SDMA et affiché par le DCN : voir [Graphismes](GRAPHICS_AUDIO_INPUT.md).

| Étape | Niveau | Preuve |
|---|---|---|
| 0 Sonde | PHYSICAL | deux démarrages identiques ; troisième lu après l'étape 1, seuls ses quatre registres changent |
| 1 Rangement | PHYSICAL | bureau et copies inchangés, 0 point faux |
| 2 Mémoire du moteur | PHYSICAL | faute volontaire nommée (écriture, VMID 0, adresse exacte), bureau intact |
| 3 Microcodes | PHYSICAL, partiel | six microcodes acceptés par le PSP ; les 50 démarrages restent `NOT_RUN` |
| 4 Première commande | PHYSICAL | mot écrit et borne rendue en 44 µs ; 1 000 000 de soumissions justes dans un même démarrage, 0 perdue (2,8 µs en moyenne, 15 µs au pire) |
| 5 Remise à zéro | PHYSICAL, partiel | 100 blocages provoqués, 100 reprises, 0,63 s au pire ; faute de mémoire relevée aussi ; 0 point faux à l'écran. Bureau pendant une reprise, fond dessiné par le GPU : une seule reprise mesurée, 12,8 ms pour la pire trame (limite : 200 ms) |
| 6 Premier programme | PHYSICAL | remplir et mélanger : 294 912 points ; flou complet du bureau (réduire, flouter, agrandir) : 141 001 points ; 0 différence avec le processeur. Écran 1080p : mélange 0,38 ms, flou 1,08 ms |
| 7 Bureau | PHYSICAL, partiel | fond vivant, widgets, flou et transparence de leur verre : trame entière environ 3,15 → 0,14 ms de processeur (médiane), 98 à 101 images par seconde ; écran réel comparé, 0 point faux. Fenêtres : `NOT_RUN` |
| 8 Espaces séparés | PHYSICAL, partiel | le même dessin depuis un VMID isolé : 131 072 points, 0 faux ; page fermée, adresse du noyau et page en lecture seule : chaque écriture bloquée et nommée, puis dessin juste, trois fois de suite (`91e10055be53`) |
| 9 Triangle | PHYSICAL, partiel | 403 triangles, 393 216 points, 0 faux, trois fois de suite (`ac262614886a`) ; profondeur : 400 triangles, 131 072 points, 0 faux ; 24 h avec le bureau : `NOT_RUN` |
| 10 Mesa | PHYSICAL, partiel | OpenGL (`radeonsi`) : voir plus bas. Vulkan (RADV) : calculs et pixels justes hors écran (`VK_SONDE_OK`, 500 tours), puis `vkcube` en fenêtre, le 29 décembre. Suites publiques de tests : `NOT_RUN` |

## Fautes et reprise

- **Page de secours.** `VM_L2_PROTECTION_FAULT_DEFAULT_ADDR` valait 0 dans les deux traducteurs : une écriture fautive partait à l'adresse 0 de la mémoire ordinaire. Il vise maintenant une page réservée.
- **Une faute du VMID 0 arrête la file.** La remise à zéro des processeurs de commandes seuls (`GRBM_SOFT_RESET`) ne la relève pas.
- **Le SMU sait remettre à zéro le bloc graphique seul** (mode 2, le choix de Linux pour cette puce) : affichage et copie continuent. Il faut ensuite refaire traducteur, microcodes et file, positions des fins de commande comprises (`calcul::ferme`).
- **Tous les registres de la file sont remis à leur valeur de départ avant réemploi.** L'erreur d'une file fautive (`CP_HQD_ERROR`) survit à la remise à zéro du SMU : sans cette réécriture, la file relevée restait muette.
- **Relever la file seule n'a jamais suffi** (0 fois sur 100) : le bloc entier est remis à zéro à chaque fois. L'essai léger reste tenté d'abord et compte dans les 0,63 s.
- **Un programme doit lire la mémoire dans l'ordre.** La première version du flou, qui parcourait les colonnes, prenait 91,8 ms par écran.

Preuves du 22/12/2026, candidat `ca3e516c7814`, un seul démarrage. `gpu gfx etape=4|5|7|9` les rejoue.

## Le fond du bureau (étape 7, première partie)

`gpu gfx etape=11` l'allume, `etape=12` l'éteint ; il est éteint au démarrage. Un programme de calcul peint, dans la surface qui va être affichée, les zones du fond que rien ne recouvre. Le SDMA attend la borne de ce calcul avant l'échange d'images.

- **Un calcul muet n'emporte pas la copie.** Le processeur écrit lui-même la borne attendue, redessine le fond et reprend la main ; le bloc graphique est relevé ensuite.
- **L'image du fond a sa propre mémoire** (`memoire::BUREAU`). Dans la zone d'essais, un redémarrage du SDMA l'écrasait et l'écran virait au rouge.
- **Une capture ne prouve rien** : elle relit l'image du processeur. Seul `gpu sdma etape=7` compare la surface affichée.
- **Limite connue** : l'allumage a coûté une trame de 16,8 ms, soit une image perdue.

Preuve : candidat `607cf68c097a`.

## Le verre des widgets (étape 7, deuxième partie)

Le même programme pose les widgets sur le fond : flou du fond sous la carte, teinte, puis le calque de la carte. Le bureau ne redonne que les pixels du calque qui ont changé ; redonner la carte entière coûtait une trame de 11,5 ms chaque seconde, à l'aiguille de l'horloge.

| Mesure sur le Trigkey (1080p) | Résultat |
|---|---|
| Fond et verre comparés au calcul du processeur (`b6ce6b91`) | 3 631 556 points, 0 faux ; 0,882 ms de GPU |
| Trame du bureau, médiane | environ 3,15 → 0,14 ms de processeur |
| Pire trame de chaque lot de 64 | 11,5 → 1,4 ms (`d34190de`) |
| Écran réel après la mise en service | 0 point faux, 0 commande perdue sur 1 381 trames |

L'ensemble s'allume (`gpu gfx etape=11`) et s'éteint (`etape=12`) sur ordre du labo ; il reste éteint au démarrage.

## L'anneau graphique et les triangles (étape 9)

`gpu gfx etape=13` remet le bloc à zéro, ouvre l'anneau, puis fait dessiner au GPU un triangle, 400 triangles qui se recouvrent et un dégradé. Chaque point est comparé au calcul du processeur. Refusé tant que le fond du bureau est au GPU.

| Mesure sur le Trigkey (`ac262614886a`) | Résultat |
|---|---|
| Triangles | 403 ; 393 216 points, 0 faux |
| Dégradé | écart d'une unité sur 255 au plus |
| Un triangle, de la commande à sa borne | environ 0,11 ms |
| Bureau et copies pendant l'essai | intacts, 0 point faux |

**Ce qui bloquait.** Des dizaines d'essais de registres avaient échoué : le premier processeur de commandes attendait sans fin au début de son microcode. La comparaison avec Linux sur la même puce a donné la réponse. Retirés un à un sur la carte, deux gestes arrêtent l'anneau net :

- le second groupe de calcul (ME2) en marche, avec la file du noyau dessus ; nous le laissions toujours arrêté ;
- la position annoncée par la sonnette ; écrite dans le registre, l'anneau ne part pas.

Sans effet ici : `DisableGfxOff`, et `SetGfxCGPG`, que le SMU refuse de recevoir deux fois.

**Piège des programmes.** Sur GFX9, il faut un temps (`s_nop 0`) entre l'écriture de `m0` et l'interpolation. Sans lui, le premier canal est perdu sur une partie des points.

### Comparer à Linux

`tools/gpu/linux_releve/` construit un Linux minimal, sans aucun pilote de disque. Il démarre comme candidat A/B, trace les accès d'`amdgpu`, envoie le relevé par le réseau, puis le chargeur revient seul au système sain. Aucune clé USB. `registres_gfx.py compare` et `suite` nomment les écarts avec le journal de Bouchaud OS.

## Les applications (étapes 8 et 10)

`graphismed` ouvre l'anneau après l'arrivée du bureau, sous sa marque d'essai : si la machine meurt à ce moment, le démarrage suivant le laisse fermé. Le nœud `/dev/dri/renderD128` parle alors le sous-ensemble d'`amdgpu` que Mesa emploie (`src/compat/linux/amdgpu.rs`). Chaque ouverture a son VMID et ses tables (sept au plus) ; un travail muet plus de 3 s fait repartir le bloc, et les contextes d'avant sont dits perdus.

| Mesure sur le Trigkey | Résultat |
|---|---|
| Triangle et profondeur OpenGL, chaque point (`8a878837b5da`) | 0 faux |
| 1080p, huit lectures de texture par point | 1 000 images, 1 654 par seconde, hors écran |
| Scène éclairée de 62 464 polygones, en fenêtre | 57,8 images par seconde (`8a878837b5da`), puis 340 avec la relecture par les caches (`91e10055be53`) |
| Trois blocages volontaires par une application (`91e10055be53`) | trois reprises ; le programme suivant dessine juste, 0 point faux |

**À l'écran.** Le serveur X des applications (`Xvfb`) est un tampon en mémoire et ne sait pas recevoir l'image d'une carte. VirtualGL, livré avec les bibliothèques glibc, dessine sur le nœud de rendu puis y dépose l'image. Le lanceur (`prog`) ne l'active que si le nœud existe ; sinon Mesa calcule sur le processeur, comme avant.

**Deux pièges.**

- Le mode de cache demandé à la projection d'une page se respecte (`AMDGPU_VM_MTYPE_*`). Mesa met ses listes de commandes hors du cache L2 ; l'ignorer laissait la carte relire celles d'avant : anneau arrêté sans faute, deux fois en moins de dix minutes avec glmark2 en boucle (`017bedee`).
- L'adresse d'un tampon de commandes se transmet sous sa forme canonique. Tronquée à 48 bits, une adresse haute arrête l'anneau sans aucune faute signalée ; même une liste vide bloque.
- Une mémoire demandée « processeur, avec caches » doit l'être vraiment : relire une image dans la mémoire de la carte plafonnait à 72 millions de points par seconde, contre 760 à 790 depuis.

**Ce qui manque.** Un affichage sans relecture ; les programmes musl (Alpine) et 32 bits ; les interruptions (les fins de travaux sont lues) ; l'essai de 24 heures.

## Point de départ

Puce : Ryzen 7 5800H, PCI `1002:1638` (Cezanne, firmwares `green_sardine`), génération GFX 9.

| Brique | État |
|---|---|
| Registres (BAR 5), lecture des tables ATOM | en service |
| SMU : messages, allumage du SDMA | en service |
| PSP : anneau de commandes, zone protégée (TMR), chargement d'un microcode signé | en service, SDMA seulement |
| Mémoire graphique réservée par le micrologiciel | plan écrit dans `gpu/amd/memoire.rs` ; allocateur en service pour les applications |
| Traduction d'adresses côté MMHUB (SDMA, affichage) | un espace, VMID 0, lecture seule pour les applications |
| Traduction d'adresses côté GFXHUB (moteur graphique) | VMID 0 pour le noyau, un VMID par application |
| Microcodes RLC, PFP, ME, CE, MEC | chargés par le PSP sur ordre du labo |
| File de calcul | une, tenue par le noyau, sur ordre du labo |
| Anneau graphique | ouvert aux applications au démarrage |
| Interruptions du GPU | **rien** ; les bornes sont lues |
| Remise à zéro du moteur graphique | par le SMU ; reprise complète de la file en cours d'essai ; chien de garde en dernier recours |

## Décisions

**1. Le calcul avant le triangle.** Le bureau a besoin de remplir, mélanger et flouter. Un programme de calcul (file MEC) sait faire les trois sans l'état fixe du pipeline graphique (rasteriseur, cibles de rendu, profondeur). C'est le plus court chemin vers un gain visible, et la même base (microcodes, mémoire, files) sert ensuite aux triangles.

**2. Le noyau garde le privilège, le ring 3 garde l'intelligence.**

| Noyau (`src/drivers/gpu/amd/`) | Ring 3 |
|---|---|
| registres, SMU, PSP, microcodes | construction des commandes |
| allocateur de mémoire graphique, tables de pages par processus | programmes (shaders), compilés hors de la machine |
| soumission, bornes de fin, délai maximal, remise à zéro | compositeur du bureau, puis Mesa |

Un client n'écrit jamais un registre ni une adresse physique. Il soumet un tampon de commandes exécuté dans **son** espace d'adresses (un VMID non nul) : une commande fausse lit chez lui ou faute, jamais chez un autre. Le VMID 0 reste au noyau.

**3. Une seule interface pour les applications 3D.** Le noyau expose déjà un début d'interface DRM de Linux pour virtio-gpu, la découverte et des textures bornées (`src/compat/linux/virtgpu.rs`). Les pilotes Mesa pour AMD (RADV, radeonsi) passent par l'interface `amdgpu` de Linux : on en fournira le sous-ensemble qu'ils emploient, au même endroit. Écrire notre propre pilote OpenGL est exclu.

**4. Le chemin processeur reste complet.** Toute étape s'éteint d'un ordre, et une faute ramène au SDMA, puis au processeur, comme aujourd'hui.

## Étapes

Chaque étape est une PR avec sa preuve sur le Trigkey. La suivante n'ouvre pas tant que la preuve manque.

| # | Étape | Preuve exigée |
|---|---|---|
| 0 | **Sonde.** Lire, sans rien écrire, l'état laissé par le micrologiciel : GFX, RLC, GFXHUB, taille de la mémoire réservée, unités actives | relevé identique sur trois démarrages |
| 1 | **Rangement.** `gpu/amd/sdma.rs` découpé en `smu`, `psp`, `memoire`, `sdma` ; allocateur de mémoire graphique ; aucun changement visible | mêmes mesures de bureau, 0 point faux |
| 2 | **Mémoire du moteur graphique.** Tables du GFXHUB, VMID 0, fautes lues et nommées | une adresse volontairement fausse donne une faute signalée, l'écran reste à 100 Hz |
| 3 | **Microcodes.** Économie d'énergie GFX (GFXOFF) suspendue par le SMU, puis RLC, PFP, ME, CE, MEC chargés par le PSP | versions relues, 50 démarrages à froid et à chaud sans échec |
| 4 | **Première commande.** File de noyau (KIQ) puis une file de calcul : écrire un mot en mémoire, borne de fin | 1 million de soumissions, 0 perdue |
| 5 | **Remise à zéro.** Une boucle infinie volontaire est détectée et le moteur repart | 100 blocages provoqués, 100 reprises, bureau jamais figé plus de 200 ms |
| 6 | **Premier programme.** Remplir, copier, mélanger avec transparence dans une surface hors écran | identique au processeur, point par point |
| 7 | **Bureau.** Fond, transparence et flou des panneaux, régions changées seulement, puis fenêtres à un seul tampon (RustRover, petites applications) | cadence 100 Hz, temps processeur avant et après, 0 point hors tolérance écrite à l'avance |
| 8 | **Espaces séparés.** Un VMID par processus, `graphismed` puis le compositeur en ring 3 | un client hostile ne lit ni n'écrit hors de chez lui |
| 9 | **Triangle.** File graphique, image de référence hors écran | image attendue, puis 24 h avec le bureau |
| 10 | **Mesa.** Sous-ensemble `amdgpu` de DRM, RADV puis OpenGL | tests Vulkan et OpenGL publics choisis avant l'essai, échecs listés |

L'étape 2 ne peut être close qu'avec l'étape 4 : tant que le moteur n'exécute rien, il ne demande aucune adresse, donc aucune faute ne peut être provoquée. Avant cela, seuls la purge acquittée et l'écran intact sont vérifiables.

L'étape 5 précède tout usage par le bureau : sans remise à zéro, un programme fautif fige l'écran et demande un redémarrage.

Minecraft demande l'étape 10 **et** un Java prouvé sur Bouchaud OS. Docker n'en dépend pas ; ses prérequis (espaces de noms, limites de ressources, système de fichiers en couches) sont un autre chantier.

## Sûreté pendant les essais

- Une image saine dans l'autre slot, vérifiée avant chaque essai ; chien de garde armé (`chien_fch.rs`) : une machine figée redémarre et revient au slot sain.
- Les étapes 2 à 6 et le bureau au GPU ne s'exécutent que sur ordre du labo. L'anneau des applications s'ouvre au démarrage, sous la marque d'essai de `graphismed`.
- L'affichage et le SDMA passent par le MMHUB, le moteur graphique par le GFXHUB : ne jamais modifier les tables du premier pour servir le second.
- Aucune tension, fréquence ni limite de puissance n'est réglée. Le SMU garde ses valeurs.

## Sources et licences

- Valeurs de registres et séquences : documentation et pilote `amdgpu` de Linux. Ses fichiers AMD portent pour la plupart une licence MIT, **à vérifier fichier par fichier** avant toute reprise ; un fichier GPL ne se lit que pour les faits.
- Microcodes `green_sardine_{rlc,pfp,me,ce,mec}.bin` (linux-firmware) : redistribuables avec leur licence, non versionnés, déposés comme celui du SDMA. Voir [Dépendances](DEPENDENCIES_AND_LICENSES.md).
- Organisation du moteur (PFP, ME, CE, MEC, RLC, KIQ) : [amdgpu, Core Driver Infrastructure](https://docs.kernel.org/7.2/gpu/amdgpu/driver-core.html). RADV et son interface noyau : [documentation Mesa](https://docs.mesa3d.org/drivers/radv).

## Points à établir avant de coder

- Taille de TMR nécessaire avec tous les microcodes (4 Mio réservés aujourd'hui pour le seul SDMA).
- Mémoire graphique réellement libre au-delà des trois surfaces d'écran et de la zone SDMA.
- Programmes : assemblés hors machine par `tools/gpu/assemble.sh`, source et binaire versionnés ensemble.
