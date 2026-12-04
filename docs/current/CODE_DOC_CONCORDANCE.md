# Concordance du code et des documents au 4 décembre

La lecture ci-dessous est statique sur [main 9549e5f1](https://github.com/bcharthur/bouchaud-os/tree/9549e5f17035a6b5d5e03f4826f2e5a9ae5e9f38). Les colonnes indiquent où contrôler une affirmation et quelle preuve d’exécution consulter séparément.

| Question de revue | Source primaire | Conclusion et portée |
|---|---|---|
| Les deux démarrages lancent-ils les mêmes services ? | [main.rs](../../src/main.rs), [stage2.rs](../../src/platform/pc/stage2.rs) | Stage2 ne rend pas la main. Le fil de mesures et le vDSO y sont encore des deltas de #401 et #402. |
| Quelle version les clients voient-ils ? | [Noyau](../../src/kernel/native/abi/types.rs), [SDK C](../../userland/libs/bouchaud-sdk/include/bouchaud/abi.h) | 1.8 de part et d’autre. Le masque d’intérêt empêche le réveil systématique sur un canal inscriptible. |
| Quels mécanismes CPU et mémoire sont intégrés ? | [SMP](../../src/arch/x86_64/smp.rs), [carte VMA](../../src/kernel/memory/carte_vma.rs), [MM](../../src/kernel/memory/virtual.rs) | Rang d’insertion, IPI ciblés, invalidation en vol et ICR xAPIC protégés. La restitution des tables vides portée de #379 reste dans #397. |
| Les deux barrières conditionnent-elles le commit de données ? | [Persistance](../../src/fs/persistance/io.rs) | Leurs résultats sont ignorés dans main ; #397 reprend le contrôle de #390. |
| La console peut-elle signaler une perte au bon endroit ? | [UART](../../src/drivers/serial/uart16550.rs) | Global 64 Kio, différé 4 Kio/cœur. Les marqueurs ordonnés et compteurs de pertes en attente sont dans #405. |
| Qu’est-ce qui établit la confiance du chargeur ? | [Politique A/B](../../system/update-core/src/ab.rs), [anti-retour](../../system/update-core/src/anti_retour.rs) | Signature, relecture et plancher durable ont des rôles distincts. Un rollback local sélectionne un slot déjà installé. |
| Qui confirme la santé ? | [Services](../../userland/services), [noyau](../../src/kernel/update), [image](../../tools/release/build_trigkey_ab_image.sh) | Services natifs présents dans l’image A/B. OTA, confirmation et restauration ont des rapports physiques identifiés. |
| Que dessine le GPU ? | [Pilotes affichage](../../src/drivers/display), [rapport de composition](P10_GPU_COMPOSITEUR.md) | GOP sur Trigkey, scanout et VIRGL sous QEMU. Le backend Vulkan expérimental et le pilote AMD physique ont des niveaux de preuve distincts. |
| Où est appliquée la politique SMP8 ? | [Budgets d’endurance](../../tools/ci/reliability/budgets_endurance.py), [registre candidat](https://github.com/bcharthur/bouchaud-os/blob/25f7fae2a2fc54cef34bdc163974f6ab193646c7/tools/ci/fabric_contracts.json) | Mode NON_JOUEE intégré, preuve locale complémentaire du FULL définie dans #397. |

Le [registre des PR](PR_EVIDENCE_REGISTER.md) conserve les échecs et les références aux runs. Les [mesures](PERF_LADYBIRD.md) et le [journal physique](TRIGKEY_CAMPAIGN.md) portent les résultats d’exécution. L’[inventaire documentaire](../README.md) couvre aussi les historiques et pièces jointes conservés hors des références courantes.
