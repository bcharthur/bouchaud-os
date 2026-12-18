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

## Second défaut, masqué par le premier : fausse fin de fichier sur un tube
`read()` testait « vide » sous un verrou, puis prenait les octets sous un
second. Deux lecteurs d'un même tube : le perdant rendait 0 alors que des
écrivains existaient. `cargo` : « early EOF on jobserver pipe », sans
`PROCESS_FAULT`. Les 6 réussites ci-dessus ne suffisaient pas à l'exclure.

Correctif `12c9c877` (BOUCHAUD_TUBE_LECTEURS_V1) : test et prise sous le même
verrou. `tube-atomicite-probe` a une phase à 8 lecteurs pour 3 jetons.

| PHYSICAL (Trigkey) | `2679ea60` sans correctif | `366a21c8` avec |
|---|---|---|
| Lecteurs recevant une fausse fin | 8 / 8 | 0 / 8, trois passes |
| `cargo check` complet, 16 jobs | 2 échecs sur 11 | 25 réussites sur 25 |
| `cow-perimee-probe 40 10` | PASS | PASS |

## Train d'intégration `chore/train-apres-430`
#430 + #433 #434 #435 #437 #438 #439 #440 #441 #444 #445 #446 #447 #448 #450 #451.
Hors train : #449 (règles de CI, qualifiées à part).

Défauts d'intégration, invisibles à la fusion git, vus sur le Trigkey :
- « Taches » et « Logiciels » portaient le même `kind` ; la compilation le refuse désormais.
- #447 parcourait `0..MAX_NODES` alors que #430 a rendu la table du RAMFS
  dynamique : coller un dossier redémarrait la machine (`d94cda9d`). Corrigé
  dans `b8b1cf2a`, garde étendue.

PHYSICAL à `b8b1cf2a`, QUALIFIE_PHYSIQUE : Fichiers (copier, coller, renommer,
corbeille, restaurer), Tâches, Ladybird sur Wikipédia, `cargo check` à 16 jobs.
Cadence relevée à `1592b49e` : 0 image en retard sur 311, bureau peu chargé.
Fluidité sous charge : NOT_RUN.

## Connu, non traité
`storage / unix-fs`, cas « retard » de `run_nvme_parallele.sh` : rouge une fois
à `3bdfaa49` (quatre lectures bloquées derrière celle que nbdkit retient). Les
réponses reviennent dans l'ordre 30, 31, 32, 33 : le blocage est côté hôte du
banc, pas dans le pilote. Vert sur les deux SHA précédents.
