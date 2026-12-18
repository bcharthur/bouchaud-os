# Passation — défaut P0 « cargo -j16 » : banc fork+exec concurrent (2026-12-17)

Base : `9de1a4ac` (#430). Branche : `fix/fork-concurrent-cow`. Environnement : conteneur cloud, **TCG uniquement** (pas de /dev/kvm).

## Niveau de preuve
| Élément | Niveau |
|---|---|
| Correctif `TlbInvalidation::execute` (vidage local si migration de CPU) | compilé (`cargo check`, `cargo bootimage`), TCG sans régression observée |
| Banc fork+exec concurrent (C et Rust musl) | TCG ; **KVM : NOT_RUN** |
| Cause racine du défaut cargo | **NON DÉMONTRÉE** |
| PHYSICAL | **NOT_RUN** |

## Ce qui a été joué (TCG, SMP 4/8/16, noyau `9de1a4ac` puis noyau instrumenté)
- Sonde C (`fork-concurrent-probe`) : écrivains vérifiant des marques par page, malloc/free à motif, ballast, registre partagé A/B, lecteurs de tubes, lanceurs fork+exec, churn mremap/MADV_FREE/threads. 0 corruption sur ≈ 15 000 fork+exec cumulés, aucun `PROCESS_FAULT`, la fenêtre C22 (`cow_pendant_invalidation_fork`) fortement exercée (≈ 2 000 passages).
- Sonde Rust musl (`fork-concurrent-rust`, `Command`+`pre_exec` donc fork, chaînes alloc/vérif/free inter-threads) : 0 corruption.
- Contrôle négatif : `--features banc-tlb-faute` (1 shootdown sur 16 acquitté sans vidage) → la sonde détecte la corruption en ≈ 10 s. Le banc est donc sensible aux défauts de TLB périmé.
- Pression mémoire (`-m 1024`, ballast 120 Mio) : le chemin OOM tue le fautif (code 139), sans exécution sur mémoire incohérente. Piste écartée.

## Anomalie latente identifiée (non démontrée comme cause de cargo)
`TlbInvalidation::execute()` s'exécute après relâchement de `Mm`, éventuellement sur un autre CPU que celui où les PTE ont été modifiées ; `demande_shootdown` exclut le CPU courant, donc le CPU d'arrivée, s'il est dans le masque, n'est jamais vidé. Correctif : `origine` mémorisée, vidage local si `cpu_index() != origine`. Compteurs `invalidations_migrees` / `_exposees` dans `[MEM-COW]`. Probabilité observée sous TCG : 0 (banc `banc-fork-migration` avec préemptions ciblées en rafale : migrations non atteintes dans la fenêtre).

## Signature physique (rappel, #432)
`hlt` dans le libc musl chargé en `0x4000…`, octets `f48b4818440fa3c1…` = asserts de mallocng (`avail_mask`/`freed_mask`) : le tas de cargo est corrompu (vue mémoire divergente ou frame libérée encore mappée). Aucun message imprimé (les asserts mallocng ne parlent pas).

## Reprise (retour d'Arthur)
Sur Linux natif avec KVM :
```bash
BO_QEMU_KVM=1 BO_SMP=8 tools/ci/run_fork_concurrent.sh <bootimage> 120 4 12 touche
BO_QEMU_KVM=1 BO_SMP=16 SONDE=rust BALLAST_MIB=16 tools/ci/run_fork_concurrent.sh <bootimage> 120 12 5
```
Qualification de réveils (inchangée) : `python3 tools/ci/reliability/preuve_reveils_locale.py <sha> --smp 8 --passes 10 --cpus-hote <liste>`.
Sur le Trigkey, candidat avec compteurs : lire `invalidations_migrees` et `invalidations_migrees_exposees` dans `[MEM-COW]` après un `cargo check` parallèle. Non nul = le correctif agit ; nul = chercher ailleurs (ordre suggéré : journaliser `PROCESS_FAULT` avec l'état COW de la frame fautive, puis `cargo -j2/-j4` pour borner le seuil de concurrence).

## Hygiène
`banc-fork-migration*` et `banc-tlb-faute` sont des fonctionnalités de banc, jamais livrées (comme `banc-fenetre-migration`). Aucune PR créée, rien fusionné, aucun seuil modifié.
