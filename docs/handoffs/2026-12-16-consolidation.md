# Consolidation de #430 · 16 décembre 2026

Tête de #430 : `9de1a4ac`. Aucun code modifié dans cette passation ; elle consigne des mesures, un déploiement et une stratégie. Suite de la [passation du 15 décembre](2026-12-15-self-hosting.md) (présente dans #430).

## Preuve KVM locale `reveils-smp8-kvm` : FAIL, non publiée

Banc officiel, SHA exact, image CI vérifiée, seuils et nombre de passes inchangés. Dossiers dans `~/.local/share/bouchaud-lab/preuves-locales/` (Debian-D), conservés tels quels :

| Série | Heure | Passes OK / KO | Passes KO | Remarque |
|---|---|---|---|---|
| `…174415` | 17:44 | 9 / 1 | 1 | VM WSL démarrée ~5 min avant ; p99 interactif 68–124 µs |
| `…180228` | 18:02 | 6 / 4 | 1, 3, 8, 9 | j'exécutais des commandes en parallèle |
| `…180551` | 18:05 | 6 / 4 | 2, 3, 5, 8 | en partie concurrent |
| `…180914` | 18:09 | 7 / 3 | 2, 4, 10 | aucune activité de ma part |

**Invariant violé (série 1, passe 1)** : « n'aggrave pas le pire cas au-delà du bruit au repos » : pire réveil interactif 8 234 µs contre 3 767 µs sans priorité + 208 µs de bruit. Les quatre autres critères de la passe passent (p99 interactif 124 µs). Les passes KO suivantes violent le même critère, parfois aussi « raccourcit la queue de latence ».

**Cause : contamination de l'hôte, pas démontrée comme défaut du noyau.**
- Les 8 234 µs sont deux absences de battements sur un cœur (élection inexpliquée 6 586 µs, trou de tic 17,5 ms). Le noyau n'avait pas masqué les interruptions plus de 1,06 ms et le temps volé publié valait 0 : le compteur « inexpliqué » met donc l'absence au compte du noyau, comme prévu.
- Sans aucun invité, une boucle de spin sur les mêmes fils d'hôte subit 346 trous > 5 ms et 145 > 10 ms en 60 s sur 8 fils (max 12,7 ms) ; 5 trous > 5 ms en 20 s sur 1 fil, 2 sur 4 fils, ~380 sur 8 fils, 7 141 sur 16 fils. Le temps volé du KVM imbriqué (WSL2 sur Hyper-V) ne voit pas la préemption de l'hôte.
- Le démarrage à froid n'est pas la cause : des événements inexpliqués apparaissent dans presque toutes les passes, et la phase au repos se dégrade aussi dans les séries 2 à 4 (p99 repos 130–1 140 µs contre 94–230 µs en série 1).

**Limite** : WSL2 ne fournit pas un hôte assez calme pour cette preuve de façon répétable. Pas de seuil modifié, pas de passe retirée, pas de nouvelle campagne en boucle ; rien n'a été publié (`--publie` relancerait un banc).

**Prochaine action** : rejouer sur Linux natif avec KVM, sur le même SHA.
1. Démarrer le PC de développement sur un Linux (session live, aucun disque écrit). Paquets : `qemu-system-x86 musl-tools build-essential git gh unzip util-linux python3`.
2. `gh auth login`, puis `git clone https://github.com/bcharthur/bouchaud-os && cd bouchaud-os && git switch --detach 9de1a4ac2226ca055cf4b408ecbe75315a14db08`.
3. `lscpu -e=CPU,CORE` : choisir un fil logique par cœur physique pour `--cpus-hote` (la numérotation diffère de WSL).
4. `python3 tools/ci/reliability/preuve_reveils_locale.py 9de1a4ac2226ca055cf4b408ecbe75315a14db08 --smp 8 --passes 10 --cpus-hote <liste>` ; ajouter `--publie` seulement à la dernière exécution voulue, succès ou échec, après accord d'Arthur.

## Anomalies Ladybird du run 49839110281 (cause racine non prouvée)

Intermittentes : « e2e parcours (tcg SMP4) » en échec sur 2 runs sur 6 récents (dont `c9614506`, avant le changement d'ordonnanceur) ; « endurance 20 min KVM » en échec sur 1 run sur 3 résolus. Pas un défaut du runner (DNS et page de test OK), pas démontré comme régression de #430.

- **E2E-04G / E2E-05** : après la navigation vers `google.com`, le RequestServer garde les requêtes 0 à 6 en `RetrieveCookie` de 17:07:21 à 17:13:32. La navigation suivante (article local, E2E-05) attend derrière. Hypothèse : réponse du processus UI à `RetrieveCookie` perdue au moment de l'échange du WebContent (pid 27 → 28). À reproduire en local avec l'image du job.
- **Endurance** : 186 cycles OK, puis faute de page de `/bo-navigateur` (pid 18, adresse sans VMA `0x444c0bc93858`, `memcpy` ← `IPC::TransportSocket::read_incoming_messages`) 3 ms après le `fork` d'un WebWorker. Le bilan « zéro cycle » vient du dépouillement qui échoue après ce crash. Deux pistes non tranchées : course dans `TransportSocket` côté Ladybird, ou état mémoire du processus parent après un `fork` multifil côté noyau. Artefact : `ladybird-endurance-longue` du run.

## Déploiement physique (Trigkey 192.168.1.95)

| Candidat | Séquence | Résultat |
|---|---|---|
| `lab-9de1a4ac2226-s1797441295` | 1797441295 | **Construit sans l'index des volumes RustRover (erreur de ma part : `volumes.sh` non chargé)**. Basculé, `QUALIFIE_PHYSIQUE`, mais sans carte RustRover dans Logiciels. Remplacé aussitôt. |
| `lab-9de1a4ac2226-s1797442443` | 1797442443 | Même commit, index des volumes inclus. `CANDIDAT_SAIN`, `QUALIFIE_PHYSIQUE` (9 contrôles PASS), OTA en ~2 min, STATE et atelier conservés. |

Niveau atteint : **PHYSICAL** pour le démarrage, la santé et le retour d'état du slot. Charger `volumes.sh` (index RustRover) avant tout `bplab deployer`. Garde correspondante : branche `fix/lab-volumes-rustrover` (`a963e9b6`, une PR courte vers `main`) : `bplab` refuse désormais un candidat `lab-nvme` sans `BO_RR_INDEX`, `BO_RR_RUST_INDEX` ni `BO_RR_LOGO` ; 69 tests hôte OK sous Linux (HOST).

Essais fonctionnels (terminal de RustRover, pilotage en texte du direct) :

| Essai | Résultat |
|---|---|
| RustRover | ouvre seul le projet `bouchaud-os`, branche `features/self-hosting-physique`, sans nouvelle approbation : **PHYSICAL PASS** |
| Git, `gh auth status` | clone à `90353fd`, `gh` connecté `bcharthur` après redémarrage : **PASS** |
| Ctrl+C sur `sleep 100` et `sleep 100 \| cat` | prompt rendu en < 7 s : **PASS** |
| Claude Code 2.1.100 | binaire présent ; lancement sur l'assistant de première configuration (thème, puis choix de connexion). **Non établi** si une connexion existait avant le redémarrage : **NOT_RUN** pour la persistance (`.claude.json` et `.claude/.credentials.json` figurent dans `FICHIERS_SECRETS`) ; la connexion demande Arthur (compte, navigateur) |
| Codex, inotify, compilation du noyau et incrémentale après redémarrage, presse-papiers dans les deux sens, stabilité du navigateur, retour A/B après sauvegarde | `NOT_RUN` |

Laissé ouvert sur le Trigkey : l'assistant de connexion de Claude Code dans le terminal de l'IDE et une fenêtre Ladybird sur la page de connexion Claude (Ctrl+C dans le terminal, fermer la fenêtre). Une note du Trigkey porte un état « NON SAUVE » sans modification de contenu. Arthur a repris la souris pendant l'essai ; le pilotage s'est arrêté.

## Livraison vers `main`

Faits : #430 = 104 commits, 214 fichiers (+14 452 −494), mergeable. Gates obligatoires : `fast-gate`, `non-regression-gate`, `reliability-gate` verts ; `integration-gate` = `PENDING — Dernière campagne FULL en cours` (verdict du gate, pas un échec de test). FULL `49839753102` : `NO-GO` par campagnes en cours (Ladybird, endurance) et preuve locale absente. Ladybird FULL `49842368028` : rouge sur `primitives / probes` et `primitives / reveil-precis` (P13 `NON_QUALIFIANT` sur runner hébergé : « la charge ne retarde pas l'élection : 8 à 14 réveils sur 300, minimum 15 », aucun échec de noyau) et `verdict de convergence`.

Le profil exigé se décide dans `tools/ci/fabric_pr_gate.py` : FAST (documentation textuelle seule), FABRIC (domaines migrés, aucun chemin `tools/ci/`, `.github/`, `targets/`, `.cargo/` ni non catégorisé), sinon FULL, qui exige la preuve locale KVM. Profil par ensemble de #430 d'après le code du gate : ordonnanceur (4 fichiers, trois commits) FULL ; noyau/compat (34 fichiers) FABRIC sur ses seuls chemins `src/`, à revérifier avec leurs tests ; système de fichiers/atelier, GUI/dock, userland/ladybird, laboratoire, CI : FULL ; documentation : FAST.

Constats qui orientent le choix :
- Découper ne retire pas la preuve locale pour la majorité des ensembles : ils restent FULL.
- L'ordonnancement n'est pas une dépendance du reste fonctionnel, mais il corrige la régression d'endurance SMP1/SMP2 : sans lui, les autres ensembles restent derrière une endurance rouge, comme `main`.
- Les rouges structurels du FULL hébergé (P13 non qualifiant, endurance SMP4/SMP8 en surréservation TCG depuis le 28 novembre) frappent toute PR FULL, y compris celles de `main`. Ce ne sont pas des défauts de #430.

**Recommandation (GO à donner par Arthur)** : option A, une seule PR. Avant fusion : preuve KVM sur Linux natif (ci-dessus), fin des campagnes en cours sur `9de1a4ac`, relance d'`integration-gate`. Si les rouges P13 hébergés persistent, la décision de politique est la vôtre : exécuter P13 et l'endurance sur un runner auto-hébergé Linux natif plutôt que d'abaisser une exigence. Option B (PR séparées) seulement si l'option A reste bloquée après la preuve native : documentation (FAST), puis noyau/compat, puis ordonnanceur avec sa preuve, puis le reste.

Aucune fusion, aucun contournement, aucun seuil modifié.

## Lenteur de la page de connexion Claude sur le Trigkey (journaux physiques, build `9de1a4ac`)

Mesures sur le Trigkey (PHYSICAL), enregistreur de console continu pendant la session.

- **Pas le noyau.** Fil principal de WebContent : 99,9 % de ses échantillons en espace utilisateur pendant le défi anti-robot de claude.ai ; CPU global 2 à 7 %, écran à 0–4 images/s (le fil principal ne repeint plus), délai clic→image jusqu'à 943 ms.
- **Interpréteur WebAssembly.** 90 % des échantillons nommés sont dans `Wasm::BytecodeInterpreter` (opérations entières i32 : hachage / preuve de travail). Le défi réel finit par « Couldn't verify your browser » après ~7 min.
- **Le JIT Cranelift fonctionne** : module d'essai à boucle, 5·10^7 itérations en 48 ms, `EXEC_AUXILIAIRE_RENDU` vu. Pour le module du défi, **aucun lancement de `cranelift-compiler`**, alors que des fils de pool ont travaillé quelques centaines de ms : le module est très probablement non éligible (`Validator.cpp` : fonctions avec locaux/résultats `v128` ou référence, mémoire 64 bits, appels à retours multiples → restent interprétées). **HYPOTHÈSE non démontrée** ; elle se tranche en extrayant le module du défi.
- **Registre MAP_SHARED** (PR #434) : 1 171 nœuds et 86 395 pages parcourus linéairement sous un verrou global ; corrigé, mais sans effet sur ce défi (noyau ≈ 0 %).
- **Bruit à traiter** : ~510 `SECURITY-DENY` `/dev/input` en 20 min (scan SDL manette dans WebContent) et 5 × 32 `fs-remove` de `.uuid` de fontconfig refusés.
- **Contournement de connexion** : se connecter à Claude Code depuis le PC (URL de connexion ouverte sur un autre appareil, code collé dans le terminal du Trigkey), sans passer par Ladybird.
- Niveaux : mesures PHYSICAL ; correctif #434 compilé et gardes HOST, gain NOT_RUN.

## Fréquence CPU et module Wasm du défi (suite, build `3cbbb4718ac7` = #430 + #434 + mesure de fréquence)

- **Fréquence (PHYSICAL, branche `features/frequence-effective`, lecture seule)** : APERF/MPERF relevés par cœur (tic du BSP, IPI de quantum des autres), ligne série `CPU_FREQ`. Le Ryzen 7 5800H repose à ~1,9 GHz (P-state 1), monte à 3,4–3,8 GHz sous charge (référence TSC 3,19 GHz) ; boost matériel actif (`HWCR.CpbDis=0`) ; CPPC désactivé (`enable=0x0`), le micrologiciel pilote. Aucun défaut noyau démontré : **aucun MSR n'est écrit**. Forcer P0 resterait à justifier par une mesure de gain (`NOT_RUN`).
- **Module du défi** : `claude.ai/login` (et la page d'autorisation OAuth) charge un seul module Wasm de 123 602 octets (+ deux de 8 octets hCaptcha). Sans SIMD, référence, multi-valeur ni mémoire 64 bits : **l'hypothèse d'inéligibilité est fausse**. Sur le Trigkey, `cranelift-compiler` est bien lancé pour ce module et le régime établi est rapide (~0,1 ms par appel d'essai, imports neutres). La page de connexion elle-même charge vite (CPU 1 %).
- **Reste ouvert** : la lenteur observée n'apparaît qu'après la saisie de l'e-mail (preuve de travail avec arguments réels), que je n'ai pas rejouée (aucun identifiant saisi à la place d'Arthur). Prochaine étape : rejouer avec la session d'Arthur et suivre `EXEC_AUXILIAIRE_RENDU` + `[PERF-RIP]` pendant le défi.

## Essais physiques sur le Trigkey et blocages de livraison (soir du 16 décembre)

**Niveau : PHYSICAL**, candidat `3cbbb4718ac7` (SHA local : #430 + #434 + #435 rejoués sur `9de1a4ac`), puis base `9de1a4ac` redéployée pour comparer.

- **OK** : RustRover rouvre le projet restauré (branche `features/self-hosting-physique`), journal Git, terminal intégré, `git`, `cargo 1.98.0-nightly`, `claude 2.1.100`, `gh auth` toujours connecté après redémarrage OTA, Ctrl+C sur `sleep | cat`, `cargo check -j1` du noyau (39 s, puis incrémental après redémarrage sur la base).
- **DÉFAUT CONFIRMÉ, NON CORRIGÉ : `cargo check` du noyau en parallèle (jobs par défaut = 16) plante.** Cargo ou un `rustc` meurt (`PROCESS_FAULT` : instruction `hlt` de `abort()` en libc, code 139/134), 3 à 30 s après le lancement simultané de plusieurs `rustc` (fork + exec depuis un processus multi-fils). Reproduit 4 fois sur 4 avec les jobs par défaut, sur le candidat `3cbbb4718ac7` **et** sur la base `9de1a4ac` : **ni #434 ni #435 n'en sont la cause**. Avec `-j1` : 0 faute. Contournement : `CARGO_BUILD_JOBS=1`. Aucun message de `abort()` capturé (même avec `LIBC_FATAL_STDERR_=1`). Hypothèse non démontrée : course dans le `fork` copie-à-l'écriture (`AddressSpace::duplicate`, `src/kernel/memory/virtual.rs`) quand plusieurs fils d'un même père forkent en même temps. Même signature que l'anomalie d'endurance Ladybird (faute 3 ms après un `fork` d'un processus multi-fils). Prochaine action : banc de stress « N fils forkent + exec en parallèle, les autres fils écrivent » sous KVM pour reproduire hors Trigkey, puis correction ciblée.
- **NOT_RUN** : Codex (quota), inotify (le fichier d'essai créé depuis le terminal n'a pas été vérifié dans l'arbre du projet), presse-papiers dans les deux sens, groupes de processus, connexion Claude (captcha), récupération A/B (sauvegardes non vérifiées).

## Verdicts GitHub au 16 décembre
- #432 (docs) : FAST, GO.
- #433, #434, #435 : profil FULL (hors domaines migrés), `integration-gate` NO-GO « preuve FULL par tag absente ». Indépendantes entre elles et de #430.
- #430 : FULL ; `integration`, `reliability`, `nightly`, `doom` verts ; `endurance` (159/163 cycles, 4 NON_QUALIFIANT : réveils retardés par l'hôte) et verdict Ladybird (P13 hébergé NON_QUALIFIANT) rouges ; preuve locale `reveils-smp8-kvm` absente (signataire `bcharthur`). **`endurance.yml` est aussi rouge sur `main`** : aucune PR de code ne peut passer FULL tant que ce banc hébergé ne passe pas ou qu'Arthur n'arbitre pas autrement.

## Reprise cloud : défaut `cargo` en compilation parallèle (fiche de reprise)

**Symptôme (PHYSICAL, Trigkey 5800H, 16 CPU, 8 Go).** Dans le terminal de RustRover, `cargo check --target targets/x86_64-bouchaud_os_uefi.json` avec les jobs par défaut (16) termine par `Segmentation fault` (code 139) ou `could not compile core` (rustc code 134), 3 à 30 s après le lancement. Avec `-j1` : aucune faute, `Finished` en 39 s, y compris en incrémental après redémarrage. Reproduit 4/4 jobs par défaut, 0/2 avec `-j1`. Contournement : `CARGO_BUILD_JOBS=1`.

**Reproduction.** Candidat `9de1a4ac` (= base de #430, ni #434 ni #435) ou `3cbbb4718ac7` (même résultat) ; ouvrir RustRover → projet `~/RustroverProjects/bouchaud-os` → terminal → `cargo check --target targets/x86_64-bouchaud_os_uefi.json`. Le Trigkey reste sur `9de1a4ac` (`lab-9de1a4ac2226-s1797456005`, `QUALIFIE_PHYSIQUE`). Une session cloud n'a pas le Trigkey : elle doit reproduire sous KVM/QEMU (voir plan ci-dessous).

**Journal noyau (extraits, série, aucun secret).**
- `PROCESS_FAULT pid=104|157|65 image=/usr/lib/rust/bin/cargo reason=faute de protection generale rip=0x40004004e5c7 | 0x40004004f57d | 0x40004004e5c7 base=0x400000400000`, `insn=f48b4818440fa3c17301f48b481c440f` (ou `f48b45180fa3f07301…`) : premier octet `f4` = **`hlt`**, l'instruction de repli d'`abort()` de la libc (le noyau la voit comme #GP en ring 3). Un `rustc` (pid 94) : `rip=0x40004004e669`, `insn=f4ebcd0f1f4000f4e92dffff…` (même motif `hlt`).
- Pile : `0x40004004ea7f`, `0x40004004ee12` (cadres d'`abort`, libc) puis des adresses du binaire `cargo` (non symbolisables avec certitude : le binaire de l'image n'est pas prouvé identique au `cargo 1.98.0-nightly (fbb61be30 2026-05-26)` de la toolchain WSL ; base de chargement `0x400000400000`, PIE).
- Juste avant : trois `PERF_FORK pere=157 enfant=163|164|165 image=/usr/lib/rust/bin/cargo` en 5 ms (`duree_us` 1,1–2,2 ms, `pages_partagees_cow` ≈ 3 820–3 853, `pages_empruntees=6586`), chacun suivi de `EXECVE_SYSCALL_ENTER` puis `PERF_EXECVE image=…/rustc … liberation_us≈1000–2000 pages_rendues≈3800`. Cargo meurt 2 à 6 ms plus tard ; les `rustc` fils meurent en SIGABRT (134) ≈ 0,6 ms après lui. Cargo a ~13 fils à ce moment.
- Compteur global `cow_pendant_invalidation_fork` (`FORK_TLB_AVANT_COW`) passe de 5 à 6 pendant la rafale : la fenêtre « invalidation de fork non acquittée / casse COW » est atteinte en vrai.
- Pas de message d'`abort()` capturé, même avec `LIBC_FATAL_STDERR_=1` (la sortie d'erreur redirigée vers un fichier ne contient rien). Dernier relevé de console conservé sur le PC de développement : `~/lab/console-live.log` (Debian-D, 15 Mo, non publié ; extrait nettoyé `~/lab/cl-propre.log`).

**Hypothèses (aucune démontrée).**
1. **Course dans le `fork` copie-à-l'écriture d'un père multi-fils** (privilégiée). `AddressSpace::duplicate` (`src/kernel/memory/virtual.rs` ≈ l.2174) rétrograde les PTE du père en COW sous `Mm`, mais l'invalidation TLB des autres cœurs s'exécute après (`src/compat/linux/proc.rs` ≈ l.85–127, `debut/fin_invalidation_fork`). Ce défaut a déjà un historique : C22 (`BOUCHAUD_FORK_TLB_AVANT_COW_V1`, `prepare_casse_cow` ≈ l.1933 de `virtual.rs`) = « fil du père écrit par une traduction périmée dans l'ancienne frame, puis une casse COW copie l'ancienne frame et perd l'écriture ». Le correctif actuel couvre la casse COW pendant l'invalidation d'**un** fork ; **plusieurs forks simultanés** depuis des fils différents (cargo : un fil par `rustc`) restent à vérifier : compteur `invalidations_fork_en_vol`, ordre `duplicate` → `debut_invalidation_fork` → `execute` → `fin_invalidation_fork`, cas « PTE déjà COW » (`cow_deja_retrogradee`).
2. **Comptage des frames à l'`execve` du fils** : `PERF_EXECVE … pages_rendues≈3800` rend l'espace COW hérité (`partage_lot` / `COW.lock()`). Une part comptée en trop ou en moins rendrait une frame encore utilisée par le père à l'allocateur (corruption du tas du père, `abort()` en libc, sans message).
3. **Même famille que l'anomalie d'endurance Ladybird** (faute de page dans `memcpy` ← `IPC::TransportSocket::read_incoming_messages` 3 ms après le `fork` d'un WebWorker, 1 échec sur 3, run 49839110281) : père multi-fils qui fork.
- Écartée : #434 (registre `MAP_SHARED`) et #435 (lecture APERF/MPERF) — le défaut existe sur `9de1a4ac` nu.

**Fichiers concernés.** `src/kernel/memory/virtual.rs` (`duplicate`, `prepare_casse_cow`, `AddressSpaceIdentity::{debut,fin}_invalidation_fork`, `TlbInvalidation`), `src/compat/linux/proc.rs` (`sys_fork`, `vfork`), `src/kernel/memory/cow*` (table `COW`, `partage_lot`, `rend_frame_possedee`), `src/arch/x86_64/idt/exceptions.rs` (shootdown TLB).

**Plan de reprise (sans Trigkey).**
1. Écrire un banc de stress userland sous QEMU/KVM SMP8 : un processus à N fils qui écrivent en boucle dans un tas partagé (somme de contrôle par page), tandis que M fils font `fork` + `execve` en parallèle ; vérifier la somme à la fin. Critère de succès de la correction : 0 corruption sur ≥ 200 itérations ; sinon NON_QUALIFIANT. Ne rien relâcher dans les gates existantes.
2. Si le banc ne reproduit pas, rejouer `cargo check` du noyau dans une image de test (toolchain dans l'atelier) sous KVM natif, jobs par défaut.
3. Corriger au plus près (ordre invalidation/COW ou comptage des parts), ajouter le banc comme test, puis seulement qualifier sur le Trigkey (`bplab file ajoute <commit>`).
4. Lien avec #430 : ce défaut bloque « compiler le noyau sur le Trigkey » (objectif Convergence) mais pas les gates GitHub.

**État au moment de la coupure du PC de développement (16 décembre, soir).** Branches poussées, aucune fusion dans `main` : `docs/consolidation-2026-12-16` (#432), `fix/lab-volumes-rustrover` (#433), `fix/registre-partage-indexe` (#434), `features/frequence-effective` (#435). Le Trigkey est sur le dernier candidat sain `9de1a4ac` (`lab-9de1a4ac2226-s1797456005`), file de candidats vide, aucune mise à jour en attente. Fichiers de labo (mirroir OTA, journaux) uniquement sur le PC de développement : sans conséquence pour la reprise. À ne pas perdre côté utilisateur : la modification locale non commitée de `tools/lab/bplab.py` dans le worktree `D:\Bouchaud-OS-Reprise` (branche `codex/consolidation-runtimes`) n'est pas à moi et n'est pas poussée.
