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

## Contrats de ressources — 4 décembre 2026

Memory : backing fichier, fautes à la demande, VMA, COW, références de frames et shootdown TLB. Voir [Memory Fabric](../architecture/MEMORY_FABRIC.md), [VMA Engine](../architecture/VMA_ENGINE.md) et [ordre des verrous SMP](../architecture/SMP_LOCK_ORDER.md). Premières tranches #383/#384 intégrées ; la restitution des tables vides de #379 a été portée dans #397. La carte VMA et les shootdowns ciblés de #406 sont intégrés.

CPU : files par cœur, préemption, réveils et comptabilité, vDSO et invalidations ; [CPU_FABRIC.md](CPU_FABRIC.md) conserve les preuves #384 et #387. Endurance et incidents d’élection restent à attribuer ; ne pas assimiler un banc de réveil à la latence produit.

ABI native : version noyau 1.8, contrat [NATIVE_ABI.md](NATIVE_ABI.md), distinct de Linux/POSIX. Le registre de preuves [FABRIC_STATUS.md](FABRIC_STATUS.md) sépare les candidats et les intégrations.

## Invariants observés statiquement
- `runqueue.rs` : deux bandes, 1024 emplacements et identités publiées ; vol de travail ; `ordonnancement.rs::remet_si_perdue` réinsère les tâches Ready éligibles perdues, avec demande de reschedule distant si nécessaire. Cela n'exclut pas toutes les courses d'élection.
- `page_cache.rs::retain_frame` vérifie sous verrous l'identité de la frame avant incrément ; `release` refuse une restitution sans entrée ou un double release ; récupération des pages via `reclaim_pages`. L'invariant de durée de vie sur tous les chemins fork reste à vérifier par appelant.
- `cow_faute.rs::casse_cow_courant` publie la nouvelle PTE via `prepare_casse_cow`, effectue l'invalidation TLB puis restitue l'ancienne frame. La branche de manque mémoire délègue à la politique OOM.
- `lifecycle.rs` récolte les zombies orphelins sans adoption par init. Le parent vivant conserve wait4.
Sources : [`src/kernel/scheduler/runqueue.rs`](https://github.com/bcharthur/bouchaud-os/blob/11c5b17ebc2d1e9ee0cf3d1851452e938bb2ea6f/src/kernel/scheduler/runqueue.rs), [`src/kernel/process/thread/ordonnancement.rs`](https://github.com/bcharthur/bouchaud-os/blob/11c5b17ebc2d1e9ee0cf3d1851452e938bb2ea6f/src/kernel/process/thread/ordonnancement.rs), [`src/kernel/memory/page_cache.rs`](https://github.com/bcharthur/bouchaud-os/blob/11c5b17ebc2d1e9ee0cf3d1851452e938bb2ea6f/src/kernel/memory/page_cache.rs), [`src/kernel/process/thread/cow_faute.rs`](https://github.com/bcharthur/bouchaud-os/blob/11c5b17ebc2d1e9ee0cf3d1851452e938bb2ea6f/src/kernel/process/thread/cow_faute.rs), [`src/kernel/process/thread/lifecycle.rs`](https://github.com/bcharthur/bouchaud-os/blob/11c5b17ebc2d1e9ee0cf3d1851452e938bb2ea6f/src/kernel/process/thread/lifecycle.rs).
