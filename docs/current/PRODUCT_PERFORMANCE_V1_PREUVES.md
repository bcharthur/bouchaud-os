# Product Performance V1 — premières preuves, 2026-11-29

État partiel, non qualifiant pour une optimisation. Référence GitHub : main `95ab0678d7a60d419a2bc26f573b5fe1329e2742`. Les preuves historiques restent intactes. #386 reste bloquée sur les runners admissibles ; ne pas fusionner.

## Décompte indépendant des producteurs sur la campagne produit KVM

Source : [archive du run 46246313007](https://github.com/bcharthur/bouchaud-os/actions/runs/46246313007/artifacts/15304722090), fichiers `1-base/serial.log` et `6-base/serial.log`. Comptage avec `tools/perf/audit_producteurs_serie.py` de la tête #389 `02ce6e12f8c69312310f850e76e4732a952d06a0`. Les octets comprennent préfixes et séquences de couleur. Les fréquences utilisent les horodatages à la seconde entre première et dernière occurrence ; elles ne représentent pas des pointes instantanées.

| Producteur | 1-base événements / octets / événements/s | 6-base événements / octets / événements/s |
|---|---:|---:|
| M9_RS_START_RECU | 72 / 9 296 / 1,143 | 72 / 9 296 / 1,143 |
| M9_RS_STATE | 288 / 26 688 / 4,571 | 288 / 26 688 / 4,571 |
| LB:FRAME | 148 / 23 352 / 2,085 | 145 / 22 503 / 2,042 |
| Total journal | 3 703 / 525 338 | 3 708 / 525 784 |

Ces trois groupes représentent respectivement 11,30 % et 11,12 % du volume brut dans ces deux parcours, et non les 53–56 % attribués à l'ensemble des marqueurs Ladybird dans les anciens journaux WHPX : scénario et ensemble de marqueurs différents. Les coûts de formatage, copie, verrou, UART et réveils ne sont pas isolés par ces journaux ; aucune attribution CPU ne peut en être tirée.

`M9_RS_START_RECU` décrit la réception de chaque requête et son URL ; `M9_RS_STATE` suit les transitions par requête. Ils sont conditionnés par `BOUCHAUD_M9` ; la transition DNS vers Error sert au classement E2E. `LB:FRAME` est déjà échantillonné (premières trames puis une sur 64) et la preuve de molette est distincte. Les bancs E2E, BrowserHost et `surface_declencheur.py` consomment ces marqueurs. Les identifiants, transitions et trames peuvent changer même si les états ou rectangles se ressemblent : leur simple déduplication ne garantit pas une information équivalente.

La priorité est d'instrumenter le coût par producteur et de distinguer diagnostics courants, erreurs et preuves, puis de comparer une modification avec le même artefact Ladybird, le même parcours et des témoins de perte, ordre, corruption, saturation et arrêt. Pas de gain annoncé à ce stade.

## Décision provisoire #389

Ne pas intégrer les commits de capacité ni de vidange en tant qu'optimisation générale. Dans la [campagne nominale](https://github.com/bcharthur/bouchaud-os/actions/runs/46246898685), KVM SMP4 : médiane des pics d'émission 1 111 / 4 480 / 4 599 ms, référence / capacité / vidange ; les attentes producteur disparaissent. Dans le [parcours produit](https://github.com/bcharthur/bouchaud-os/actions/runs/46246313007), première trame 2 297 ms dans les trois bras et première molette 125 ms sur référence, jusqu'à 378 et 631 ms. Deux observations par bras ne qualifient pas les queues de distribution. L'intégrité et l'arrêt obtenus constituent des preuves utiles, mais ne démontrent pas de gain global ; les deux changements restent expérimentaux et la PR reste ouverte.

## Reprises historiques ciblées

- [#361](https://github.com/bcharthur/bouchaud-os/pull/361), brouillon : sélection et vérification du périphérique, surfaces Skia imbriquées et lecture partielle des dommages. Le chemin principal conserve readPixels : ni zéro copie ni accélération matérielle démontrés. Requalifier avec les backends réellement identifiés et mesurer les copies avant adoption.
- [#354](https://github.com/bcharthur/bouchaud-os/pull/354), brouillon en conflit avec main : réutilisation bornée des contenus confirmés par demi-zone et comparaisons hors spinlock. Les deux barrières restent nécessaires. La PR rapporte une médiane fsync de 15,116 à 5,548 ms dans un micro-banc TCG et huit coupures réussies sur une ancienne tête ; ce n'est pas une mesure de réactivité Ladybird. Isoler le correctif, résoudre les conflits et refaire les témoins de coupure et mesures produit avant adoption.

## Limites et prochaine action

L'hôte d'analyse n'expose pas /dev/kvm. Aucun nouveau parcours complet, correctif fonctionnel, avant/après, test WHPX ou test matériel n'est revendiqué ici. Les autres PR historiques, la chronologie complète, la fixture unique, les commandes Windows vérifiées et l'image physique restent à produire. Ne pas fusionner cette branche de preuves comme si elle qualifiait Product Performance V1.
