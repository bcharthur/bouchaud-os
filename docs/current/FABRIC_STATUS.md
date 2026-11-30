# Consolidation Fabric — état observé le 30 novembre 2026

Référence fonctionnelle historique : `95ab0678d7a60d419a2bc26f573b5fe1329e2742`. Main observé après #388 : `f718decd56f2d2c04c6dbf7870709c242b39352e`. Le diff entre ces deux SHA ne contient que deux documents ; CI Fast [46452993402](https://github.com/bcharthur/bouchaud-os/actions/runs/46452993402) et Non-regression Gate [46452992824](https://github.com/bcharthur/bouchaud-os/actions/runs/46452992824) réussis. Aucun transfert automatique des qualifications de l'ancien SHA au nouveau.

| Domaine | Intégration / preuve | Reste à faire |
|---|---|---|
| Memory | Premières tranches #383 fusionnées | #379, vérifier issue #385 ; pas de clôture globale |
| CPU | #384 et #387 fusionnées ; [CPU_FABRIC](CPU_FABRIC.md) | Endurance SMP4/SMP8 et attribution des anomalies |
| GPU | #391 ouverte, 12 workflows réussis au relevé | Vérifier intégration, provenance Vulkan exacte et preuve physique |
| Storage | #390 ouverte, 10 workflows réussis, Ladybird en échec | Localiser première erreur E/S et comparer main ; conserver durabilité |
| Console | #389 ouverte, 6 workflows réussis, C22 en échec | Faute 0x1400000000, swaps incomplets |
| CI/CD | #386 ouverte, FULL et Integration historiques en échec ; campagnes ciblées ultérieures réussies, endurance en file | NMI, fil console orphelin et qualification intégrale |
| Network, IPC, Intelligence | Directions futures, pas de nouveau Fabric engagé | Après consolidation ; IPC et réseau existants ne sont pas synonymes de Fabric qualifié |

Voir [contexte de reprise](../../BOUCHAUD_AI_CONTEXT.md), [issue #392](https://github.com/bcharthur/bouchaud-os/issues/392) et les [preuves CI](CI_AND_PROOFS.md). Les runs pull_request portent sur un commit de fusion de test ; vérifier checkout et artefact avant d'attribuer une preuve au SHA source. Pas de validation physique déduite de QEMU.

## Inventaire des PR ouvertes au relevé (hors future PR documentaire)

| PR | Objet | Tête | État |
|---|---|---|---|
| [#391](https://github.com/bcharthur/bouchaud-os/pull/391) | GPU Fabric — préserver le chrome pendant le défilement | `2cf134110c10` | Brouillon |
| [#390](https://github.com/bcharthur/bouchaud-os/pull/390) | Storage Fabric — réduire les écritures de persistance répétées | `30b2a90633c7` | Brouillon |
| [#389](https://github.com/bcharthur/bouchaud-os/pull/389) | Console et Télémétrie — mesurer la capacité et le drainage UART | `348446ab61b3` | Brouillon |
| [#386](https://github.com/bcharthur/bouchaud-os/pull/386) | CI/CD Fabric — orchestrer les premiers bancs et mutualiser le noyau | `38d5cb104cbc` | Brouillon |
| [#379](https://github.com/bcharthur/bouchaud-os/pull/379) | Mémoire : munmap rend les tables de pages devenues vides (corrige #377) | `9ae1954e72f0` | Ouverte |
| [#375](https://github.com/bcharthur/bouchaud-os/pull/375) | Réactivité 1 vCPU : journal série sans contre-pression, munmap/brk sans balayage, diagnostic des pics HID | `7d982ab2f0e0` | Ouverte |
| [#369](https://github.com/bcharthur/bouchaud-os/pull/369) | Qualification de l’intégration #367, #366 et #365 | `27c75985b068` | Brouillon |
| [#366](https://github.com/bcharthur/bouchaud-os/pull/366) | P0 WHPX — préserver le chrome pendant le scroll | `218a556c733d` | Brouillon |
| [#365](https://github.com/bcharthur/bouchaud-os/pull/365) | Ladybird — différer le réveil du parseur pendant le GC | `c43d00cf95f9` | Brouillon |
| [#363](https://github.com/bcharthur/bouchaud-os/pull/363) | Corréler le détenteur du verrou aux relevés QEMU | `d6ff2d1b4a40` | Brouillon |
| [#361](https://github.com/bcharthur/bouchaud-os/pull/361) | Ladybird Skia Vulkan — trames achevées et surfaces imbriquées | `dac3981b8b3e` | Brouillon |
| [#357](https://github.com/bcharthur/bouchaud-os/pull/357) | Ladybird CPU — classifier l’arrêt volontaire, borner les échecs EGL | `81f4e81a437c` | Brouillon |
| [#354](https://github.com/bcharthur/bouchaud-os/pull/354) | Persistance — réutiliser les contenus confirmés par demi-zone | `ba3db64724f1` | Brouillon |
| [#345](https://github.com/bcharthur/bouchaud-os/pull/345) | perf(P0): réduire les latences noyau et les rafraîchissements Ladybird | `6a214d093593` | Brouillon |
| [#341](https://github.com/bcharthur/bouchaud-os/pull/341) | Java : exception W^X bornée (JIT_RWX) et appels système de HotSpot | `9b4b9b4fecad` | Ouverte |

Ne pas fusionner, fermer ou supprimer ces branches sans revue de dépendances et décision du mainteneur.

## Mesures expérimentales (non intégrées)

GPU #391 : lectures 155 072 640 → 22 270 080 octets sur 240 trames ; Canvas 48 lectures 3659,1 → 21,8 ms. Storage #390 : NVMe P95 TCG SMP4 338,85 → 3,93 ms sur le banc dédié. Console #389 : drainage CPU 747,71 → 507,07 ms. Conditions et limites dans le contexte de reprise. Aucun de ces ratios ne constitue une accélération globale du navigateur ni une mesure physique. Les mesures CPU et Memory fusionnées restent décrites dans leurs documents dédiés.
