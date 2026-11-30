# Noyau et runtime

## SMP / scheduler
Multi-CPU, migrations, comptabilité, diagnostics et TLB shootdowns.

## Temps
TSC, contrôle PIT, horloge monotone et audits 1/10/60 s.

## Signaux
Masque par fil sur les chemins nécessaires ; SIGCHLD utilisé pour la
supervision navigateur.

## Mémoire
VMA, mappings paresseux, shared memory, page faults, RSS et surfaces.

## ABI
Compatibilité POSIX/Linux pour les ports, distincte de l'architecture native.

## Contrats de ressources — relevé du 30 novembre

Memory : backing fichier, fautes à la demande, VMA, COW, références de frames et shootdown TLB. Voir [Memory Fabric](../architecture/MEMORY_FABRIC.md), [VMA Engine](../architecture/VMA_ENGINE.md) et [ordre des verrous SMP](../architecture/SMP_LOCK_ORDER.md). Premières tranches #383/#384 intégrées ; #379 reste candidat. La restitution des tables vides n’est pas déclarée livrée par cette PR ouverte.

CPU : files par cœur, préemption, réveils et comptabilité, vDSO et invalidations ; [CPU_FABRIC.md](CPU_FABRIC.md) conserve les preuves #384 et #387. Endurance et incidents d’élection restent à attribuer ; ne pas assimiler un banc de réveil à la latence produit.

ABI native : version noyau 1.7, contrat [NATIVE_ABI.md](NATIVE_ABI.md), distinct de Linux/POSIX. Le registre de preuves [FABRIC_STATUS.md](FABRIC_STATUS.md) sépare les candidats et les intégrations.
