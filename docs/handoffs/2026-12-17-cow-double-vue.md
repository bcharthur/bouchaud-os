# Passation : défaut P0 « cargo -j16 » (2026-12-17)

## Cause
`prepare_casse_cow` publiait la PTE inscriptible vers la frame neuve avant
l'invalidation des autres cœurs. Un fil écrivait dans la frame neuve et rendait
un verrou ; un autre le prenait et lisait encore l'ancienne frame par son TLB.
Le tas d'un processus multi-fils devenait incohérent (asserts de mallocng).
Même défaut depuis la page zéro, sans aucun `fork`.

## Correctif (BOUCHAUD_COW_SANS_DOUBLE_VUE_V1)
Frame neuve posée en lecture seule, invalidation acquittée sous `Mm`, puis
écriture ouverte. L'attente de `SpinLock` sert les shootdowns quand les
interruptions sont masquées.

## Mesures PHYSICAL (Trigkey, 16 CPU)
| | `b98e7811` (#430) | `3bdfaa49` (#430 + correctif) |
|---|---|---|
| `cow-perimee-probe 40 6`, lectures périmées | 101 815 / 245 760 | 0 / 245 760 |
| `cow-perimee-probe 40 10`, lectures périmées | 215 785 / 409 600 | 0 / 409 600 |
| `cargo check` complet, 16 jobs | 2 plantages sur 2 essais valables, en 1 à 3 s | 6 réussites sur 6, 55 à 58 s |
| `cargo check` complet, `-j1` | non rejoué | réussite, 114 s |
| `PROCESS_FAULT` pendant les essais | 7 | 0 |
| Qualification Physical Lab | QUALIFIE_PHYSIQUE | QUALIFIE_PHYSIQUE |

Deux autres essais sur `b98e7811` ont échoué sur « Permission denied » : `/tmp`
refuse l'exécution, sans rapport avec ce défaut. `invalidations_migrees` est
resté à 0 : le correctif TLB de #430 n'agit pas sur ce défaut.

## Reste à faire
- La branche de cette PR part de `main` : compilée, gardes HOST ; KVM et
  PHYSICAL NOT_RUN à ce SHA. Les mesures portent sur `3bdfaa49`.
- Latence des casses COW sous charge (P13) : NOT_RUN.
