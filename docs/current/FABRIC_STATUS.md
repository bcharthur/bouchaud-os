# Fabric au 24 décembre 2026

Un Fabric est un chantier avec des invariants, des bancs et des critères de clôture. Code : `main` après #550 (`f7da3164`). Campagne FULL de référence : `d1fee261`, [exécution 51535341702](https://github.com/bcharthur/bouchaud-os/actions/runs/51535341702), où tout réussit sauf les primitives P13 SMP1 strictes (`NON_QUALIFIANT`). **Aucun Fabric n'est clos.**

| Fabric | Invariant | Prouvé | Manque pour clore |
|---|---|---|---|
| **CPU** | tout fil prêt est élu vite, aucun n'est perdu | bancs KVM SMP1/2/4 ; 100 images/s sous charge à 99 % sur le Trigkey | réveil tardif rare en SMP2 et SMP8, cause non prouvée ; P13 SMP1 qualifiant ; endurance physique |
| **Memory** | aucune page rendue avant les acquittements ; rien ne fuit | `pages_perdues=0` (KVM SMP1, SMP4) ; fork en copie à l'écriture | 24 h physiques ; croissance du Compositor expliquée |
| **Storage** | une erreur de barrière empêche la validation | bancs Unix/FS ; coupure à chaque écriture d'une clé USB (HOST) ; 34 Mo écrits et relus sur clé réelle | coupure de courant sur le SSD ; mise à jour par clé USB lente |
| **GPU** | un processus ne voit ni ne casse la mémoire d'un autre | 8 essais d'abus sur 8 refusés sur le Trigkey (`5bef0a19`) : tampon libéré, restes de mémoire vidéo, ioctl malformés, registres, blocage d'un client pendant qu'un autre dessine | quota de mémoire vidéo ; 24 h avec une application 3D |
| **Console** | pertes signalées = pertes réelles | `lignes_perdues=0` sur 47 relevés | inondation du journal par une application |
| **CI/CD** | une décision s'appuie sur des preuves du même SHA | la garde de publication refuse un SHA sans FULL ni nuit verte (HOST) | une campagne FULL entièrement verte sur `main` |

Bancs et contrats : `tools/ci/fabric_contracts.json`. Politique : [CI et preuves](CI_AND_PROOFS.md). Détails : [CPU](CPU_FABRIC.md), [GPU AMD](PILOTE_AMD_3D.md), [stockage](STOCKAGE_S1.md).
