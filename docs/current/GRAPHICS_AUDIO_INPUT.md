# Graphisme, input, audio

Sur main, le raster CPU et les chemins GOP/BGA/virtio-gpu 2D sont distincts du compositeur VIRGL. Le pilote possède des commandes de transfert et de scanout au-delà de GET_DISPLAY_INFO ; la présence de code ne prouve pas tous les modes. Les preuves historiques de composition sont dans [P10_GPU_COMPOSITEUR.md](P10_GPU_COMPOSITEUR.md) et [P10_GPU_RING3.md](P10_GPU_RING3.md).

La branche #397 reprend de #391 les essais de Vulkan/Skia via Venus, avec lectures partielles, ressources de texture et repli CPU. Voir [registre des PR](PR_EVIDENCE_REGISTER.md). Les 12 workflows réussis à l’ancienne tête #391 ne sont pas une preuve de pilote AMD natif, ni de performance physique. #361 fait aussi partie de #397.

Le bureau et le gestionnaire de fenêtres gardent des responsabilités ring 0 ; migration ring 3 partielle, voir [FENETRES_RING3_PLAN.md](FENETRES_RING3_PLAN.md). Les latences HID doivent séparer entrée, ordonnanceur, I/O, raster et présentation. AC’97 et /dev/dsp sont les chemins QEMU ; HDA physique non qualifié. Aucun gain global FPS ne se déduit des réductions de copies.

## Écran et GPU du Trigkey (AMD Cezanne, DCN 2.1)

Le micrologiciel laisse l'écran en 1080p60, le bureau compose au processeur et y copie ses zones changées. Le service ring 3 `graphismed` essaie ensuite les étages ci-dessous, les garde s'ils tiennent et revient à ce point de départ sinon ; les ordres BRDP servent au laboratoire.

| Étage | Fichier | Activation | Retour |
|---|---|---|---|
| 1080p à 100 Hz natifs | `dcn_mode.rs`, `dcn_atom_exec.rs` | toucher la fréquence dans le centre de contrôle, ou ordre BRDP `dcn mode`, action 1 | seul après 15 s sans confirmation |
| Trois surfaces, échange au retour vertical | `dcn_echange.rs` | ordre `dcn mode`, action 6 | action 7, panne ou panique : surface du micrologiciel |
| Copies et échange par le GPU (SDMA) | `gpu/amd/sdma.rs` | ordre `gpu sdma`, étape 5 | étape 6, moteur muet : copie au processeur |
| Fenêtres posées directement (SDMA) | `gpu/amd/sdma.rs`, `gui/composition.rs` | avec l'étage précédent ; étape 8 | étape 9, panne : le bureau les recopie |

**Fréquence.** Le mode vient de l'EDID du moniteur, jamais d'un choix : 1080p100 est le plus rapide que cet écran annonce. Les tables ATOM de la ROM vidéo sont exécutées par `dcn_atom_exec.rs`, dont la suite d'écritures est identique à celle de l'interpréteur Linux sur la même ROM. La fréquence se mesure sur le compteur de trames de l'écran (OTG), jamais sur les images composées.

**SDMA.** Le SMU rallume le bloc, le PSP vérifie et charge le microcode signé, une table GART rend la mémoire ordinaire lisible en cohérence avec les caches. Le moteur copie les zones changées, puis écrit lui-même l'adresse de la page à afficher ; le processeur n'attend pas. Le microcode n'est pas versionné ([dépendances](DEPENDENCIES_AND_LICENSES.md)). Pendant les essais, le chien de garde du chipset (`chien_fch.rs`) redémarre une machine figée.

**Composition directe.** Une fenêtre à deux tampons n'est plus recopiée dans l'image du bureau : le moteur lit ses pages, projetées en lecture seule, et pose à l'écran ses morceaux visibles. Le processeur ne dessine que ce qui passe devant (menus, ombres, Dock). Un tampon n'est rendu à l'application qu'une fois sa lecture finie, et ses pages quittent la table avant d'être libérées. Bornes : sept surfaces de 16 Mio. L'étape 7 compare l'écran à l'image attendue, point par point. C'est de la copie : ni mélange, ni mise à l'échelle, ni 3D.

**Panne du moteur.** Un moteur muet, ou une purge de traductions sans réponse, l'arrête : toutes les pages quittent sa table, le bureau recopie tout au processeur. Vingt secondes plus tard, `graphismed` le remet en marche depuis zéro avec les mêmes preuves qu'au démarrage, trois fois au plus par démarrage. Hors service, le moteur n'atteint aucune page de mémoire ordinaire ; en service, il ne peut que la lire, sauf pendant une comparaison. Un tampon qu'il écrit peut-être encore n'est jamais rendu au tas. Le labo provoque les deux pannes : étape 10 (moteur réellement arrêté avant une trame), étape 11 (purge donnée pour muette).

Trigkey, `522b493b`, vue distante fermée, même image avec le mode direct coupé puis en service :

| Scène | Dessin du bureau par image, coupé | en service |
|---|---|---|
| Ladybird, défilement de YouTube en plein écran | 0,89 ms (p99 1,8) | 0,06 ms (p99 0,11) |
| DOOM, fenêtre immobile (image `46cb69f8`) | 0,24 ms | 0,025 ms |
| DOOM, fenêtre déplacée (image `46cb69f8`) | 0,53 à 0,65 ms | 0,49 à 0,53 ms |

Vue distante **ouverte** (`11c500dd`) : elle reçoit ces fenêtres vingt fois par seconde au plus, sans que l'écran change de chemin.

| Scène | Dessin par image, coupé | en service |
|---|---|---|
| Ladybird, défilement de YouTube en plein écran | 1,0 à 1,3 ms | 0,06 ms |
| DOOM, fenêtre immobile | 0,23 ms | 0,024 ms |

Le bureau tenait déjà 97 à 100 images par seconde : le gain est du temps de processeur, pas de la cadence. Aucun point faux sur les comparaisons. Seules les applications à deux tampons en profitent : DOOM et Ladybird.

**Pas encore fait** : le dessin (fond, widgets, transparence, flou) reste au processeur. Le confier au GPU demande le moteur 3D (GFX 9) : autres microcodes, anneau graphique et programmes de calcul, dont rien n'est initialisé.

**Flux distant.** Le bureau ne fait que marquer les tuiles présentées ; le fil réseau les lit et les encode (`src/net/diag_distant/vue.rs`).

## Implémentation de référence
VIRGL est compilé sans option supplémentaire (`p10-virgl-experimental` conservée sans effet). L'activation dépend de la capacité proposée par l'hôte et des sondes 3D/BLIT ; sinon repli 2D/BGA/GOP. `virtio_gpu_venus.rs` contient déjà des chemins expérimentaux GEM, mapping et contextes Venus sur main ; le profil de banc `banc-gpu-venus` ne représente pas un mode produit universel. #391 apporte des optimisations supplémentaires non intégrées. Le compositeur noyau reste le défaut ; `composited` en ring 3 est une tranche, pas la migration complète. Sources : [`Cargo.toml`](https://github.com/bcharthur/bouchaud-os/blob/11c5b17ebc2d1e9ee0cf3d1851452e938bb2ea6f/Cargo.toml), [`src/drivers/display/virtio_gpu.rs`](https://github.com/bcharthur/bouchaud-os/blob/11c5b17ebc2d1e9ee0cf3d1851452e938bb2ea6f/src/drivers/display/virtio_gpu.rs), [`src/drivers/display/virtio_gpu_venus.rs`](https://github.com/bcharthur/bouchaud-os/blob/11c5b17ebc2d1e9ee0cf3d1851452e938bb2ea6f/src/drivers/display/virtio_gpu_venus.rs), [`src/gui/composited.rs`](https://github.com/bcharthur/bouchaud-os/blob/11c5b17ebc2d1e9ee0cf3d1851452e938bb2ea6f/src/gui/composited.rs).

## Clavier et souris : séance de vérification sur le Trigkey

Environ cinq minutes, dans la barre d'adresse du navigateur (elle affiche les accents). Noter chaque ligne : oui / non.

1. La rangée des chiffres sans MAJ écrit `&é"'(-è_çà`.
2. Avec MAJ, puis avec Verr. maj, elle écrit `1234567890`.
3. `^` puis `e` écrit `ê` ; MAJ + `^` puis `e` écrit `ë`.
4. Le pavé numérique écrit chiffres, `. + - * /` et valide avec Entrée.
5. Après Verr. num, le pavé déplace le curseur (4 et 6) ; un second appui rend les chiffres.
6. Retour arrière maintenu efface en continu et s'arrête dès qu'on lâche.
7. Une lettre maintenue pendant qu'on débranche le clavier ne continue pas à s'écrire ; après rebranchement, rien n'est resté enfoncé.
8. Débrancher et rebrancher le récepteur de la souris dix fois : combien de fois elle répond en moins de trois secondes.
9. Clic gauche, clic droit, molette, déplacement d'une fenêtre à la souris ; débrancher pendant le déplacement : la fenêtre est lâchée.

Pas encore faits : voyants du clavier, touches multimédia, boutons latéraux, molette horizontale, réglages de répétition et de sensibilité.
