# Feuille de route

Au 25 décembre 2026, dans l'ordre.

1. **Finir la stabilisation.** 50 démarrages, 24 h avec une application 3D, retour arrière et coupure de courant sur le SSD, campagne FULL verte sur le SHA de `main` retenu.
2. **Permissions, la suite.** Une identité par programme Windows, un dossier personnel par application, les programmes `apk`. La base est livrée.
3. **Réglages complets** ([audit](REGLAGES.md)) : appairage Bluetooth, date et langue, mises à jour et redémarrage depuis l'interface.
4. **Navigateur au quotidien** : mémoire bornée sur une longue session, téléchargements, TF1 et SoundCloud.
5. **GPU** : Vulkan, bureau entier par la carte, quota de mémoire vidéo ([étapes](PILOTE_AMD_3D.md)).
6. **Stockage** : exFAT, puis un vrai système de fichiers pour `/persist`.
7. **Matériel** : gestion d'énergie, son HDMI, mesures de cartes autres qu'AMD Cezanne.
8. **Assistant** : il agit après accord sur le son, l'écran et les applications (`BOUCHAUD_ASSISTANT_AGIT_V1`) ; reste à lui faire comprendre plus de formulations, sans jamais laisser le modèle agir.
9. **Se développer lui-même** : demander une modification dans Bouchaud OS, la construire, l'installer et redémarrer depuis la machine.

Network, IPC et Intelligence Fabric restent des directions, pas des chantiers ouverts. Un jalon se ferme sur un comportement mesuré, au SHA et sur le matériel nommés.
