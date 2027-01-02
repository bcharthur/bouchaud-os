# Bouchaud OS — reprise du 31 décembre 2026

**Décision de livraison — suspendue.** Base de développement `080e8c1a` (main, PR 647). Le Trigkey rapporte `b6b14ad37214`, boot 12730273458237648160, santé confirmée par BRDP. Le dernier dossier du laboratoire, `20261231-174401-b6b14ad37214`, rattache ce préfixe à `b6b14ad37214db6a1eae7f5a266b73acb9ec3d75`. Ce candidat d'intégration précède les changements de cette reprise. Aucun déploiement, reformatage, redémarrage physique ou changement de slot pendant la reprise.

## Conservation et dépendances

115 worktrees initialement, dépôt commun `~/stabilisation/.git`. Aucun AGENTS.md suivi sur la base de travail. Références actualisées sans élagage. Le bundle du 31 à 18 h 10 présente 737 références. Les deux patches correspondent octet pour octet. Documents et journaux privés à conserver hors de GitHub. Les chemins relatifs du dossier de preuves ci-dessous partent de la sauvegarde de reprise de l'hôte.

| Branche initiale | Tête | Commits absents des références distantes | Dépendances et décision |
|---|---|---:|---|
| fix/consentement-scelle | b358d387 | 1 | #649 sur b9e96a80. Rejouer le test de santé avant publication. |
| fix/nautile-video | 0a797cb8 | 6 | #648 sur 2de58170. Rejouer l'oracle complet. |
| features/usb-ring3 | bf7f5319 | 8 | Partage 08f6b027 avec #649. Comprend le contrôle des effacements. |
| features/plus-de-place | b6b14ad3 | 22 | Inclut Nautile local, USB jusqu'à 3b8487a3, sceau jusqu'à 08f6b027 et migration 3adf7eb4. Ne pas fusionner cet ensemble. |
| essai/nuit | 74acca13 | 22 | Diverge de 283 commits côté main. Examiner les équivalences avant tout report. |
| fix/adresse-qui-deborde | 080e8c1a | 0 | Patch non commité, isoler avant revue. |

Les comptes se recouvrent, avec 46 commits locaux distincts avant publication. Les six fichiers suivis modifiés sont listés dans usbd.status et debord.status. Aucun fichier indexé. Les 65 fichiers non suivis de ci-locale-2 et les deux de fix-nvme sont dans deux archives tar vérifiées par comparaison. Le répertoire lab contient les campagnes, les constructions et les données de déploiement. L'inventaire de premier niveau figure dans lab. Aucun nettoyage. Les fichiers ignorés des autres worktrees ne sont pas inclus dans cette sauvegarde différentielle.

## Priorités et preuves

1. **P0.4 — installation, #650, 319c6db0.** Les correctifs f1851cc3 et cf876a43 existent sur main sous 5dc7cfb3 et dd04f337. Leur échantillonnage des extrémités manquait le bloc 5001 d'un disque de 10003 blocs. HOST avant, trois échecs dont lecture impossible prise pour du vide. Après, quatre tests ciblés réussis, 31 tests GPT réussis, garde et cargo check réussis avec 99 avertissements. Le contrôle parcourt tous les blocs pour conclure à la vacuité et demande EFFACER pour toute GPT occupée, même une ESP seule. Coût linéaire en taille sur disque vide. Uniquement la fonction de lecture a été exécutée sur support simulé. NOT_RUN pour la preuve intégrale de non-écriture, le changement de cible, les erreurs de barrière, la restauration après coupure et la latence sur grand volume. Rejouer run_installation_qemu.py avec une image A/B issue de la PR, successivement avec --donnees-milieu, --mbr, --etranger, --sata et le profil --lab-nvme sur disques virtuels distincts.
2. **P0.1 à P0.3 — consentement, frontières et services.** Commentaire de revue #649 sur la répétition traité par b568f2ac. Le test conjoint dépend du travail USB non intégré. Vérifier séparément les voies natives, POSIX, RPC et récupération pour droits, catalogue, données, formatage, paramètres, fichiers et Assistant. Pour chaque service, établir droits, révocation, quotas, arrêt, DMA encore active et redémarrage. NOT_RUN pour les captures applicatives, la loupe, GOP, DCN, virtio, les buffers GPU et la panne mémoire sur la version finale. Exclure les images de laboratoire des livraisons.
3. **P0.5 — stockage.** 3adf7eb4 revérifie la copie et les droits. Les 24 coupures indiquées dans le commit restent à reproduire. Sur copies virtuelles, croiser concurrence source et destination, liens, conflits, UID/GID, disque plein, commit refusé, arrêt à chaque barrière, lien final et seconde reprise. Comparer les octets et métadonnées après remontage, conserver la source jusqu'à durabilité démontrée. Inclure /avant et sauvegarde USB. NOT_RUN.
4. **P1.1 à P1.4 — noyau et applications.** Le job 164034793882 de main échoue sur trois assertions audio, dont la réouverture. 08f6b027 modifie le banc sur une autre branche. Le job 164106498302 de #649 échoue deux fois sur la première trame. b358d387 traite la sortie avant retrait de fenêtre, et le rejeu ci-dessous distingue cette correction du défaut de mesure. Rejouer SIGCHLD b9e96a80 sous charge avec masques et réutilisation des identifiants. Le patch debord concerne la compatibilité Linux et le banc de commandes. Les pannes et relances avec verrous ou DMA restent NOT_RUN.
5. **P1.5 à P1.8 — Nautile.** Revue #648 sur le rayon traitée par 064441c0. Sur 0a797cb8, HOST avec Clang et Skia, 6000 images d'ombres identiques. Répartition et zones modifiées passent ASan/UBSan hors ptrace. Le dessin parallèle passe son critère relatif sur 200 images avec 982 pixels visibles différents, contre 1202 pour son témoin. Il ne démontre donc pas une égalité pixel par pixel. Flou réduit testé. Le rejeu de sites est décrit plus bas. NOT_RUN pour la comparaison indépendante des contextes, la ventilation des 3,4 ms, les fuites, H.264, audio et vidéo 1080p60. Conserver codec, séquence, résolution, taille, charge et fréquence identiques pour les comparaisons. Mesurer CPU, temps mural, attentes et présentation séparément.
6. **Phases 4 et 5 — NOT_RUN.** Reprendre AUDIT_12_CHANTIERS.md et BROWSER_COMPATIBILITY_ROADMAP.md. Établir la base de confiance résiduelle avant extraction réseau et stockage. Couvrir TCP, UDP, IPv6, DNS, TLS et Relais par clients identifiés. Qualifier catalogue, SDK, accessibilité, Assistant et parcours de récupération. Reporter le prototype énergétique après stabilisation. Comparer politique classique et prototype à charge identique, avec échéances, réveils, températures, latences et joules par tâche au wattmètre. Les compteurs logiciels restent des estimations.

## Dossier pour l'auditeur du stockage

Aucun audit externe obtenu. Sources à figer avec Cargo.lock, la chaîne Rust et les options du profil de production. Sur b6b14ad3 les 21 suites de tools/fs ont exécuté 204 tests HOST sans échec, dont sept de conformité fonctionnelle du format chiffré. Le disque GPT témoin vient de tools/ci/fabrique-disque-gpt.py. Les résultats incluent la durabilité simulée, les commits interrompus, la réécriture différée et les métadonnées. Ils ne qualifient pas un contrôleur réel.

| Périmètre | Pièces disponibles | Preuves encore requises |
|---|---|---|
| Format | src/fs/chiffre_format.rs, tools/fs/test_chiffre_format.rs | Vecteurs d'interopérabilité archivés par version, compatibilité en lecture et cas de refus |
| Confidentialité | src/fs/chiffrement.rs | Cartographie des superblocs et en-têtes en clair, volumes précédents, /avant, journaux de conversion, sauvegardes et données supprimées |
| Gestion des clés | tools/ci/banc_chiffrement.py | Cycle de vie du mot de passe, clé de secours, secrets Wi-Fi et Bluetooth, rotation, verrouillage, déverrouillage refusé, absence de secrets dans les diagnostics |
| Intégrité et reprise | atelier.rs et banc de conversion | AES-XTS ne fournit aucune authentification. Documenter séparément les garanties de chaque structure, la restauration après coupure et le comportement quand la vérification est impossible. |

Utiliser des données synthétiques et un volume virtuel neuf par interruption. Garder les empreintes des fichiers avant et après remontage, le numéro d'étape, les erreurs, le verdict, la version binaire et les conditions du test. Exclure clés, jetons, codes et captures privées des pièces partagées.

## Campagnes et reprise

Les 12 journaux historiques serie-9120000.log à serie-9125500.log contiennent chacun ASSAUT_FIN pour 500 manches avec zéro processus impossible à tuer. L'image de reprise boot-sig2.bin porte l'empreinte SHA-256 `e32b0233a853982ccf5c352c88ddce208dce40fc58c60241b4b72f491decac27`. Son commit de construction reste inconnu.

| Moteur | SMP | Première graine | Manches par configuration | Verdict |
|---|---|---|---:|---|
| QEMU/TCG | 1, 2, 4, 8 | 9345000 | 12 | 48 manches réussies. Un premier essai sans répertoire temporaire accessible a échoué avant démarrage. |
| KVM | 1, 2, 4, 8 | 9350000 | 50 | 200 manches réussies. Quatre manches en parallèle par VM. |

Le corpus de graines est répété sur chaque variante. Il ne représente ni 248 graines distinctes ni une qualification de SIGCHLD. Pour reproduire, utiliser le banc de b6b14ad3, un TMPDIR accessible et un dossier neuf par commande. En TCG, employer --ensemble 1 sur SMP1 et 4 ailleurs.

```sh
python3 tools/ci/assaut_appels.py --boot "$HOME/lab/stab/boot-sig2.bin" \
  --sortie "$DOSSIER" --accel kvm --smp 4 --graine 9350000 --manches 50 --ensemble 4
```

**Endurance #651, 4c52c047.** Le banc perdait l'état en mémoire à la fermeture. Le point de reprise atomique conserve les observations et les interruptions. Les tests de laboratoire ont nécessité des sockets locales et Node natif. Le lanceur Docker isolé de l'hôte a causé deux échecs du relais OTA. HOST avec Node 22.14.0, 100 tests réussis, aucun ignoré. Le superviseur a aussi restitué un échec persistant. Une panne entre journal et point de reprise peut laisser des lignes supplémentaires. Archiver les deux.

PHYSICAL, précontrôle seulement. Processus Ladybird présents, aucune scène 3D identifiée dans l'échantillon, médiane de 34 images/s et compteur du fond absent. Ne pas interpréter ce relevé comme une mesure de référence. Avant l'essai, identifier les noms des deux processus, vérifier le compteur du fond et le SHA actif, réserver la machine sans déploiement concurrent et lancer depuis la branche #651. Remettre exactement la même commande après une coupure de l'hôte. Un trou supérieur à dix minutes invalide la campagne.

```sh
export BOUCHAUD_LAB_JSON="$HOME/.config/bouchaud-lab/lab-nvme.json"
export BOUCHAUD_LAB_DONNEES="$HOME/lab/donnees"
tools/lab/reprend_endurance.sh "$DOSSIER" "$NAVIGATEUR" "$SCENE_3D"
```

Exiger termine=true et verdict=PASS dans rapport.json. Conserver etat.json, releves.jsonl, rendus.jsonl, serie et suivi.log. Le banc ne couvre pas seul la thermique, l'énergie, la latence des clics ni la synchronisation audio. Pour les 50 démarrages, enregistrer à chaque fois type froid ou chaud, boot_id distinct, SHA, slot, santé, services et temps d'accès au bureau. Compter les échecs sans les remplacer. Campagne NOT_RUN. Aucun essai de coupure physique ni de bascule destructive sans accord et restauration indépendante.

Pour le matériel secondaire, conserver NOT_RUN par modèle jusqu'à inventaire des identifiants PCI/USB, version de firmware et branchement. Vérifier démarrage et reprise, entrées, audio analogique et HDMI, Wi-Fi, Bluetooth, concentrateurs, réseau prolongé, ACPI, capot et batterie. Utiliser des médias vierges dédiés pour NVMe et AHCI. RST non qualifié. Conserver des résultats séparés par matériel et par client Relais.

## Essai conjoint du consentement

**KVM, SMP4, f5cb9d64.** Branche fix/banc-consentement-conjoint issue de bf7f5319, incluant la reprise du patch usbd.patch (SHA-256 ac7b746c3281020cdd94bbcd2d88c0e6528f065c477f7b9d166a3da104859ae7). Cette branche dépend de travaux USB absents de #649. Aucune conclusion transférable directement à cette PR.

| Trace privée | Résultat et interprétation |
|---|---|
| joint.log | 23 contrôles réussis, 12 échecs. Les trois points du contrôleur Bluetooth déclenchaient les gestes USB pendant les séquences légitimes. La réponse légitime était également empêchée. Conserver ce cas de déni de service. |
| joint2.log | Mauvais appel à la méthode de lecture du banc. Erreur d'instrumentation corrigée. |
| joint3.log | 36 contrôles réussis, deux échecs. Les 118 séquences du clavier ont coïncidé avec le répit. Le scénario ne prouvait pas la saisie effective d'un code erroné. |
| joint4.log | 43 contrôles réussis. Le modèle hostile de laboratoire démarre sur la tablette et s'arrête à son retrait. Trois refus provoquent le répit. Le clavier Bluetooth continue après le retrait et le répit. Le clic de confirmation impose un code, le noyau relève les fautes, refuse et n'accorde aucun droit. 179 séquences émises. |

Le bureau est hostile durant toute l'épreuve. USB et Bluetooth sont sollicités successivement. Un clavier virtuel passe par bluetoothd. Cette épreuve ne remplace ni une corruption arbitraire de bluetoothd ni un contrôle physique. La saturation des entrées reste un risque de disponibilité. Le panneau est comparé aux pixels magenta de l'écran QEMU. Le code est journalisé uniquement par la voie de diagnostic du profil hostile pour ce banc. Ne pas publier ces journaux, ni livrer cette image. La commande Bluetooth garde et sa portée en production doivent être revues avant intégration.

```sh
cargo bootimage --features banc-bureau-hostile
python3 tools/ci/banc_question_scellee.py --accel kvm --smp 4 --boot "$COPIE_IMAGE_LAB" --sortie "$DOSSIER_NEUF"
```

Image de laboratoire SHA-256 `51d8fd4d5a7f950cccc11ac181e77d9cb0bbf69c8408485c178307b2ab915dd0`. La construction précède le commit, le patch final correspond aux sources testées. HOST sur la même base, 6 tests de question, 21 de permissions et 20 de disposition d'installation réussis.

## Résultats après actualisation des deux PR

**#649 — 00fefc25.** Même image b358d387 dans deux machines KVM SMP4, SHA-256 `bf678d79ab05fe5d6445a1fb4b64c0d4c2542b1484b9a23ee6e6fa0195d9cd49`. Dans apps/serie.log, le PID 27 annonce Outil puis livre une trame 700 × 480 avec un titre vide. L'ancien banc attendait le titre sur cette seconde ligne en acceptant tout PID. Ce défaut de corrélation explique trois échecs locaux, sans certitude sur le journal série de la CI antérieure. Le nouveau banc relie le chemin exact, le titre annoncé et la première trame non vide au PID de chaque lancement. HOST, cas négatifs sur PID, titre et dimensions. KVM, apps.log 29/32 puis apps2.log 32/32 avec conservation des données, validation de la fermeture, éditeur différent, instance unique, crash de la version 1.2 et restauration de 1.1 avec ses données. Le commit final modifie uniquement le banc. Une trame livrée ne prouve pas sa présentation physique. Les coupures, les changements de format et la politique de santé à long terme restent à qualifier.

**#648 — 0a797cb8.** L'échec HOST du job 164068353524 provenait de AK/StdLibExtras.h absent du banc autonome. Le changement de 183ee171 couvre cette compilation. 20 suites C++ sans Skia et trois avec Skia réussies. Les empreintes des fichiers du manifeste local de Ladybird ont été vérifiées. Producteur 0a797cb8, amont cdfe5f858eb5fc64a8d9d3fcc247d71b03fbd1f6. KVM avec le noyau b358d387, configuration mixte explicitement limitée au test du navigateur. Sur 90 secondes par site, Example 4 trames, Wikipédia 8 et YouTube 8, sans écart signalé et sans crash de navigation. Le déplacement de la comparaison après toutes les boîtes est cohérent avec le code de reconstruction. Le banc ne compte pas les appels de cette comparaison. Il ne prouve ni la disparition de l'écart historique sur sa scène précise, ni l'absence de divergences sur toutes les transformations. Une page YouTube peinte ne prouve aucune lecture 720p60 ou 1080p60.

```sh
# Dans un worktree de test sans scénario préexistant, avec copies dédiées.
BO_ORACLE=1 BO_QEMU_ACCEL='-enable-kvm -cpu host' bash tools/ci/run_ladybird_sites.sh "$BOOT" "$NATIVE"
python3 tools/ci/banc_installation.py --accel kvm --smp 4 --boot "$COPIE_BOOT" --sortie "$DOSSIER_NEUF"
```

La première commande utilise les outils de #648. La seconde utilise ceux de #649. Pour l'installateur, exécuter sur #650 `python3 tools/ci/test_installation_vacuite.py`, `python3 tools/verifie-installation.py` et `cargo check --offline -j 3`. Pour #651, `python3 -m unittest discover -v -s tools/lab` avec Node natif accessible. Pour reproduire la matrice de stockage, utiliser le début de tools/ci/run_host_tests.sh sur b6b14ad3 avec BO_DISQUE_GPT défini.

## Empreintes des preuves locales

Le dossier privé est conservé sur l'hôte de développement sous `~/bouchaud-preuves-20261231-Lpw0`. L'archive des preuves est distincte du bundle Git. Les journaux d'échec sont conservés. Une empreinte permet de comparer une pièce remise à l'auditeur, sans rendre publics ses contenus de laboratoire.

| Fichier | SHA-256 |
|---|---|
| apps.log | `93711424987b07fffc7b3ce34a1de757be8f03017adf055d5348451f7ee364cf` |
| apps2.log | `5922d7df30dc9571cb8ab4e85e2077c98031e4f4164c14d798bf30f5c4c5402f` |
| joint.log | `89fce7244268e6c5549b5cf2a4075628efd7cb5759c80ec43fa1135f99234e80` |
| joint2.log | `3be7b100a2df64ce1c1555b31d289f4168db621fd6cda43dba93e8574ae39919` |
| joint3.log | `cc99913d9d7faaa07f94e199c3261d997a573b550c7a98a6b6565c4a3eadda1e` |
| joint4.log | `76ad304040c2294d3788bf7e5fba1bf09267978208196759037488965df9c52c` |
| sites/oracle.log | `4abefe1f0908b86cb288215546d7f2ada48b95a879092f9f17df79a315aad8f2` |
| ombre_texte.log | `33c84d8373015f3eed50af8b7094a5aebfe508eb158a53992e0ab1ce0f097f11` |
| dessin_parallele.log | `9169aa7dc0b21aa9c2fbd11d449164b8c5cdb67b98b2787bb9608e6e9e576a92` |
| tests_lab4.log | `5f4fc6b4010f8ce26cc8648c882e5558b8e0b9528e0a597d932f2e732bde29f0` |
| check3.log | `5bd279cdca594d42b9f29a8853eed329a9a1d43f5cc9e01fb3f404c1d9132eed` |

## Décision de reprise

À 17 h 40 UTC, GitHub confirme les quatre têtes. Les contrôles sont encore ouverts, sans autorisation de conclure à une CI verte. PR #650 et #651 en brouillon. La CI principale du SHA 080e8c1a reste en échec. Aucun processus de qualification lancé ici ne reste actif, aucun déploiement en file initié par cette reprise. Les 31 commits locaux encore absents des références distantes incluent l'intégration et essai/nuit. Les patches de Claude dans usbd et debord sont inchangés. Le worktree sceau est resté sur b358d387 et la tête distante de #649 est plus récente.

À la reprise, exécuter `git fetch origin --no-prune`, puis `gh pr checks 649`, `gh pr checks 648`, `gh pr checks 650` et `gh pr checks 651`. Lire les premiers jobs fautifs avant les verdicts agrégés. Examiner en priorité la frontière de confiance de l'installateur, le délai de balayage, la disponibilité sous saturation USB et les voies de capture du panneau. Ne pas déployer le mélange des worktrees. Requalifier le SHA intégré après revue et CI. Prévoir un espace de construction supplémentaire avant une reconstruction complète de Ladybird, environ 7 Gio restaient sur le système de fichiers de développement au jalon.
