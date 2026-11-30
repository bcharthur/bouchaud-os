# Graphisme, input, audio

Sur main, le raster CPU et les chemins GOP/BGA/virtio-gpu 2D sont distincts du compositeur VIRGL. Le pilote possède des commandes de transfert et de scanout au-delà de GET_DISPLAY_INFO ; la présence de code ne prouve pas tous les modes. Les preuves historiques de composition sont dans [P10_GPU_COMPOSITEUR.md](P10_GPU_COMPOSITEUR.md) et [P10_GPU_RING3.md](P10_GPU_RING3.md).

Le candidat #391 expérimente Vulkan/Skia via Venus, avec lectures partielles, ressources de texture et repli CPU. Voir [registre des PR](PR_EVIDENCE_REGISTER.md). Les 12 workflows réussis à sa tête ne sont pas une preuve de pilote AMD natif, ni de performance physique. #361 est un candidat distinct à comparer, sans fusion présumée.

Le bureau et le gestionnaire de fenêtres gardent des responsabilités ring 0 ; migration ring 3 partielle, voir [FENETRES_RING3_PLAN.md](FENETRES_RING3_PLAN.md). Les latences HID doivent séparer entrée, ordonnanceur, I/O, raster et présentation. AC’97 et /dev/dsp sont les chemins QEMU ; HDA physique non qualifié. Aucun gain global FPS ne se déduit des réductions de copies.
