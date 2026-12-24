# CI, artefacts et qualification · 4 décembre 2026

## Politique effectivement publiée

Sur `9549e5f1`, GitHub protège main avec mise à jour stricte de la branche et quatre contextes requis : `fast-gate`, `integration-gate`, `reliability-gate`, `non-regression-gate`. La résolution des conversations est exigée. Le dépôt contient 27 fichiers de workflow. Le ruleset conservé sur disque est un modèle, l’API de protection donne la configuration appliquée. [Workflows au SHA](https://github.com/bcharthur/bouchaud-os/tree/9549e5f17035a6b5d5e03f4826f2e5a9ae5e9f38/.github/workflows) · [Runs après fusion](PR_EVIDENCE_REGISTER.md)

| Environnement | Ce que le résultat permet d’affirmer |
|---|---|
| HOST | Tests de politique, structures pures, SDK, gardes et mutations sur la machine de construction. |
| TCG | Démarrage et comportement du noyau en émulation logicielle, y compris les témoins négatifs. |
| KVM | Invité accéléré, topologie et ressources de l’hôte à rattacher au run. Le temps volé compte pour les mesures d’ordonnancement. |
| WHPX | Exécution QEMU accélérée sur Windows. Un test du sélecteur avec QEMU simulé ne qualifie pas WHPX. |
| PHYSICAL | Machine réelle, image, SHA, support et protocole nommés. Le verdict LAB est borné aux contrôles de son rapport. |

CI Fast donne le premier verdict de construction et de gardes. Integration, Reliability V3, Non-regression et les workflows de domaine sélectionnent leurs jobs selon l’événement et le diff. Nightly, endurance et qualification P13 ont leurs propres déclencheurs. L’absence de marqueur, une annulation ou une étape ignorée ne constituent pas une preuve. Pour un résultat, relever le SHA source, le checkout réellement exécuté, le SHA de l’image, l’événement, le run, la tentative, le job et son artefact. Exemple concret : le diagnostic C22 de #402 sur la tête `e8dcd54e` a exécuté le checkout de fusion `e01dc1164b572e619bbece36706278572a64262e`, 6/6 à 10 ms. [Journal C22](https://github.com/bcharthur/bouchaud-os/actions/runs/47171220940/job/144538127384)

## SMP8 et précision des réveils

#403 introduit dans l’analyse d’endurance le mode explicite `--precision-reveils non-jouee`. Le 17 décembre 2026 le mode a été étendu aux tranches hébergées SMP1, SMP2 et SMP4 (endurance 49842379315 : SMP2 158/162 et SMP4 159/163 cycles sains, SMP1 majoritairement non qualifiant ; un `QUALIFIE_ECHEC` reste un échec). En TCG hébergé SMP8 sur quatre fils, 78 cycles sur 78 de la tranche du run 47110712019 étaient non qualifiants pour la précision. Le mode permet de juger entièrement la stabilité et l’intégrité dans ces conditions. Un cycle sain mais non mesurable reste `NON_JOUEE` pour la précision. Un `QUALIFIE_ECHEC` mesuré reste un échec. La sonde, les seuils numériques et le mode strict par défaut gardent leurs critères. Depuis le 24 décembre 2026, la précision SMP2 se prouve aussi sous KVM local, avec les mêmes critères et seuils ; cette preuve s’ajoute au verdict hébergé, elle ne l’efface pas. La revue de politique de #403 a conservé le rouge de non-régression lié au fichier protégé. [Décision et revue](https://github.com/bcharthur/bouchaud-os/pull/403)

Sur l’endurance de la lignée #397, le run 47110712019 (`7253d729`) garde les échecs SMP4 et SMP8. Les runs ultérieurs de `310433e4`, `266bfa66` et `8810397b` ont une tranche SMP8 verte et une tranche SMP4 rouge. Ces résultats qualifient la stabilité hébergée de la tranche SMP8 dans le périmètre joué. La précision SMP8 nécessite la preuve KVM complémentaire. [Tranches sur 8810397b](https://github.com/bcharthur/bouchaud-os/actions/runs/47222945608)

## Profils du candidat #397

Le registre `tools/ci/fabric_contracts.json`, l’orchestrateur `bouchaud-ci.yml` et le Merge Gate décrits ici sont lus à `25f7fae2`. Le gate vérifie le SHA et la tentative du run, les archives requises et les campagnes externes. Le verdict en attente reste visible. [Registre du candidat](https://github.com/bcharthur/bouchaud-os/blob/25f7fae2a2fc54cef34bdc163974f6ab193646c7/tools/ci/fabric_contracts.json) · [Code du gate](https://github.com/bcharthur/bouchaud-os/blob/25f7fae2a2fc54cef34bdc163974f6ab193646c7/tools/ci/fabric_merge_gate.py)

| Profil | Demande du registre à cette tête |
|---|---|
| FAST | CI rapide, non-régression et leurs archives. |
| FABRIC | Plan et verdict du périmètre migré, bancs choisis pour le domaine. Pour le gate de profil complet, le périmètre doit être `all`. |
| FULL | Fabric, FAST, non-régression, userland, sélecteur Windows et campagnes Integration, Reliability, Navigateur, Nightly, Endurance, DOOM Windows. Preuves locales `bouchaud-local/reveils-smp2-kvm` et `bouchaud-local/reveils-smp8-kvm` exigées, SHA et empreinte de l’image d’endurance CI contrôlés, `independante: false`. |
| CERTIFICATION | Mêmes familles de jobs et archives, avec campagne P13 finale supplémentaire. À cette tête la liste `local_proofs` est définie pour FULL. |

### Lire un échec de la preuve locale des réveils

`preuve.json` porte `regime_hote` : le nombre de trous de tic supérieurs à 2 ms vus sous charge, le temps volé déclaré par KVM et le temps inexpliqué. Sous WSL2, KVM ne déclare pas ce que Windows retire à la machine Linux. Relevé du 22 décembre 2026 sur dix-huit campagnes SMP8 de ce PC, dont six du seul noyau `c7e88153` : les cinq vertes ont une médiane de 0 à 1 trou par phase, huit des treize rouges en ont 190 à 290. Phases normale et interactive sont touchées à égalité, et l’épinglage (huit ou seize fils) ne change rien.

Ce relevé **n’entre dans aucun verdict** : une campagne rouge reste rouge. Un nombre de trous élevé invite à la rejouer sur un hôte calme, sans prouver que le noyau est innocent. Un échec avec peu de trous (cas de la première campagne de `9de1a4ac`, de `b98e7811`, de `07d365c8` et des deux dernières campagnes rouges de `c7e88153`) reste à expliquer par l’ordonnanceur.

C22 porte sur la mémoire bornée de WebContent et la fin effective des phases multi-onglets. Le diagnostic mimalloc 6/6 et la campagne renforcée en préparation ont des objectifs distincts. P13 distingue mesures qualifiées, non qualifiantes et échecs. Une endurance valide la stabilité pendant ses cycles et dans sa configuration. Le gate Integration du candidat #397 a refusé `25f7fae2` car la preuve FULL par tag manquait pour ce SHA. [Preuve du refus](https://github.com/bcharthur/bouchaud-os/actions/runs/47239985733/job/144755810271)

## Répertoire des workflows de main

- [ci.yml](../../.github/workflows/ci.yml)
- [doom-port-windows.yml](../../.github/workflows/doom-port-windows.yml)
- [endurance.yml](../../.github/workflows/endurance.yml)
- [governance-audit.yml](../../.github/workflows/governance-audit.yml)
- [gpu-composition.yml](../../.github/workflows/gpu-composition.yml)
- [integration.yml](../../.github/workflows/integration.yml)
- [ladybird-native-browser.yml](../../.github/workflows/ladybird-native-browser.yml)
- [ladybird-run-selector-v7.yml](../../.github/workflows/ladybird-run-selector-v7.yml)
- [ladybird-sync.yml](../../.github/workflows/ladybird-sync.yml)
- [ladybird-vulkan-experimental.yml](../../.github/workflows/ladybird-vulkan-experimental.yml)
- [native-ipc-runtime.yml](../../.github/workflows/native-ipc-runtime.yml)
- [nightly.yml](../../.github/workflows/nightly.yml)
- [non-regression.yml](../../.github/workflows/non-regression.yml)
- [os-primitives.yml](../../.github/workflows/os-primitives.yml)
- [p13-cible-kvm.yml](../../.github/workflows/p13-cible-kvm.yml)
- [p13-final-candidate.yml](../../.github/workflows/p13-final-candidate.yml)
- [p13-primitives-noyau.yml](../../.github/workflows/p13-primitives-noyau.yml)
- [release-evidence.yml](../../.github/workflows/release-evidence.yml)
- [release-trigkey.yml](../../.github/workflows/release-trigkey.yml)
- [release.yml](../../.github/workflows/release.yml)
- [reliability-v3.yml](../../.github/workflows/reliability-v3.yml)
- [security-runtime.yml](../../.github/workflows/security-runtime.yml)
- [soak.yml](../../.github/workflows/soak.yml)
- [trigkey-ab-preflight.yml](../../.github/workflows/trigkey-ab-preflight.yml)
- [unix-fs-reliability.yml](../../.github/workflows/unix-fs-reliability.yml)
- [userland.yml](../../.github/workflows/userland.yml)

## Archives des protocoles et des inventaires de novembre

## Contrat de preuve

Les niveaux de preuve sont, dans l'ordre : STATIC → HOST → TCG → KVM → PHYSICAL. Aucune preuve ne se déduit d'un autre niveau.

Ne valent **pas** PASS :

- `skipped` ;
- `cancelled` ;
- `NON_QUALIFIANT` ou `INCONCLUSIF` ;
- une preuve absente.

Un verdict vaut pour **un SHA** :

- un run `pull_request` teste le commit de fusion ;
- un run `push` teste la tête de branche.

## Trois niveaux

| Niveau | Quand | Workflows | Objectif |
|---|---|---|---|
| **A — développement** | chaque `push`, sur toute branche | `ci.yml` (CI Fast) | premier verdict en quelques minutes : compilation, garde-fous, tests hôte, contrats de CI |
| **B — avant fusion** | chaque `pull_request`, puis le `push` sur `main` après fusion | `integration.yml`, `reliability-v3.yml`, `non-regression.yml`, et selon les chemins modifiés `ladybird-native-browser.yml`, `native-ipc-runtime.yml`, `p13-primitives-noyau.yml`, `gpu-composition.yml`, `security-runtime.yml`, `unix-fs-reliability.yml`, `trigkey-ab-preflight.yml`, `doom-port-windows.yml`, `ladybird-run-selector-v7.yml`, `ladybird-sync.yml` | QEMU, SMP, stockage, réseau, USB, Ladybird, IPC, GPU, sécurité, persistance, sur le commit de fusion |
| **C — qualification** | nuit, semaine ou manuel | `nightly.yml`, `endurance.yml`, `reliability-v3.yml` (planifié, soak de 20 min), `soak.yml`, `release*.yml`, `p13-*.yml`, `os-primitives.yml`, `governance-audit.yml`, `release-evidence.yml` | endurance, charges combinées, fuites, release, matériel |

**Un SHA de branche n'est testé qu'une fois par niveau** :

- A tourne sur le push de la branche.
- B tourne sur la PR.
- Aucun workflow ne se déclenche à la fois sur `pull_request` et sur le push d'une branche de travail.

`tools/ci/check_pipeline_policy.py` l'exige en lisant les déclencheurs, et `tools/ci/reliability/test_politique_ci_niveaux.py` vérifie que chaque régression le fait échouer.

Mesure au 17/11, avant ce découpage :

- **15 runs par SHA de branche en médiane** (maximum 18) sur 24 SHA ;
- 7 workflows exécutés en double, push et PR, sur le même arbre ;
- CI Fast : 18 min en médiane avant son verdict, dont l'attente de runners.

### Checks requis sur `main`

Les quatre checks requis sont `fast-gate`, `integration-gate`, `reliability-gate` et `non-regression-gate`. Ce sont des noms inchangés, des jobs `if: always()`, dont la liste est dans `tools/ci/configure-protection.sh`.

- **`fast-gate`** est publié sur la tête de la PR par le run `push` de CI Fast. Son workflow se déclenche sur toutes les branches, sans filtre (`tools/ci/declencheurs.py`).
- **Les trois autres** sont publiés par les runs `pull_request`.

> **Protection effective observée le 30/11/2026** : l'API GitHub `branches/main` indique `protected: true` et quatre contextes requis. Le fichier ruleset historique n'en définit que trois. Ne pas modifier la protection pour résoudre un délai de propagation des checks. Le [bilan de migration CI/CD Fabric](CI_CD_FABRIC.md) décrit les contrôles à préserver.

Une **PR ouverte depuis un fork** ne reçoit pas `fast-gate`, puisque le push a lieu dans le fork. Elle reste donc bloquée : c'est un refus, pas un faux vert. Le dépôt n'a qu'un contributeur. Pour qu'une telle PR soit testée, sa branche est poussée dans ce dépôt, comme le fait déjà la production Navigateur, qui refuse les forks.

CI Fast classe **le delta cumulé de la branche** depuis sa bifurcation de `main`, jamais le seul dernier push (`BOUCHAUD_CI_DELTA_CUMULE_V1`). Sinon, un push documentaire après un push noyau rouge sauterait les contrôles du noyau sur la tête de la PR.

### Fusionner

1. La branche contient le dernier `main`. Sinon : fusionner `main` et pousser. A retourne alors sur l'arbre fusionné, et B sur la PR.
2. Les quatre checks requis sont `success` au **SHA de tête**. Un `skipped` ou un `cancelled` n'en est pas un.
3. Les workflows B déclenchés par les chemins modifiés sont `success` au même SHA.
4. Après la fusion : la CI de `main` est vérifiée au SHA fusionné.

## Ce que fait chaque niveau

### A — CI Fast (`ci.yml`)

Jobs parallèles, chacun décidé par `classify-changes` :

| Job | Contenu |
|---|---|
| `kernel / compile + invariants` | P10 avec et sans VIRGL ; noyau par défaut **en dernier**, car le garde de profondeur de pile lit ce binaire ; noyau UEFI, sonde ; 216 garde-fous d'architecture ; budgets ; frontend UI |
| `kernel / clippy + variantes` | clippy (lints `deny`), jeton BRDP armé et désarmé, compositeur ring 3 freestanding, SDK natif et contrat d'ABI |
| `host / tests + preuves de mise a jour` | noyau construit, puis `run_host_tests.sh` avec `BOUCHAUD_EXIGE_NOYAU=1` : la symbolisation échoue au lieu de se sauter (tests Rust `test_*.rs`, unittest de `tools/ci/reliability`), preuves A/B, anti-retour et OTA, Ed25519 contre OpenSSL/libsodium, agent OTA et TLS strict |
| `browser / engine tests` | QuickJS, tests du moteur, jalons sans régression |
| `windows / scripts` | exécution des scripts PowerShell de sélection et Trigkey |
| `ci / policy` | `check_pipeline_policy.py` |

Correction de classement (`BOUCHAUD_CI_BASE_PREMIER_PUSH_V1`) : au premier push d'une branche (`before = 0…0`), le classificateur compare désormais à la bifurcation de `main`. Avant, il ne classait que le dernier commit, et une série dont le dernier commit ne touchait que la documentation sautait la compilation. Le test associé est `tools/ci/reliability/test_classe_premier_push.py`.

### B — avant fusion

- **Integration** exécute ses suites sur **chaque** PR. Avant ce découpage, son run PR n'en lançait aucune sans le libellé `ci:integration`, et `integration-gate` y était vert sans rien avoir exécuté. Seule une PR classée `docs_only` par `tools/ci/classify_changes.py` n’en lance aucune : `INTEGRATION_GATE_DOCS_ONLY`. Ce classificateur accepte `docs/`, `.github/ISSUE_TEMPLATE/`, `README.md` et `STATUS.md`, mais pas `BOUCHAUD_AI_CONTEXT.md` à la racine. Une PR de contenu documentaire comme #394 peut donc lancer des bancs QEMU (28 checks réussis, 12 ignorés). Ne pas élargir le filtre pour obtenir un vert.
- **Reliability V3** n'a plus le job `reliability / host`. Il rejouait exactement les scripts de CI Fast sur le même SHA, ce qui faisait quatre exécutions des tests hôte par commit. Restent la propriété (64 graines), le bootimage et la matrice SMP1/2/4/8.
- **Workflows filtrés par chemins** : Ladybird, Native IPC, P13 primitives, GPU, sécurité, Unix et FS, Trigkey, DOOM et sélecteur Windows ne tournent que si leurs chemins changent.
  - Le job `dedoublonne` du Navigateur, Native IPC et P13 décide « aucun run push sur la tête », puis exécute ses tests.
  - Il ne reflète plus rien, puisque ces workflows ne tournent plus sur les branches.

### C — qualification

- `nightly.yml` (02:30) : suites QEMU noyau, DNS, produit Navigateur, dette Windows.
- `reliability-v3.yml` planifié (01:20) : matrice complète et soak hébergé de 20 min.
- `endurance.yml` : chaque dimanche.
- Manuels :
  - `soak.yml` (8 à 72 h) et `p13-final-candidate.yml` demandent des runners auto-hébergés **non enregistrés**. Ils n'ont jamais tourné : `soak` a 0 run, et les 4 runs de `p13-final` ont été annulés faute de runner.
  - `release.yml` (étiquettes `v*`), `release-trigkey.yml` (environnement protégé), `os-primitives.yml` et `p13-cible-kvm.yml`.
- Aucune campagne de release, d'écriture disque physique ou destructive n'est déclenchée automatiquement.

## Inventaire des 26 workflows (17/11/2026)

Les durées sont mesurées sur 400 runs du 14 au 17/11, file d'attente comprise, en médiane / p95, en minutes.

| Workflow | Avant | Après | Décision | Justification |
|---|---|---|---|---|
| `ci.yml` CI Fast | push branches + PR ; 18,4 / 64,3 | **A** : push toute branche | CONSERVER, refondu | barrière requise ; doublon PR retiré ; un job de 12 min scindé en 3 jobs parallèles |
| `integration.yml` | push branches + PR (PR sans suites sauf libellé) ; 28,6 / 79,0 | **B** : PR + push `main` | CONSERVER, refondu | barrière requise ; le run PR exécute réellement les suites |
| `reliability-v3.yml` | push branches + PR + nuit ; 34,6 / 74,1 | **B** + **C** (nuit) | CONSERVER, job `host` FUSIONNÉ dans CI Fast | `host` = mêmes scripts que CI Fast |
| `non-regression.yml` | PR + push `main` ; 0,8 / 26,0 | **B** | CONSERVER | barrière requise, sans doublon |
| `ladybird-native-browser.yml` | push branches + PR ; 58,3 / 123,4 | **B** (chemins) + `main` | DÉPLACER (hors push de branche) | doublon push/PR sur 15 SHA |
| `native-ipc-runtime.yml` | push branches + PR ; 26,5 / 93,0 | **B** (chemins) + `main` | DÉPLACER | doublon sur 14 SHA |
| `p13-primitives-noyau.yml` | push branches + PR ; 50,8 / 93,1 | **B** (chemins) + `main` | DÉPLACER | doublon sur 14 SHA |
| `gpu-composition.yml` | push `main`/`claude/**` + PR ; 17,7 / 52,7 | **B** (chemins) + `main` | DÉPLACER | doublon sur 6 SHA |
| `security-runtime.yml` | PR + push `main` ; 9,1 / 29,1 | **B** | CONSERVER | sans doublon |
| `unix-fs-reliability.yml` | PR + push `main` ; 6,5 / 18,3 | **B** | CONSERVER | sans doublon |
| `trigkey-ab-preflight.yml` | PR (chemins) ; 6,7 / 9,2 | **B** | CONSERVER | image A/B sous QEMU, non physique |
| `doom-port-windows.yml` | PR (chemins) ; 9,2 / 9,7 | **B** | CONSERVER | seul build Windows du port DOOM |
| `ladybird-run-selector-v7.yml` | PR (chemins) + push d'une branche supprimée ; 0 run | **B** | CONSERVER, déclencheur mort retiré | seule exécution réelle sous Windows PowerShell 5.1 |
| `ladybird-sync.yml` | PR + push `main` + nuit ; 1,3 / 7,7 | **B** / **C** | CONSERVER | épinglage amont |
| `nightly.yml` | nuit ; 4,7 / 68,1 | **C** | CONSERVER | |
| `endurance.yml` | semaine ; 89 (1 run) | **C** | CONSERVER | |
| `release-evidence.yml` | nuit + PR (chemins) ; 0,2 / 0,3 | **C** | CONSERVER | rapport, jamais une barrière |
| `governance-audit.yml` | manuel | **C** | CONSERVER | audit à la demande, coût nul |
| `os-primitives.yml` | manuel + `workflow_call` | **C** (appelé par Ladybird, P13) | CONSERVER | workflow réutilisé, ne peut pas être supprimé |
| `p13-cible-kvm.yml` | manuel + push d'une branche supprimée | **C** | CONSERVER, déclencheur mort retiré | témoins négatifs ciblés KVM |
| `p13-final-candidate.yml` | manuel (runners dédiés) | **C** | CONSERVER, absorbe `p13-dedicated-kvm` | entrée `perimetre` (complet, baseline, smp8, smp8-soak) ; seul `complet` rend le verdict final |
| `p13-dedicated-kvm.yml` | manuel ; **0 run** | — | **SUPPRIMÉ** (FUSIONNÉ) | mêmes scripts et mêmes runners que `p13-final-candidate` ; durées d'endurance reprises (`soak_minutes`) |
| `soak.yml` | manuel ; 0 run | **C** | CONSERVER | seule endurance 8 à 72 h ; runner `bouchaud-soak` à enregistrer |
| `userland.yml` | push `main` (chemins) ; 22,4 / 38,4 | **C** | CONSERVER | fabrique du userland historique, téléchargé par `tools/userland.ps1` |
| `release.yml` | étiquette `v*` | **C** | CONSERVER | release attestée |
| `release-trigkey.yml` | manuel, environnement protégé | **C** | CONSERVER | release signée |

Résultat : 26 → **25** workflows.

Aucune assertion ni aucun seuil n'a été modifié. Aucune suite n'a été retirée : une seule exécution l'a été, celle qui était refaite sur le même arbre.

## Points de surveillance des faux verts

- Un `skipped` n'est jamais un PASS. Les gates écrivent pourquoi une suite n'a pas tourné : `INTEGRATION_GATE_DOCS_ONLY`, `RELIABILITY_GATE_DOCS_ONLY`, `P13_PERIMETRE_PARTIEL`.
- Une recherche de texte dans un workflow est satisfaite par un commentaire. Les contrats de déclencheurs lisent le YAML : `check_pipeline_policy.py` et `declencheurs.py`. `verifie-protection-main.py` cherchait `pull_request` comme sous-chaîne, et un commentaire le satisfaisait.
- Pour un `pull_request`, distinguer la tête de branche du commit de fusion testé.
- Un `|| true` peut servir à recueillir des journaux, jamais à convertir une erreur.
- Ne jamais requalifier P13 avec `P13_STRICT=0`, ni avec un runner KVM4 hébergé utilisé comme SMP8.

## Inventaire statique historique (30/11, main observé)

27 fichiers YAML dans `.github/workflows/` ; présence ne signifie pas exécution ou succès. Le tableau du 17/11 reste historique.

- `ci.yml`
- `doom-port-windows.yml`
- `endurance.yml`
- `governance-audit.yml`
- `gpu-composition.yml`
- `integration.yml`
- `ladybird-native-browser.yml`
- `ladybird-run-selector-v7.yml`
- `ladybird-sync.yml`
- `ladybird-vulkan-experimental.yml`
- `native-ipc-runtime.yml`
- `nightly.yml`
- `non-regression.yml`
- `os-primitives.yml`
- `p13-cible-kvm.yml`
- `p13-final-candidate.yml`
- `p13-primitives-noyau.yml`
- `release-evidence.yml`
- `release-trigkey.yml`
- `release.yml`
- `reliability-v3.yml`
- `security-runtime.yml`
- `soak.yml`
- `trigkey-ab-preflight.yml`
- `unix-fs-reliability.yml`
- `userland.yml`

Sources : [`tools/ci/classify_changes.py`](https://github.com/bcharthur/bouchaud-os/blob/11c5b17ebc2d1e9ee0cf3d1851452e938bb2ea6f/tools/ci/classify_changes.py), [`.github/workflows/integration.yml`](https://github.com/bcharthur/bouchaud-os/blob/11c5b17ebc2d1e9ee0cf3d1851452e938bb2ea6f/.github/workflows/integration.yml).
