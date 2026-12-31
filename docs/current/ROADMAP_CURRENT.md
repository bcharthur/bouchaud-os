# Feuille de route

Au 30 décembre 2026, dans l'ordre. Le pourquoi de cet ordre est dans la [vision](../VISION.md).

1. **Finir la stabilisation.** 50 démarrages, 24 h avec une application 3D, retour arrière et coupure de courant sur le SSD, campagne FULL verte sur le SHA de `main` retenu.
2. **Stockage.** Un système de fichiers à blocs pour les données personnelles : au-delà des 64 Mio de `/persist`, avec journal, instantanés et chiffrement ([état](STOCKAGE_S1.md)). Instantanés et chiffrement existent sur les 64 Gio de `/home/atelier` ; reste à le prouver sur un vrai SSD, à y amener les dossiers déjà remplis et le contenu de `/persist`, et à sauvegarder ailleurs. exFAT pour les clés.
3. **« Pourquoi ? » et « Annuler ».** Un historique unique des actions, avec leur auteur et leur accord, lisible par la personne et par l'Assistant. L'annulation d'un réglage d'abord, d'un fichier ensuite, quand les instantanés existent.
4. **Le petit noyau.** Bureau, Wi‑Fi, Bluetooth et la lecture des appareils USB sont des programmes relançables ([comment](FENETRES_RING3_PLAN.md#5-binbureau-bouchaud_bureau_ring3_v1)) ; restent la pile réseau, les disques USB et le reste de l'interface ([inventaire](INVENTAIRE_GUI_NOYAU.md)).
5. **Applications natives.** [Kit autonome](ECRIRE_UNE_APPLICATION.md#sans-ce-dépôt--le-kit) fait ; [Catalogue](ECRIRE_UNE_APPLICATION.md#entrer-dans-le-catalogue) signé contre le quantique et application d'exemple signée par une autre clé faits ; restent UDP, IPv6 et contrôle de congestion, GPU dans `bo`, deux versions majeures d'ABI servies ensemble, une première application écrite par quelqu'un d'autre.
6. **Matériel.** Une deuxième machine réelle, puis une par constructeur ([matrice](MATERIEL.md)). Gestion d'énergie, son HDMI, Wi‑Fi autres qu'Intel AX200.
7. **Assistant.** Il agit après accord ; reste à comprendre plus de formulations et à répondre aux « Pourquoi ? » depuis l'historique du point 3, sans jamais laisser le modèle agir.
8. **Cyber et quantique.** Audit extérieur de la cryptographie, clé de production, ML‑KEM dans Nautile, `/persist` chiffré lui aussi (point 2).
9. **Réglages complets** ([audit](REGLAGES.md)) : appairage Bluetooth, date et langue.
10. **Navigateur au quotidien** : mémoire bornée sur une longue session, téléchargements, TF1 et SoundCloud.

Un jalon se ferme sur un comportement mesuré, au SHA et sur le matériel nommés.
