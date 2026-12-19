# CI/CD Fabric

## Référence

`main` après #384 est `bbce0e7b3ad44e3177174766ef0dcb1e180cd8f8`.
Son arbre `3d057385688971e668cf8696cc2f3d8a2fa4254b` est identique à celui
du candidat WHPX `b7cd529b798620ba8462cde3c64c3b47ef4f0ff0`. Les
événements PR et push restent distincts. [Qualification de main](https://github.com/bcharthur/bouchaud-os/actions?query=branch%3Amain+sha%3Abbce0e7b3ad44e3177174766ef0dcb1e180cd8f8) ·
[Qualification WHPX](https://github.com/bcharthur/bouchaud-os/pull/384#issuecomment-7195342326)

La première campagne post-fusion a déclenché 11 workflows. Les timestamps
des jobs de la première tentative couvrent 112 exécutions et 486,93
minutes cumulées. L’API liste 89 artefacts totalisant 717 026 736 octets
au relevé du début de la deuxième tentative P13. Ce volume indique ce qui
était publié au relevé. Les minutes sont des durées de jobs observées.

Dix workflows ont réussi. Le banc horaire P13 a réussi ses trois
démarrages. Le banc séparé de réveil précis KVM SMP4 donne 7 bras
admissibles sur 8. Au premier bras `off`, le P99 interactif est de
3 795 µs, contre 3 328 µs en charge normale. Le même analyseur donne 8/8
sur le candidat avant fusion. Un seul rejeu de ce job mesure la
variabilité observée et conserve le résultat de la première tentative.
Le rejeu de ce seul job rapporte 8/8 en SMP1 et SMP4.
[Rejeu ciblé](https://github.com/bcharthur/bouchaud-os/actions/runs/45841863506/job/140010752399) ·
[Journal source](https://github.com/bcharthur/bouchaud-os/actions/runs/45841863506/job/139985378606)

## Cartographie des 26 workflows de référence

| Workflow de référence | Événements | Jobs YAML | Destination ou rôle |
|---|---|---:|---|
| `ci.yml` | push, workflow_dispatch | 8 | FAST / gardes hôte et fast-gate |
| `doom-port-windows.yml` | workflow_dispatch, pull_request | 1 | plateforme Windows / port DOOM |
| `endurance.yml` | schedule, workflow_dispatch | 3 | FULL / endurance périodique |
| `governance-audit.yml` | workflow_dispatch | 1 | gouvernance / audit manuel |
| `gpu-composition.yml` | pull_request, push, workflow_dispatch | 3 | GPU / migré dans Bouchaud CI |
| `integration.yml` | pull_request, push, workflow_dispatch | 23 | système / integration-gate |
| `ladybird-native-browser.yml` | pull_request, push, workflow_dispatch | 31 | produit Navigateur et producteur canonique |
| `ladybird-run-selector-v7.yml` | pull_request | 3 | plateforme Windows / sélection et préparation |
| `ladybird-sync.yml` | pull_request, push, schedule, workflow_dispatch | 2 | épinglage amont Navigateur |
| `ladybird-vulkan-experimental.yml` | push | 2 | produit / Vulkan expérimental |
| `native-ipc-runtime.yml` | pull_request, push, workflow_dispatch | 4 | IPC / agrège System Update pendant la transition |
| `nightly.yml` | schedule, workflow_dispatch | 7 | FULL / qualification nocturne |
| `non-regression.yml` | pull_request, push, workflow_dispatch | 1 | gouvernance / non-regression-gate |
| `os-primitives.yml` | workflow_dispatch, workflow_call | 4 | CPU, mémoire, GPU, I/O / redistribuer sans changer les preuves |
| `p13-cible-kvm.yml` | workflow_dispatch | 5 | CPU / témoins de qualification |
| `p13-final-candidate.yml` | workflow_dispatch | 4 | CERTIFICATION / KVM dédié |
| `p13-primitives-noyau.yml` | pull_request, push, workflow_dispatch | 3 | CPU et mémoire / déclencheur historique |
| `release-evidence.yml` | workflow_dispatch, schedule, pull_request | 1 | gouvernance / publication de preuves |
| `release-trigkey.yml` | workflow_dispatch | 6 | livraison Trigkey |
| `release.yml` | push, workflow_dispatch | 1 | livraison noyau attestée |
| `reliability-v3.yml` | pull_request, push, schedule, workflow_dispatch | 6 | système / reliability-gate et FULL |
| `security-runtime.yml` | pull_request, push, workflow_dispatch | 2 | sécurité / migré dans Bouchaud CI |
| `soak.yml` | workflow_dispatch | 1 | endurance longue dédiée |
| `trigkey-ab-preflight.yml` | pull_request, workflow_dispatch | 1 | plateforme Trigkey / préflight |
| `unix-fs-reliability.yml` | pull_request, push, workflow_dispatch | 1 | stockage / migré dans Bouchaud CI |
| `userland.yml` | push, workflow_dispatch | 2 | produit historique encore consommé |

## Première migration

`bouchaud-ci.yml` établit le plan des bancs GPU, sécurité et Unix/FS sur
PR et push main. Le graphe des consommateurs est dans
`tools/ci/fabric_plan.py`. Les anciens motifs sont conservés comme
plancher dans `fabric_compat_paths.json`. Un chemin inconnu ou une
modification de l’infrastructure CI déclenche le périmètre migré complet.
Les déclencheurs historiques des autres workflows continuent d’appliquer
leurs qualifications.

| Contrat | Propriétaire | Couche | Périmètre | Preuve |
|---|---|---|---|---|
| GPU.L3.PIXEL_BLIT | GPU | L3 | TCG et témoins du banc de composition | Journaux, captures, verdicts pixel |
| GPU.L6.COMPOSITION | GPU | L6 | TCG/KVM, DOOM et composition | Artefacts des bras et verdicts des scripts |
| GPU.L7.LADYBIRD_VIRGL | GPU | L7 | Artefact Navigateur vérifié, smoke produit | Provenance native et journaux de composition |
| SYSTEM.L5.SECURITY_RING3 | Sécurité | L5 | Garde statique, tests hôte, TCG | Preuve ring 3 exigée |
| STORAGE.L6.USB_WRITE_ISOLATION | Sécurité | L6 | Standard, clé autorisée et témoin, TCG/KVM | Garde de mutation, journaux et identité des médias |
| STORAGE.L6.UNIX_FS | Stockage | L6 | TCG/KVM, témoin de persistance et tests hôte | Verdict Unix/FS et journaux |
| STORAGE.L6.OTA_AB_ROLLBACK | Mise à jour | L6 | Matrice NVMe/USB et variantes OTA | Chronologies et verdict de la matrice |

Le registre exécutable `tools/ci/fabric_contracts.json` relie les contrats
aux étapes, preuves, dépendances et configurations. Le plan publié inclut
les contrats sélectionnés. Ces contrats sont bloquants quand le plan les sélectionne. Les commandes,
scénarios, témoins et critères existants restent dans leurs workflows
réutilisables. Le plan indique aussi les domaines transitifs en attente
de migration. Le verdict Fabric couvre les trois domaines migrés et
publie `PASS`, `FAIL`, `SKIPPED_BY_PLAN`, `BLOCKED`, `CANCELLED` ou
`NOT_RUN` selon les résultats. Il n’est pas encore le verdict global du
dépôt.

`build-kernel.yml` produit une image BIOS standard par run, dont le
manifeste lie l’image au commit testé, à l’arbre, au verrou Cargo, à la
configuration, à la cible et à la toolchain. Chaque consommateur vérifie
les empreintes avant QEMU. Les deux variantes USB de sécurité restent
construites à part et la provenance Navigateur suit son mécanisme existant.
Les trois campagnes migrées partageaient six constructions BIOS
standard lorsqu’elles étaient toutes sélectionnées. Le plan commun en
prévoit une, en plus des variantes. Ce comptage est structurel. Les
temps, artefacts et minutes réels doivent être comparés sur Actions.

La matrice A/B, OTA et rollback se trouve dans `system-update.yml`.
Native IPC reste le point d’entrée de compatibilité et agrège son résultat
avec les tests IPC. Le workflow historique de production userland reste
consommé par le chemin Windows `-Legacy`.

## Première mesure sur GitHub Actions

Trois anciens runs de `main` (GPU, sécurité et Unix/FS) sont comparés au
run Bouchaud CI de `f5e5fcfaf1d0e3e70eed2ac35d1c0a9c6540efc9`.
Les sources noyau et les recettes d'essai sont identiques. Le SHA embarqué,
le type d'événement, l'attente des runners et les caches diffèrent.
Tous les bancs du nouveau périmètre ont réussi.
[Run Bouchaud CI](https://github.com/bcharthur/bouchaud-os/actions/runs/45850990090) ·
[GPU de référence](https://github.com/bcharthur/bouchaud-os/actions/runs/45841863303) ·
[Sécurité de référence](https://github.com/bcharthur/bouchaud-os/actions/runs/45841863316) ·
[Unix/FS de référence](https://github.com/bcharthur/bouchaud-os/actions/runs/45841863438)

| Indicateur | Référence | Bouchaud CI |
|---|---:|---:|
| Campagnes indépendantes | 3 | 1 |
| Jobs | 7 | 10 |
| Constructions BIOS standard | 6 | 1 |
| Minutes de jobs observées | 42,12 | 37,02 |
| Durée du run le plus long, attente comprise | 12,18 min | 16,73 min |
| Artefacts | 6 | 9 |
| Octets listés par l’API | 6 585 302 | 12 440 439 |

Après cette mesure, le témoin GPU à panne injectée est devenu une
deuxième identité de compilation. Les bras TCG et KVM vérifient le même
témoin, produit séparément de l’image standard.

La durée cumulée des jobs baisse de 12 %, tandis que l’attente et les
dépendances du nouveau run allongent le délai observé. L'image commune
et la publication du plan et du verdict augmentent le volume archivé.
Une répétition appariée est nécessaire pour isoler le coût du graphe de
l'effet de la file d'attente. CI Fast a par ailleurs détecté que son
garde des verdicts négatifs référençait encore l'emplacement initial
du rapport facultatif A/B. Son entrée a suivi le rapport dans
`system-update.yml`, avec la même règle.
[Détection CI Fast](https://github.com/bcharthur/bouchaud-os/actions/runs/45850980263/job/140017211974)

## Windows

`run.ps1` prépare le scénario sous `target/windows-scenarios/`.
L'image finale conserve son emplacement ignoré pour les outils Windows
qui la consomment. Depuis un checkout propre, exécuter
`powershell -File .\run.ps1 -VerifierDepotPropre -PreparerSeulement`
pour contrôler construction et préparation, ou retirer
`-PreparerSeulement` pour contrôler un cycle avec QEMU.
Le contrôle échoue si Git relève une modification à l’entrée ou à la fin.
Le job Windows qui vérifie le vrai artefact exécute aussi la préparation
complète avec ce contrôle. Le cycle avec démarrage et arrêt QEMU
nécessite un hôte de test Windows. La préparation est verte sur le SHA
`45bc53be65c1212ca9f3552aa8f1c66ee7f04e78`.
[Préparation Windows](https://github.com/bcharthur/bouchaud-os/actions/runs/45853872163/job/140027460810)

## Protection et retour arrière

L’API de branche confirme que `main` exige `fast-gate`,
`integration-gate`, `reliability-gate` et `non-regression-gate`.
Ces quatre producteurs gardent leurs noms et déclencheurs. La lecture de
la configuration administrative détaillée renvoie 403 au connecteur.
Pour une migration ultérieure, un administrateur relève la configuration
complète, ajoute le verdict global en exigence supplémentaire après
validation de sa publication sur les SHA PR, vérifie la coexistence sur
les catégories de changements, puis retire les anciens contextes devenus
redondants. En cas de retour, il restaure les anciens contextes avant de
retirer le nouveau. Ce lot n’exige aucun changement de protection.
Pour revenir aux workflows indépendants, rétablir les trois workflows du
parent du commit de migration et retirer l’orchestrateur et le producteur
communs dans le même revert.

La migration des autres contrats, le registre fin, les profils FULL et
CERTIFICATION et la mesure avant/après exhaustive restent à qualifier.
La PR #375 touche déjà la console et #379 dépend de sa branche.
Les PR #369 et #366 touchent le lanceur Windows. La récolte autonome des
slots et piles noyau reste traitée par [#385](https://github.com/bcharthur/bouchaud-os/issues/385).

## Migration P13 et IPC

`bouchaud-ci.yml` appelle directement les quatre jobs historiques de
`os-primitives.yml`. Les déclencheurs P13 de l'ancien wrapper sont repris
comme plancher dans `fabric_compat_paths.json`. Le workflow autonome
`p13-primitives-noyau.yml` est retiré. Les paliers Ladybird et leur
appel strict, ainsi que le workflow manuel des primitives, restent en place.
Les seuils et les recettes des bancs de ce workflow restent identiques.
Les suites IPC et A/B sont désormais lancées par le même orchestrateur.
Leur verdict exige les deux résultats. C22 et la provenance relèvent
toujours du workflow Navigateur.

Les jobs P13 et IPC démarrent après le plan, en parallèle des constructions
BIOS communes aux autres domaines. Le résultat central est limité au
périmètre migré. Son rapport indique `PASS_SCOPE` et
`global_qualification: NOT_RUN` tant que les preuves globales sont absentes.

### Cycle Windows avec QEMU

Depuis un checkout propre du candidat, sous PowerShell Windows avec QEMU
installé, exécuter chaque commande puis fermer proprement l'invité et
vérifier le code de sortie avant de lancer la suivante.

```powershell
powershell -NoProfile -File .\run.ps1 -Accel whpx -CpuCount 1 -VerifierDepotPropre
if ($LASTEXITCODE -ne 0) { throw 'WHPX SMP1 ou propreté Git en échec' }
powershell -NoProfile -File .\run.ps1 -Accel whpx -CpuCount 4 -VerifierDepotPropre
if ($LASTEXITCODE -ne 0) { throw 'WHPX SMP4 ou propreté Git en échec' }
git status --porcelain=v1 --untracked-files=all
```

Relever l'identité du noyau, les cœurs en ligne, la signature invitée,
le choix WHPX sur l'hôte, la première trame et la navigation Navigateur,
puis le code QEMU et la propreté Git. Conserver les journaux sous
`target/journaux-qemu/`.

### Référence console #375

L'agrandissement de l'anneau de 64 à 512 Kio a supprimé les attentes
producteur dans les paires TCG à coût UART injecté de #375. Le volume
transmis, le coût par octet et les gains interactifs restent à mesurer
séparément. Le banc à injection, les mesures ABBA et le diagnostic des
tenues HID sont réutilisables pour la future PR console, après intégration
de CI/CD Fabric. [PR #375](https://github.com/bcharthur/bouchaud-os/pull/375)

`fabric-network.yml` porte désormais les bancs DNS, retransmission TCP,
DHCP et reprise RX. Integration garde l'éligibilité et le verdict
protégé. Le groupe DNS garde la construction instrumentée et démarre
sans attendre l'image BIOS d'Integration. Le groupe DHCP consomme cette
dernière. Les recettes des deux groupes ont été comparées au SHA validé
`018a5287`, étapes et paramètres compris. La convergence des profils
et l'agrégation des preuves des workflows indépendants restent à établir.

Les trois variantes P10 de panne DMA, de réponse étrangère et
d'interruptions s'exécutent à la suite du job GPU de P13, en parallèle
des sondes CPU. Elles gardent leurs compilations distinctes et leurs
bras TCG/KVM. Leurs journaux passent de l'archive
`os-primitives-debug` à `os-primitives-gpu-tampon`. Les chemins de
preuve CPU utilisés par le rapport P13 restent dans l'archive d'origine.


## BIOS partagé et preuve Memory Fabric

Dans Bouchaud CI, P13 utilise l’image BIOS standard attestée du run.
Le job Memory Fabric de faute multithread exécute les bras historiques
TCG SMP1/8 et KVM SMP4 en parallèle des sondes CPU. Ses journaux sont
publiés dans `os-primitives-memory-fault`. Les appels autonomes qui ne
fournissent pas d’image continuent à compiler localement. Les témoins
et toutes les constructions instrumentées conservent leur identité.
La dépendance au producteur BIOS ajoute une attente au démarrage de
P13. Il faut la mesurer avec le temps économisé sur les compilations.

Depuis un clone qui contient la référence main, la commande
`python3 tools/ci/audit_fabric_workflows.py` compare les étapes shell
historiques avec leur environnement et leurs conditions de pas. Elle
signale chaque différence documentée et échoue sur une étape manquante
hors des remplacements déclarés. Ce contrôle structurel doit être
complété par les preuves de déclenchement, de matrice, de provenance
et d’exécution sur GitHub.

Le workflow de qualification Navigateur mutualise aussi le BIOS standard
pour ses 18 recettes QEMU compatibles. Le BIOS se construit pendant la
résolution de provenance du navigateur. Les consommateurs vérifient
l’image du run puis la provenance Navigateur selon le contrat existant.
La production seule de l’artefact natif et les constructions des bras
instrumentés conservent leurs chemins.

## Profils de preuves sur un SHA

Le lancement manuel de Bouchaud CI accepte quatre profils. FAST contrôle
les jobs CI Fast exhaustifs et le contrôle de non-régression. FABRIC
exécute le périmètre commun complet. FULL exige en plus les campagnes
indépendantes Integration, Reliability V3, Navigateur strict, Nightly,
endurance, Userland et Windows. CERTIFICATION exige également le verdict
P13 final sur le même commit, avec ses runners dédiés.

Pour FULL et CERTIFICATION, le job Bouchaud profil exige
`fabric=all`. Il vérifie les campagnes indépendantes déjà lancées
manuellement sur la même branche et le même SHA. Il rapporte l’identifiant
et la tentative vérifiés. Un run absent, en attente, en échec, ou un job
obligatoire sauté ou ambigu, rend la campagne rouge. La qualification
Windows couverte à ce stade est celle de la préparation du scénario.
Les contrôles de branche existants restent en vigueur.

### Qualification avant fusion

Le workflow présent sur une branche peut aussi être lancé par un push
de tag léger `ci-fabric/PROFIL/SHA/branche`. Le plan vérifie que le SHA
du tag, le checkout et la tête distante de la branche coïncident.
Des tags uniques permettent de conserver une preuve par candidat. Les
tags `v*` restent réservés à la publication et les checks de main
continuent à s'appliquer à la PR.

Pour une PR interne ouverte vers `main`, depuis la racine de la branche
à qualifier, `python3 tools/ci/fabric_publie.py` affiche le plan sans écrire.
Avec `--publier`, la commande pousse la tête et, si FULL est exigé, son tag
dans une seule transaction Git. Elle accepte également une tête déjà poussée
dont le tag manque. Un second appel sur une tête déjà qualifiée ne relance rien.
La commande refuse les brouillons, les arbres sales, une base à intégrer et
les PR empilées dont une autre tête ouverte est incluse dans le candidat.
Les preuves locales SMP8 et le verdict Integration restent requis par FULL.

Sur la tête à qualifier, pour lancer FABRIC sur la PR #386 :

```bash
candidate=$(git rev-parse HEAD)
tag="ci-fabric/FABRIC/$candidate/codex/ci-cd-fabric"
git push origin "$candidate:refs/tags/$tag"
```

FULL et CERTIFICATION vérifient en plus les campagnes indépendantes
indiquées dans le registre de preuves. Un déclenchement par tag ne
confère aucun droit supplémentaire pour lancer ces campagnes.

### Profil exigé par PR : qualification proportionnée

`integration-gate` calcule le profil exigé avec `fabric_pr_gate.profile_for`
à partir des chemins modifiés. Avant `BOUCHAUD_QUALIFICATION_PROPORTIONNEE_V1`,
la règle était inversée par rapport au risque : un seul chemin non classé
(`tools/gui/test_*.rs`, `tools/gfx/`, `tools/verifie-*.py`, `assets/atelier/`)
imposait FULL, donc endurance, campagnes indépendantes et preuve KVM SMP8
locale, pour un changement d'icône ou de cadence d'affichage. À l'inverse,
une PR qui ne touchait que `src/kernel/scheduler/` ou
`src/kernel/memory/virtual.rs` obtenait FABRIC, parce que `src/**` désigne
le domaine migré `storage`.

| Profil | Quand |
|---|---|
| FAST | Seulement de la documentation textuelle. |
| FULL | Zone critique (`CRITICAL` dans `fabric_plan.py` : ordonnanceur, processus, mémoire et tables de pages, synchronisation, temps, syscalls, `src/arch/`, `src/boot/`, `src/compat/linux/`, `Cargo.*`, `rust-toolchain.toml`, `build.rs`, `third_party/`), règles de qualification (`.github/`, `tools/ci/`, `targets/`, `.cargo/`), chemin non classé, ou aucun domaine migré touché. |
| FABRIC | Tout le reste, dont le noyau hors zones critiques, les applications ring 3, les ressources graphiques et l'interface. |

Le domaine `atelier` est migré : `src/app/`, `tools/gui/` et
`assets/atelier/` le désignent, `tools/gui/` et `tools/gfx/` désignent aussi
`gpu`. Son banc, `ATELIER.L6.RESPONSIVENESS` (déclaré FABRIC dans le
registre mais jusque-là exécuté seulement par `integration.yml`, donc sous
FULL), tourne dans Bouchaud CI sur l'image du run (job `atelier`, artefact
`integration-atelier-reactivite`). Un changement d'interface est ainsi
qualifié par la composition GPU, le bureau ring 3 (IPC) et la réactivité
Atelier, sans endurance ni preuve locale. Les gardes `tools/verifie-*.py`
ne rendent plus une PR « inclassable » : elles sont exécutées par le
`fast-gate` requis, et le reste du diff décide.

Aucun gate n'est supprimé : FULL garde exactement ses exigences. Restent
FULL, faute de domaine migré, les PR d'outillage hôte seul (`tools/lab/`,
gardes seules) : une classe « outillage hôte → FAST » reste à étudier
séparément. Niveau de preuve : HOST (`test_fabric_plan.py`,
`verifie-ci-paliers.py`) ; le câblage du job `atelier` n'est pas encore
exercé sur Actions.

Le profil FAST exécute CI Fast en mode exhaustif et le contrôle
de non-régression dans le même run. FULL et CERTIFICATION exécutent
aussi Userland dans leur run. Il produit le même disque et joue le
même scénario QEMU. La publication de la release Userland reste sur
les déclencheurs autonomes historiques.

FULL et CERTIFICATION appellent le sélecteur Windows dans leur propre
run. Le même workflow garde son déclencheur PR autonome. Ce mode
contrôle la provenance du Navigateur et la préparation du scénario avec
Git propre. La preuve d'un démarrage et arrêt réels reste distincte.

### Verdict automatique de la PR

`fabric_contracts.json` versionne les contrats et les exigences des
quatre profils. Pour une PR relevant de FULL, le Merge Gate exige le
rapport du tag de sa tête exacte. Il vérifie l'identité de l'arbre,
la tentative, l'empreinte du registre et le contenu du rapport après
vérification SHA-256 de l'archive GitHub.

Les preuves des campagnes indépendantes doivent provenir du run et
du SHA retenus. Le vérificateur rejette les archives obligatoires
absentes, expirées, ambiguës ou dont le SHA-256 téléchargé diffère
de celui publié par GitHub Actions.
Au moment du verdict PR, le Gate vérifie que les tentatives indépendantes
attestées sont toujours les dernières et que leurs archives ainsi que
les archives internes de FULL existent avec les mêmes identifiants et
empreintes. Une campagne relancée demande un rapport FULL actualisé.

Un tag FULL ou CERTIFICATION demande aussi les campagnes indépendantes
manquantes via le jeton Actions du run, limité à ce job et à ce
déclencheur. Il vérifie d'abord la tête distante. Si une campagne est
encore en cours, le verdict refuse la qualification et peut être
rejoué après la fin des preuves. CERTIFICATION attend Navigateur strict
et Nightly avant de demander le P13 dédié.

### Réévaluer le verdict de fusion

La vérification Fabric est une étape du check requis `integration-gate`.
Elle intervient après sa synthèse historique, uniquement sur les PR.
Le mode manuel Integration reste indépendant de FULL. Cette disposition
évite une dépendance circulaire et conserve les quatre protections.

Une modification strictement documentaire sélectionne FAST. Un changement
classé et couvert par les domaines déjà orchestrés sélectionne FABRIC.
Une catégorie inconnue, un changement de configuration CI ou un plan
sans domaine migré impose FULL. La PR #386 relève de FULL. Les checks
requis continuent à porter leurs exigences sur tous les profils.

Si la preuve FULL ou FABRIC arrive après la première évaluation, rejouer
le seul job `integration-gate` en utilisant ses identifiants numériques
GitHub. La relance réutilise les dépendances déjà terminées.

```bash
gh run rerun --repo bcharthur/bouchaud-os RUN_ID --job INTEGRATION_GATE_JOB_ID
```

CERTIFICATION attend les résultats indépendants stricts du Navigateur et
Nightly avant de déclencher le P13 dédié. Une expiration, une annulation
ou un échec des prérequis bloque cette demande. L'attente est réservée
au profil CERTIFICATION et ne retarde pas FAST ni FABRIC.

`python3 tools/ci/audit_fabric_workflows.py --graph` signale également
les changements de déclencheurs, de jobs, de matrices, de dépendances,
de conditions et de déclarations de transfert d'artefacts. Les différences
listées demandent une justification et une preuve d'exécution lorsque
la couverture dépend d'un comportement de GitHub Actions.

### Analyse de la campagne eda7fcee

Le verdict PR a refusé une preuve FULL encore en cours
(run 45898273048, job 140179551585). FAST a ensuite échoué sur
`verifie-barrieres-ci.py` car un job autonome portant l'identifiant
`merge-gate` n'était pas couvert par les règles de branche.
Le job CERTIFICATION `request-proofs` a indiqué que ses prérequis
étaient en attente sans démarrer le P13 dédié. Nightly a aussi subi
une erreur HTTP 403 du dépôt APT Microsoft avant son banc mémoire.
Dans CERTIFICATION, le bras IPC B2 a relevé un échec initial
`raison=ecran`, la mort des deux premiers clients et une relance.
La PR et les tags FABRIC et FULL du même SHA ont réussi ce job IPC.
Le résultat rouge reste dans la campagne de certification.

Sur les références 1e7e3118 et e3bd364b, le job critique
`p13 / probes` démarre respectivement 1,92 et 12,25 minutes après
création du run. Son exécution passe de 35,12 à 34,23 minutes.
Le plan lui-même attend 0,33 puis 6,27 minutes avant de démarrer.
La production BIOS dure 1,68 minute sur e3bd364b. Ces timestamps
séparent les effets de file du coût d'exécution et ne permettent
pas d'attribuer toute la hausse du délai à la dépendance BIOS.
Les quatre tags du même SHA servent à l'audit des profils. Ils
ne constituent pas une mesure du fonctionnement nominal.

Sur les trois échecs APT d’eda7fcee, les journaux indiquent le même
HTTP 403 sur le dépôt Microsoft du runner. Les jobs Nightly QEMU,
Navigateur perf-surface et rollback A/B sélectionnent désormais les
sources Ubuntu du runner pour les paquets de distribution. La clé
et les options de signature de ces sources restent appliquées. Un
échec des sources Ubuntu continue à rendre le job rouge.

La comptabilité P13 de CERTIFICATION échoue au bras TCG SMP2.
Le correctif relève cinq fenêtres et zéro cession, donc
`COMPTA_INJECTION_NON_QUALIFIANT`. SMP4 relève dix cessions,
dix réarmements évités et zéro chevauchement pour le correctif. La
référence e3bd364b passe les deux bras. Deux rejeux TCG locaux du
banc IPC bureau sur eda7fcee ont abouti à `BUREAU_RING3_OK`.
Le défaut intermittent observé sur GitHub reste distinct de cette preuve.

Endurance compare les tranches de 90 minutes sur runners Ubuntu hébergés
du run main du 22 novembre (45017613543, 621a84a8) au run eda7fcee
(45898521358). Ces runs partagent le protocole et utilisent des hôtes
et des révisions différents.

| Tranche | Main du 22 novembre | eda7fcee |
|---|---|---|
| SMP1 | Échec, 192 cycles avec dépassement | Échec, 204 cycles avec dépassement |
| SMP4 | OK | NON_QUALIFIANT, 6 cycles |
| SMP8 | Échec, 14 dépassements et 77 cycles non qualifiants | NON_QUALIFIANT, 85 cycles rapportés |

SMP1 franchit notamment le budget `ready_latency_max_ms`. Le premier
dépassement eda7fcee relevé donne 257,693 ms contre 250 ms, avec
un p99 à 33,554 ms. Le défaut de budget existe sur main. SMP4 et
SMP8 manquent de preuve hôte pour attribuer leurs réveils tardifs.
Le résultat SMP4 mérite une comparaison appariée sur le main courant.
Aucun résultat NON_QUALIFIANT n’est compté comme un succès.

Le transfert et la vérification du BIOS dans `p13 / probes` prennent
environ 2 s sur e3bd364b, avec 22 s de préparation de cargo-bootimage
pour les témoins. La construction locale du BIOS de ce job prenait
87 s sur 1e7e3118. Le producteur commun d’e3bd364b se termine vers
8,57 minutes après la création du run, puis le job démarre vers
12,25 minutes. La file et la disponibilité du producteur dominent
le temps de transfert. Le banc conserve ses constructions de témoins.

Le premier correctif APT modifiait un fichier de l'empreinte de
production Navigateur. La recette des trois consommateurs affectés
appelle donc un script Ubuntu distinct. La recette du producteur
reste identique. La recherche d'une qualification Navigateur ignore
les campagnes `ladybird-artefact`, y compris quand elles partagent
le SHA et le fichier workflow de la qualification stricte.

### Inventaire APT après le 403 de WPT

`python3 tools/ci/audit_fabric_workflows.py --graph --apt` recense les
appels APT dans les workflows. Les 68 appels de paquets de distribution
utilisent les sources Ubuntu signées du runner, dans 19 workflows.
L'audit compare les commandes historiques en ne normalisant que le nom
du script APT pour ces migrations. Aucun argument de banc ne change.

Les deux appels de la recette native qui prépare le compilateur et le
repli LLVM de Vulkan restent sur le chemin historique. Ces recettes
prévoient un dépôt `apt.llvm.org` avec `signed-by`. La partie Ubuntu de
Vulkan utilise les seules sources de la distribution. Les scripts de
construction consultés en aval affichent des prérequis pour l'hôte, et
le provisionnement des runners dédiés conserve son installation propre.

## Admission de l’endurance SMP et reprise de qualification

Les quatre tranches d’endurance, le scénario TCG, les durées, les budgets et le registre restent en vigueur. SMP4 vérifie les quatre CPU logiques effectifs et archive la topologie. SMP8 tourne sur un runner GitHub standard (décision du 2026-12-03 : ni frais, ni runner auto-hébergé), classe `SMP8_TCG_HEBERGE` : huit cœurs invités sous TCG sur quatre CPU logiques, surréservation publiée dans le préflight. C'est une preuve de correction de la topologie SMP8, scénario et budgets inchangés, pas une preuve de performance sur huit cœurs dédiés (classe `SMP8_DEDIE`, label `bouchaud-kvm8`, toujours disponible). La campagne refuse un préflight en échec et le verdict agrégé exige la réussite de toutes les tranches. Le BIOS de la campagne est vérifié par SHA-256 et lié au SHA GitHub avant emploi. Voir [la procédure de mise en service](qualification-kvm.md).

Le [candidat historique](https://github.com/bcharthur/bouchaud-os/commit/ee311e024925e50d4f22ae128b31e9e52c05f1ee) conserve ses preuves et ses verdicts. Les deux tranches SMP1 et SMP2 sont vertes. SMP4 contient un échec au cycle 102. SMP8 est NON_QUALIFIANT. La reprise Ladybird a réussi à sa deuxième tentative. [Endurance historique](https://github.com/bcharthur/bouchaud-os/actions/runs/46140306888) · [Ladybird historique, tentative 2](https://github.com/bcharthur/bouchaud-os/actions/runs/46140302365/attempts/2)

Sur le nouveau SHA, lancer les checks hébergés admissibles. Le tag FULL déclenche entre autres l’endurance de 90 min. Attendre l’admission de la classe 8 avant de lancer cette campagne. Après succès de FULL, réévaluer seulement `integration-gate` si ses preuves étaient en cours. Lancer CERTIFICATION avec les deux classes dédiées disponibles, la convergence Ladybird/C22 et Nightly sur le même SHA. Un préflight TCG valide ne constitue pas une preuve KVM, et aucune de ces qualifications ne vaut essai physique sur le Trigkey.

### Queue de latence SMP4 hébergée : l'hôte, preuve appariée (2026-12-03)

Échecs SMP4 analysés : cycle 155 (`7253d729`), cycle 14 (`310433e4`, run 47145232279, artefact 15750370480) et main `95ab0678` (cycle 93). Le cycle 14, tentative 2, échoue sur « n'aggrave pas le pire cas » : 8 086 µs avec priorité contre 4 003 µs sans. Le pire réveil interactif ne vient pas d'une détection tardive (328 µs) mais d'une **attente d'élection de 7 492 µs**, contemporaine d'une section masquée de 4 007 µs dans le vecteur 0x20 (tick), avec 11 sections masquées de plus d'une milliseconde dans la phase.

Le témoin apparié est la même image `7253d729`, le même TCG SMP4 et le même banc (`run_ordonnanceur_attribution.sh`, seuils inchangés), sur le PC de développement (Ryzen 7 7800X3D). Seul le nombre de fils hôte change :

| Fils hôte (cœurs physiques) | Passes | QUALIFIE_OK | NON_QUALIFIANT | QUALIFIE_ECHEC | Sections masquées > 1 ms, normal / interactif |
|---|---|---|---|---|---|
| 4 (2), comme le runner hébergé | 100 | 95 | 4 | 1 | 447 / 290 sur 136 phases |
| 8 (4) | 30 | 30 | 0 | 0 | 7 / 3 sur 37 phases |

Le code invité est identique dans les deux lignes. Les longues sections « masquées » apparaissent quand quatre vCPU TCG et les fils de QEMU se partagent deux cœurs physiques. Ce sont donc des vCPU désordonnancés par l'hôte, et TCG ne publie aucun temps volé qui permette de les écarter. **Conclusion** : sur runner hébergé, la queue SMP4 mesure l'hôte et non un défaut noyau démontré. Aucun seuil n'a été modifié.

Proposer pour SMP4 la séparation déjà décidée pour SMP8 (stabilité hébergée, précision locale KVM) relève d'une **décision du mainteneur**. Elle n'est pas appliquée.

Le job KVM SMP4 de #401 (job 144319542312) se lit autrement. Son échec « 9 237 contre 8 797 µs » est le **témoin console synchrone** (`CONSOLE_OFF_TEMOIN … (temoin, non compte)`), que le banc ne compte pas par conception. Dans ce témoin, le réveil interactif attend 8 157 µs derrière le fil noyau `diag-noyau`, qui écrit en synchrone (`console_synchrone_pire_us=17121`). C'est exactement ce que la console asynchrone corrige. La passe principale SMP4 KVM est `QUALIFIE_OK` 2/2. L'étape réellement rouge du job est autre : « fil noyau migrable derrière un cœur muet ». En KVM SMP2, le fil épinglé sur le BSP ne reprend pas dans les 50 ms qui suivent le démasquage (`epingle_tours_apres=0`). Le défaut existe déjà sur main ; sa cause reste ouverte (hypothèse : le BSP tenu par le shell de l'autorun). Il revient en KVM SMP4 sur la cible cœur 0 (#449, `p13 / probes`) ; il n'est pas reproduit en TCG SMP4 cœur 0 imposé (6/6, 26 à 35 tours). Depuis #454, la ligne `SERIE_DORMEUR_EPINGLE` dit, au prochain échec, si le témoin a jamais été élu et où il attendait.
