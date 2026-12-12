# Atlas vibeOS → Bouchaud OS

## 1. En-tête

| Champ | Valeur |
|---|---|
| Nom | vibeOS (DimitriFourny), noyau monolithique Rust à handles, **arm64**, QEMU `virt` (HVF/TCG) |
| URL officielle | https://github.com/DimitriFourny/vibeOS |
| SHA étudié | `95012b38d239eb24bb902412b7308bf8873d0edc` (clone superficiel, commit du 2026-12-03) |
| Bouchaud comparé | `~/projects/bo-lot4` @ `2d881ebd` (branche `claude/lot-integration-20261208`) |
| Licence racine | MIT, `LICENSE` : « Copyright (c) 2026 DimitriFourny » |
| En-têtes par fichier | aucun en-tête de licence/SPDX dans `kernel/`, `libs/`, `xtask/` (grep `license\|copyright\|SPDX`, 0 en-tête) ; aucun champ `license` dans les `Cargo.toml` → tout le code relève de la MIT racine |
| Exceptions (données, pas du code) | polices `assets/fonts/*.ttf` : **SIL OFL 1.1** (`OFL-Lato.txt`, `OFL-SourceCodePro.txt`) ; vecteurs de test **Apache-2.0** : `libs/crypto/tests/vectors/wycheproof/LICENSE`, `.../speccheck/LICENSE`, `libs/tls/tests/data/limbo/LICENSE` ; vecteurs NIST/RFC (domaine public / IETF trust) |
| Dépendances tierces | **zéro crate** (règle dure n°1, `CLAUDE.md:12-13`, `Cargo.toml` racine sans dépendance externe) |
| Obligations | toute copie ou portion substantielle : reproduire la notice MIT complète (copyright + permission) dans le fichier copié et dans `THIRD_PARTY_NOTICES.md` (section « Incorporé aujourd'hui ») ; un fichier dérivé reste MIT pour sa partie vibeOS, ce qui est compatible avec `MIT OR Apache-2.0` (`Cargo.toml:7`). Ne pas copier les polices OFL ni les vecteurs Apache sans leur propre licence |
| Réserve | dépôt écrit en grande partie par agents IA (`CLAUDE.md` = « contract every contributor (human or agent) ») ; clone superficiel : historique et provenance des auteurs non vérifiables au-delà de `LICENSE` |

Spécifique ARM64 (à ne pas transposer tel quel) : `svc #0`/x8 (`libs/rt/src/sys.rs:13-16`), TTBR0/TTBR1 + ASID (`kernel/src/mm/asid.rs`), `TPIDR_EL1` pour le per-CPU, `dsb ish` avant commutation (`sched/mod.rs:73-74`), noyau `softfloat` + FP paresseux, PSTATE.DIT, GIC/SGI, `wfi`, comparateur du timer générique (one-shot natif). Les mesures HVF (« aller-retour inter-CPU ~8x », `balance.rs:58`) ne valent pas pour x86 xAPIC/x2APIC.

Tests lancés ici (HOST, x86_64 Linux, toolchain 1.100.1, `CARGO_TARGET_DIR` en scratchpad) : `vibe-gfx` 58 ok, `vibe-proto` 10, `vibe-ui` 77 (+2 ignorés), `vibe-wm` 68 (+1), `vibe-agent` 27, `vibe-fs` 35 (+3), `vibe-net` 58 (+1) ; 0 échec. Les bibliothèques pures sont donc portables sur x86-64. Autotests noyau (`selftest`, QEMU aarch64) : **NOT_RUN**.

## 2. Modules

### kernel/src/sched — ordonnanceur
| Rôle | Fichiers | Invariants | Tests | Pour Bouchaud |
|---|---|---|---|---|
| Fair-share par vruntime, files par CPU, tickless, placement au réveil, vol par CPU au repos, poussée à l'expiration | `sched/mod.rs` (912 l.), `rq.rs` (VecDeque trié, `insert` l.52), `balance.rs` (`select_cpu` l.50, `push` l.90, `steal` l.139), `thread.rs` | `mod.rs:42-74` : `Thread::cpu` = file propriétaire, état modifié seulement sous son verrou ; verrou de file tenu à travers `cpu_switch_to` ; ordre des verrous : attente → files (CPU croissant, 2 max) → timers → tas ; pas de timer si la file est vide (`mod.rs:549`) ; bonus de sommeil borné 3 ms (`l.98`), tranche 10 ms (`l.93`) | `sched/tests.rs` : 15 autotests `selftest` (équité 2N/N, pinning, migration, réveil, « sleeper not delayed by spinners ») — **QEMU uniquement** | Bouchaud a déjà files par CPU sans verrou (`scheduler/runqueue.rs:1-80`, bitmaps 2 bandes) et vol (`equilibrage.rs:47`, `ordonnancement.rs:316`). Manquent : équité par temps CPU (tourniquet au bit, `runqueue.rs:239`), poussée à l'expiration (vol seulement), placement « wake-affine » (`balance.rs:63-71`, absent de `reveil.rs:208-230`), tickless (quantum LAPIC **périodique** 4 ms sur Trigkey AMD, `smp.rs:25,821-834`) |

### kernel/src/mm — mémoire
| Rôle | Fichiers | Invariants | Tests | Pour Bouchaud |
|---|---|---|---|---|
| Buddy unique (frames user + noyau) ; pages noyau en arènes 2 Mio basses ; tas : 20 classes sur dalles d'une page, caches par CPU, dalles vides rendues | `mm/buddy.rs` (1 octet/page, `alloc_lowest` l.210), `kpage.rs` (arènes, `PageDesc` 16 o/page, en-tête l.1-52), `heap.rs` (classes l.76-79, `SPARE_SLABS=8` l.218, `put_verdict` l.266, `keep_or_release` l.443, `cache_verdict` l.519) | `heap.rs:27-65` : empreinte bornée (caches ≤ 71 776 o/CPU, 8 dalles libres/classe), double free adjacent détecté **en production**, empoisonnement en `selftest` ; `kpage.rs:37-52` : arène active ⇔ bloc 2 Mio tenu ; ordre classe → ARENAS → buddy ; rien n'alloue sous ces verrous | `kernel/src/test/heap.rs` : 9 (dont `heap_burst_memory_comes_back` l.242, `heap_steady_pattern_moves_no_pages` l.414, `heap_integrity_checks_catch_bad_frees` l.438, `kpage_arenas_come_back` l.541) — **QEMU uniquement** | Bouchaud : frames = liste LIFO globale sous `SpinLockIrq` (`memory/virtual.rs:292-298`), compagnon séparé pour DMA et tas (`compagnon.rs:12-23` : pas de grandes pages, arène DMA à part) ; tas 6 classes 32..1024 (`heap.rs:67`), dalles **jamais rendues** (`heap.rs:42-55`, `dalles_tas.rs:3` « C9.1 n'essaie PAS encore de rendre une dalle ») |

### kernel/src/object — handles et canaux
| Rôle | Fichiers | Invariants | Tests | Pour Bouchaud |
|---|---|---|---|---|
| Handles `(génération<<16)|slot+1` avec droits ; une seule primitive d'attente ; canaux octets+handles ; ramasse-cycles des extrémités | `object/handle.rs` (l.1-60), `object/mod.rs` (recette d'ajout d'objet l.12-31), `channel.rs` (graveyard l.380-425, `Drop` l.427), `channel/gc.rs` (438 l., suppression d'essai, en-tête l.1-50, `collect_pending` l.150, `reclaim` l.206) | génération anti-ABA ; références comptées handles/inflight dans un mot atomique ; destruction des files **itérative** (pas de récursion sur la pile noyau) ; un écrivain bloqué sur budget déclenche `reclaim` avant échec | `channel/gc_tests.rs` : 4 (`channel_cycles_are_collected` l.38, `..._hanging_off_a_live_queue_survives` l.87, budget l.119), `object/tests.rs` — QEMU | Bouchaud a l'équivalent handles/droits/génération (`NATIVE_ABI.md:70-74`). Il refuse seulement l'auto-cycle (`native/ipc/channel.rs:45-53`) ; `Drop` (l.121-129) ne vide rien ; `Message` porte des `Arc<Object>` (`message.rs:11-19`) → cycle A↔B entre deux canaux et chaîne imbriquée non traités ; canal non testé sur l'hôte |

### libs/gfx — graphisme 2D
| Rôle | Fichiers | Invariants | Tests | Pour Bouchaud |
|---|---|---|---|---|
| Surfaces, blit, formes AA, dégradés, ombres, chemins, TrueType maison, `Region` sans allocation | `libs/gfx/src/lib.rs` (l.1-30), `span.rs` (boucles auto-vectorisées, aucun `cfg(target_arch)`), `font.rs` (lectures bornées, l.1-5), `region.rs` | pixel `u32` ARGB **prémultiplié** ; tout dessin passe par `Canvas` clippé (jamais hors bornes) ; police malformée → erreur, jamais panique | 58 HOST ok (`tests/fonts.rs` : fuzz de polices corrompues l.237) | Bouchaud : `fontdue` + repli maison (`gui/font.rs:3-12`, `Cargo.toml:199`), région sparse déjà là (`gui/degats.rs:1-10`). Peu à prendre |

### libs/ui — boîte à outils
| Rôle | Fichiers | Invariants | Tests | Pour Bouchaud |
|---|---|---|---|---|
| Arbre retenu construit une fois, messages typés, `WidgetId`, thème « Lagoon », `Scale::px` | `libs/ui/src/lib.rs` (l.1-35), `layout.rs`, `paint.rs`, `theme.rs` | pas d'horloge ni d'appel système ; seul ce qui change est repeint, la `Region` est rendue ; état stable = **zéro allocation** | 77 HOST ok : `tests/alloc.rs` (GlobalAlloc compteur), `tests/damage.rs` (incrémental == repeint complet, chaque pas de chaque app) | Atelier a ses jetons/échelle (`gui/atelier/jetons.rs`, `echelle.rs`) ; réutiliser **la méthode de test**, pas le thème |

### libs/wm + libs/proto — compositeur ring 3
| Rôle | Fichiers | Invariants | Tests | Pour Bouchaud |
|---|---|---|---|---|
| Moteur de compositeur + shell en bibliothèque pure ; le binaire `user/compositor` ne fait que la colle | `libs/wm/src/lib.rs` (contrat hôte l.14-60), `engine.rs`, `clients.rs`, `libs/proto/src/lib.rs` | chaque entrée prend `now` ; copie privée des lignes abîmées au commit (pas de déchirure, tampon client jamais lu pendant la composition) ; `HostAction::ReleaseBuffer` ; jamais de panique sur client hostile | 68 HOST ok : `tests/hostile.rs` (handshake, tailles absurdes, floods), `tests/damage.rs` (session « monkey » aléatoire, framebuffer incrémental == repeint complet, l.1-5) ; proto 10 | Bouchaud : boucle du bureau = **fil noyau** (`FENETRES_RING3_PLAN.md:16`, `gui/window_manager.rs:542`), 27 appels directs `crate::kernel::timer` dans `window_manager.rs` (temps non injecté) ; `composited` ring 3 en C (`userland/services/composited/composited-slice.c`, 1 822 l.) |

### libs/fs — système de fichiers
| Rôle | Fichiers | Invariants | Tests | Pour Bouchaud |
|---|---|---|---|---|
| FS copy-on-write, 2 superblocs alternés, générique sur `BlockDevice`, `fsck` | `libs/fs/src/lib.rs` (l.1-40), `tree.rs`, `space.rs`, `fsck.rs` | tout état après coupure se monte, passe `fsck` et égale le modèle à une frontière d'opération | 35 HOST ok : `tests/crash.rs` (modèle : écritures après le dernier flush **perdues, arrivées ou déchirées par secteur 512 o, dans n'importe quel ordre**), `model.rs`, `corrupt.rs`, `noalloc.rs` | `/persist` Bouchaud : coupure **dans l'ordre** après chaque écriture + superbloc déchiré (`tools/fs/test_commit_crash.rs:25-27,79,278`) ; pas de réordonnancement après barrière |

### libs/net — pile réseau
| Rôle | Fichiers | Invariants | Tests | Pour Bouchaud |
|---|---|---|---|---|
| Ethernet/ARP/IPv4/ICMP/UDP/TCP/DHCP pur ; temps, trames, graine injectés ; `next_deadline()` | `libs/net/src/lib.rs` (l.1-30), `tcp.rs`, `ring.rs` | pas d'horloge ni d'aléa propre ; mémoire bornée ; pile au repos sans échéance avant T1 | 58 HOST ok (`tests/hostile.rs` mutations par couche) | Bouchaud utilise `smoltcp` 0.12 (`Cargo.toml:196`) + tests `tools/net/test_ipv4_hardening_property.rs` |

### libs/agent — agent IA
| Rôle | Fichiers | Invariants | Tests | Pour Bouchaud |
|---|---|---|---|---|
| Boucle agent en machine à états, formats Anthropic/DeepSeek, outils typés, journal de session JSONL, confinement d'espace de travail, clé liée à une origine | `libs/agent/src/lib.rs` (l.1-18), `tool.rs` (`Permission` l.45-57, `Approvals::decide` l.246, `refused` l.290), `workspace.rs` (l.1-7), `keystore.rs` (l.1-20), `session.rs` | lecture libre ; modification = demande ; réseau = approbation **par origine**, jamais couverte par `--yes` ; non interactif ⇒ refus ; entrée du modèle validée contre le schéma dérivé de la même déclaration ; clé envoyée uniquement à son origine | 27 HOST ok (`fake.rs` = serveur de modèle scripté ; `tool.rs:323` `network_approvals_are_per_origin_and_not_covered_by_yes`) | Bouchaud : « IA locale pensée comme service isolé » (`MODERNITY_AND_DIFFERENTIATION.md:11`, `ROADMAP_CURRENT.md:10`), rien d'implémenté |

### libs/abi, libs/rt
| Rôle | Fichiers | Invariants | Tests | Pour Bouchaud |
|---|---|---|---|---|
| ABI unique (numéros, erreurs, droits, structs) ; runtime user : handles RAII, threads, fs, net, TLS, sessions | `libs/abi/src/lib.rs` (1 591 l., l.1-20), `libs/rt/src/handle.rs`, `sys.rs` (`svc #0`) | numéros et structs **uniquement** dans `libs/abi` ; handle fermé au `Drop` | abi : 0 ; rt : 16 (cibles aarch64 pour la plupart) | Bouchaud : `src/kernel/native/abi/` + SDK C (`userland/libs/bouchaud-sdk/src/runtime.c`) ; pertinent seulement pour un service ring 3 en Rust |

### xtask
| Rôle | Fichiers | Invariants | Tests | Pour Bouchaud |
|---|---|---|---|---|
| Construction, image, QEMU run/test/e2e, captures + entrées par QMP, faux modèle IA | `xtask/src/main.rs` (l.927-966), `qmp.rs`, `screenshot.rs`, `e2e_*.rs` | `cargo xtask test` = verdict par code de sortie | e2e QEMU aarch64 — NOT_RUN | Bouchaud a `tools/ci/*.sh`, `tools/test.sh`, `bplab` ; rien à reprendre |

### CLAUDE.md (méthode)
Contrat unique code↔doc ; « pure libraries never make syscalls: OS glue feeds them events and time » (`CLAUDE.md` § Layout) ; `unsafe` avec `// SAFETY:` ; pas de `static mut`. Bouchaud applique déjà l'essentiel ; la règle « temps injecté » est celle qui lui manque dans `gui/window_manager.rs`.

## 3. Décisions

| Élément vibeOS | Décision | Justification | Fichier Bouchaud |
|---|---|---|---|
| Tas : liste libre par dalle dans le descripteur de page + `SPARE_SLABS` + rendu des dalles vides (`heap.rs:266-480`) | **ADAPTER** | résout exactement le lot « C9.2 » annoncé (`heap.rs:52-55`) ; structure à transposer sur `dalles_tas.rs`/`pages_tas.rs`, pas à copier (verrous, IRQ, `percpu` différents) | `src/kernel/memory/heap.rs`, `dalles_tas.rs`, `magasin.rs` |
| Classes de taille mesurées (20 classes, table `LOOKUP`) | **ADAPTER** | 6 classes en puissances de 2 (`heap.rs:67`) : jusqu'à ~50 % de perte interne ; mesurer d'abord la distribution Bouchaud | `src/kernel/memory/heap.rs` |
| `kpage` : arènes 2 Mio basses pour pages noyau | **ÉTUDE** | utile seulement après unification frames→compagnon (grandes pages, DMA, `compagnon.rs:12-23`) | `memory/virtual.rs`, `compagnon.rs` |
| Ramasse-cycles des canaux + destruction itérative (`channel/gc.rs`, `channel.rs:380-425`) | **ADAPTER** | cycle inter-canaux et chaîne imbriquée non traités (`ipc/channel.rs:45-53,121`) ; d'abord la destruction itérative (petit), puis la suppression d'essai | `src/kernel/native/ipc/channel.rs`, `message.rs` |
| Pas de timer sur CPU au repos ou à tâche unique (`sched/mod.rs:549`, `slice_check` l.845) | **ADAPTER** | Trigkey Zen 3 sans TSC-deadline ⇒ LAPIC périodique 4 ms sur 16 cœurs, y compris en `hlt` (`smp.rs:776-834,944`) ; one-shot LAPIC déjà utilisé (`smp.rs:857-863`) | `src/arch/x86_64/smp.rs`, `cpu/idle/scheduler.rs:133-137` |
| vruntime + bonus de sommeil borné | **ÉTUDE** | incompatible tel quel avec les bitmaps sans verrou (`runqueue.rs:1-80`) ; un modèle hôte d'équité doit précéder tout changement | `src/kernel/scheduler/runqueue.rs` |
| Placement wake-affine (`balance.rs:63-71`) | **ÉTUDE** | IPC composited↔clients et Navigateur multi-processus ; gain à mesurer en PHYSICAL (xAPIC non couvert par KVM) | `src/kernel/scheduler/reveil.rs:246` |
| Poussée à l'expiration de tranche (`balance.rs:90`) | **ÉTUDE** | Bouchaud ne fait que voler au repos (`ordonnancement.rs:299-330`) : 3 vs 1 tâches jamais rééquilibré | `process/thread/ordonnancement.rs` |
| Contrat « moteur pur » du compositeur (`libs/wm/src/lib.rs:14-60`) | **ADAPTER** (patron) | condition pour sortir `window_manager::boucle` du ring 0 (priorité CLAUDE.md) et pour un oracle monkey ; commencer par injecter `maintenant_ms` | `src/gui/window_manager.rs`, `userland/services/composited/` |
| Test « état stable = zéro allocation » (`libs/ui/tests/alloc.rs`) | **ADAPTER** | `magasin.rs:14` admet un compositeur qui alloue un tampon par trame ; aucun test ne le mesure | `tools/gui/test_rendu.rs`, `test_scene.rs` |
| Oracle « incrémental == repeint complet » en session aléatoire (`libs/wm/tests/damage.rs`) | **ADAPTER** | `tools/gui/test_rendu.rs:1-20` compare par dégât sur un rasteriseur minimal, sans séquence d'événements | `tools/gui/test_rendu.rs`, `test_degats.rs` |
| Modèle de coupure réordonnée/déchirée (`libs/fs/tests/crash.rs:1-6`) | **ADAPTER** | `/persist` sur NVMe/USB à cache d'écriture ; le test actuel coupe dans l'ordre | `tools/fs/test_commit_crash.rs` |
| Politique d'approbation de l'agent (`libs/agent/src/tool.rs:45-300`) | **ÉTUDE** (RÉUTILISER possible avec notice MIT) | pur, `no_std`, 0 dépendance hors vibe-json/http/crypto ; à brancher sur des droits de handle (`NATIVE_ABI.md:72`) quand le service IA existera | futur `userland/services/` |
| `keystore` origine-liée + `Resource SECRETS` jamais impliqué par `MANAGE` | **ÉTUDE** | modèle à reprendre pour les secrets d'un service IA (cf. interdits CLAUDE.md sur les secrets) | `docs/current/SECURITY_MODEL.md` |
| Handles à génération et droits | **REJETER** | déjà fait (`native/handle/`, `NATIVE_ABI.md:70-74`) | — |
| VM/VMO (`mm/vm.rs`, `object/vmo.rs`) | **REJETER** | carte VMA triée Bouchaud plus avancée (`memory/carte_vma.rs:1-30`, ~4 000 VMA Navigateur) | — |
| `vibe-gfx` police TrueType, `Region` | **REJETER** | `fontdue` + repli + région sparse déjà en place | — |
| `vibe-ui` thème Lagoon | **REJETER** | identité Atelier ; seule la méthode de test est retenue | — |
| `vibe-net`, `vibe-fs` (code) | **REJETER** | `smoltcp` + persistance/FAT32 en place ; ne garder que les modèles de test | — |
| `libs/abi`, `libs/rt`, `xtask` | **REJETER** | ARM64 (`svc`, x8), SDK C et outillage Bouchaud existants | — |

## 4. Top 5 (rendement / effort)

### 1. Test « zéro allocation en régime stable » + oracle aléatoire de repeint — effort S, risque faible
- **Problème mesurable** : `magasin.rs:13-15` décrit un compositeur qui alloue/rend un tampon par trame ; le bureau noyau alloue sous le tas partagé à 16 cœurs. Aucune mesure d'allocations par trame ; l'oracle actuel (`tools/gui/test_rendu.rs`) ne rejoue pas de séquence d'événements.
- **Source vibeOS** : `libs/ui/tests/alloc.rs` (GlobalAlloc compteur), `libs/wm/tests/damage.rs` (xorshift, monkey, incrémental == complet).
- **Cible Bouchaud** : `tools/gui/test_rendu.rs`, `tools/gui/test_scene.rs`, `src/gui/scene.rs`, `src/gui/degats.rs`.
- **Risque** : aucun sur le noyau (test hôte seul) ; peut révéler des allocations à corriger.
- **Invariant à tester** : après échauffement, N trames idle/survol/défilement → 0 allocation ; pour 10 000 événements aléatoires (graine fixée), tampon incrémental == repeint complet, pixel à pixel, dans chaque dégât présenté.

### 2. Modèle de coupure réordonnée et déchirée pour `/persist` — effort S, risque faible
- **Problème mesurable** : `test_commit_crash.rs:25-27` coupe « après chacune des écritures » dans l'ordre ; une écriture postérieure à la dernière barrière peut, sur NVMe/USB à cache, arriver avant une précédente ou être perdue seule. Non couvert.
- **Source vibeOS** : `libs/fs/tests/crash.rs:1-6` (trace des écritures + flushes ; chaque écriture après le dernier flush : arrivée / perdue / déchirée par sous-ensemble de secteurs 512 o).
- **Cible Bouchaud** : `tools/fs/test_commit_crash.rs` (étendre `Disque` l.79 avec un journal d'écritures et de barrières), `src/fs/persistance/superbloc.rs`.
- **Risque** : faible ; un échec = barrière manquante réelle dans `/persist`.
- **Invariant à tester** : pour toute coupure et tout sous-ensemble/ordre des écritures postérieures au dernier flush, le montage rend exactement l'ancien état complet ou le nouveau, jamais un hybride.

### 3. Canaux natifs : destruction itérative puis ramasse-cycles — effort S puis M, risque moyen
- **Problème mesurable** : `same_channel` (`ipc/channel.rs:45-53`) n'interdit que l'auto-envoi. Extrémité a1 (canal A) en file de B et b1 en file de A, tous handles fermés : les deux `Arc` d'état se tiennent → fuite permanente, `PEER_CLOSED` jamais levé. Une chaîne de N extrémités imbriquées (2 handles tenus à la fois suffisent) se détruit récursivement sur la pile noyau. À **prouver d'abord** par test hôte (compte `Weak`, profondeur).
- **Source vibeOS** : `kernel/src/object/channel.rs:380-425` (graveyard, `DRAINING`), `channel/gc.rs` (suppression d'essai, double collecte, `reclaim` avant échec de budget), `channel/gc_tests.rs:38-119`.
- **Cible Bouchaud** : `src/kernel/native/ipc/channel.rs`, `ipc/message.rs`, nouveau harnais `tools/native/test_canal_cycles.rs` (le canal n'a aucun test hôte aujourd'hui).
- **Risque** : concurrence (collecte vs envoi) ; IRQ ; ne jamais faire échouer une écriture légitime à cause de déchets en attente.
- **Invariant à tester** : cycle A↔B fermé ⇒ après collecte, `Weak::upgrade` des deux états = `None` ; extrémité atteignable depuis une file vivante survit ; chaîne de 100 000 niveaux détruite dans un fil à pile de 64 Kio sans débordement.

### 4. Tas noyau : rendre les dalles vides (C9.2) avec hystérésis — effort M, risque moyen-haut
- **Problème mesurable** : `heap.rs:42-55` : les blocs qui débordent du dépôt vont en réserve par classe, jamais au compagnon ; la mémoire retenue = pic historique par classe (`[MEM-NG-RESERVE]`). Une rafale Navigateur fige ce pic pour toute la session. Classes 32..1024 en puissances de 2 (`heap.rs:67`).
- **Source vibeOS** : `kernel/src/mm/heap.rs:266-480` (`put_verdict`, `push_partial`, `keep_or_release`, `SPARE_SLABS=8` l.218), descripteur `kpage::PageDesc` (classe, objets vivants, liste libre de la dalle), contrôles de double free l.519.
- **Cible Bouchaud** : `src/kernel/memory/dalles_tas.rs` (registre déjà compté par dalle), `heap.rs`, `pages_tas.rs`, `magasin.rs` ; tests `tools/smp/test_tas_pages.rs`, `test_magasin_depot.rs`.
- **Risque** : allocateur global, libérations en IRQ, registre `dalles_tas` borné et fail-open (une dalle non suivie ne doit jamais être rendue).
- **Invariant à tester** (hôte, sur tampon ordinaire) : après rafale puis libération totale, pages retenues par classe ≤ `SPARE` ; aucune dalle rendue tant qu'un objet y vit ; double free et libération dans la mauvaise classe détectés ; régime stable alloc/free sans mouvement de page.

### 5. Cœurs au repos sans tic sur Trigkey (LAPIC périodique) — effort M, risque haut, preuve PHYSICAL
- **Problème mesurable** : Zen 3 sans TSC-deadline (`smp.rs:776-790`) ⇒ `LVT_PERIODIQUE` 4 ms (`smp.rs:821-834`) sur chaque cœur, maintenu pendant `hlt` (`smp.rs:944`, `idle/scheduler.rs:133-137`) : ~250 IRQ/s × 16 cœurs machine au repos. Mesurable par les compteurs `timerN` par CPU déjà publiés.
- **Source vibeOS** : `kernel/src/sched/mod.rs:549` (`end = 0` si file vide), `slice_check` l.845, `time/timer.rs:90` `reprogram` (une échéance one-shot = min(tranche, timers)).
- **Cible Bouchaud** : `src/arch/x86_64/smp.rs` (`arm_local_scheduler_timer`, `arme_reveil_precis_avant_hlt` l.1378), `src/kernel/time/reveil_precis.rs` (décision pure).
- **Risque** : haut — historique de minuteurs perdus (P13_MINUTEUR_PERIME_V1, `smp.rs:1397-1415`) ; one-shot LAPIC dépend de la calibration du bus ; KVM ne couvre pas xAPIC (mémoire projet) ⇒ seule une campagne Trigkey fait foi.
- **Invariant à tester** : fonction pure `echeance_a_armer(file_vide, tache_unique, prochaine_echeance, fin_quantum)` : aucun tir si rien n'est dû ; jamais d'échéance plus tardive que le plus proche sommeil ; quantum armé dès qu'une 2e tâche est en file (test hôte exhaustif), puis compteur `timerN` ≈ 0 au repos en PHYSICAL.

Hors top 5 (effort L, rendement stratégique) : contrat « moteur pur » de `libs/wm` pour sortir `window_manager::boucle` du ring 0 ; premier pas peu coûteux : injecter `maintenant_ms` à la place des 27 appels `crate::kernel::timer` de `gui/window_manager.rs`.
