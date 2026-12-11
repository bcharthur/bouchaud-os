# Graphisme, input, audio

Sur main, le raster CPU et les chemins GOP/BGA/virtio-gpu 2D sont distincts du compositeur VIRGL. Le pilote possède des commandes de transfert et de scanout au-delà de GET_DISPLAY_INFO ; la présence de code ne prouve pas tous les modes. Les preuves historiques de composition sont dans [P10_GPU_COMPOSITEUR.md](P10_GPU_COMPOSITEUR.md) et [P10_GPU_RING3.md](P10_GPU_RING3.md).

La branche #397 reprend de #391 les essais de Vulkan/Skia via Venus, avec lectures partielles, ressources de texture et repli CPU. Voir [registre des PR](PR_EVIDENCE_REGISTER.md). Les 12 workflows réussis à l’ancienne tête #391 ne sont pas une preuve de pilote AMD natif, ni de performance physique. #361 fait aussi partie de #397.

Le bureau et le gestionnaire de fenêtres gardent des responsabilités ring 0 ; migration ring 3 partielle, voir [FENETRES_RING3_PLAN.md](FENETRES_RING3_PLAN.md). Les latences HID doivent séparer entrée, ordonnanceur, I/O, raster et présentation. AC’97 et /dev/dsp sont les chemins QEMU ; HDA physique non qualifié. Aucun gain global FPS ne se déduit des réductions de copies.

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
