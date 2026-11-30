# Registre documentaire des candidats — 30 novembre 2026

Base de l’archive : `51005c2e0328d38315433ca353b63e302ad6ddf0`. 15 PR ouvertes au relevé, 7 674 occurrences de fichiers documentaires (versions répétées comprises). Les chemins ci-dessous sont ceux du diff à trois points exporté par Git. Ils ne constituent pas une preuve de fusion ni une qualification. Les documents inchangés restent accessibles dans chaque arbre.

Les liens pointent sur des SHA immuables. Les commits et les preuves restent dans leurs branches ; ne pas copier un document expérimental dans une référence normative sans revue.

## [PR #391](https://github.com/bcharthur/bouchaud-os/pull/391)

Tête : [`2cf134110c1046b9eda70a006fdbe342f913521d`](https://github.com/bcharthur/bouchaud-os/commit/2cf134110c1046b9eda70a006fdbe342f913521d). 13 commits non accessibles depuis main dans l’export ; 44 entrées de diff.

Derniers commits :

- 2cf13411 fix(p13): release stale console-core claim before suspension
- 3d55bf50 test(gpu): inject a portable device refusal before context attach
- 372058ff Encoder les pages de fenêtre en DMA et libérer les acquisitions partielles
- 927ee97f Réduire les transferts Canvas et les copies de composition
- 23a4c593 Fiabiliser la construction Vulkan à froid et publier les mesures du navigateur

Documents modifiés :

- A — [docs/ladybird/gpu-fabric-391/README.md](https://github.com/bcharthur/bouchaud-os/blob/2cf134110c1046b9eda70a006fdbe342f913521d/docs/ladybird/gpu-fabric-391/README.md)
- A — [docs/ladybird/gpu-fabric-391/descripteurs-tcg-hote.tsv](https://github.com/bcharthur/bouchaud-os/blob/2cf134110c1046b9eda70a006fdbe342f913521d/docs/ladybird/gpu-fabric-391/descripteurs-tcg-hote.tsv)
- A — [docs/ladybird/gpu-fabric-391/ladybird-html-venus.png](https://github.com/bcharthur/bouchaud-os/blob/2cf134110c1046b9eda70a006fdbe342f913521d/docs/ladybird/gpu-fabric-391/ladybird-html-venus.png)
- A — [docs/ladybird/gpu-fabric-391/lectures-wsl.tsv](https://github.com/bcharthur/bouchaud-os/blob/2cf134110c1046b9eda70a006fdbe342f913521d/docs/ladybird/gpu-fabric-391/lectures-wsl.tsv)
- A — [docs/ladybird/gpu-fabric-391/mesure-defilement.cpp](https://github.com/bcharthur/bouchaud-os/blob/2cf134110c1046b9eda70a006fdbe342f913521d/docs/ladybird/gpu-fabric-391/mesure-defilement.cpp)
- A — [docs/ladybird/gpu-fabric-391/mesure-descripteurs.rs](https://github.com/bcharthur/bouchaud-os/blob/2cf134110c1046b9eda70a006fdbe342f913521d/docs/ladybird/gpu-fabric-391/mesure-descripteurs.rs)
- A — [docs/ladybird/gpu-fabric-391/mire-venus.png](https://github.com/bcharthur/bouchaud-os/blob/2cf134110c1046b9eda70a006fdbe342f913521d/docs/ladybird/gpu-fabric-391/mire-venus.png)
- A — [docs/ladybird/gpu-fabric-391/navigation.tsv](https://github.com/bcharthur/bouchaud-os/blob/2cf134110c1046b9eda70a006fdbe342f913521d/docs/ladybird/gpu-fabric-391/navigation.tsv)
- A — [docs/ladybird/gpu-fabric-391/sonde-lectures.py](https://github.com/bcharthur/bouchaud-os/blob/2cf134110c1046b9eda70a006fdbe342f913521d/docs/ladybird/gpu-fabric-391/sonde-lectures.py)
- A — [docs/ladybird/gpu-fabric-391/temoin-depots-canvas.cpp](https://github.com/bcharthur/bouchaud-os/blob/2cf134110c1046b9eda70a006fdbe342f913521d/docs/ladybird/gpu-fabric-391/temoin-depots-canvas.cpp)
- A — [docs/ladybird/gpu-fabric-391/temoin-echec.cpp](https://github.com/bcharthur/bouchaud-os/blob/2cf134110c1046b9eda70a006fdbe342f913521d/docs/ladybird/gpu-fabric-391/temoin-echec.cpp)
- A — [docs/ladybird/gpu-fabric-391/temoin-lectures-canvas.cpp](https://github.com/bcharthur/bouchaud-os/blob/2cf134110c1046b9eda70a006fdbe342f913521d/docs/ladybird/gpu-fabric-391/temoin-lectures-canvas.cpp)
- A — [docs/ladybird/gpu-fabric-391/textures-wsl.tsv](https://github.com/bcharthur/bouchaud-os/blob/2cf134110c1046b9eda70a006fdbe342f913521d/docs/ladybird/gpu-fabric-391/textures-wsl.tsv)
- A — [docs/ladybird/gpu-fabric-391/transferts-canvas.md](https://github.com/bcharthur/bouchaud-os/blob/2cf134110c1046b9eda70a006fdbe342f913521d/docs/ladybird/gpu-fabric-391/transferts-canvas.md)
- A — [docs/ladybird/gpu-fabric-391/transferts-wsl.tsv](https://github.com/bcharthur/bouchaud-os/blob/2cf134110c1046b9eda70a006fdbe342f913521d/docs/ladybird/gpu-fabric-391/transferts-wsl.tsv)
- A — [docs/ladybird/gpu-fabric-391/verdicts-navigation.txt](https://github.com/bcharthur/bouchaud-os/blob/2cf134110c1046b9eda70a006fdbe342f913521d/docs/ladybird/gpu-fabric-391/verdicts-navigation.txt)

## [PR #390](https://github.com/bcharthur/bouchaud-os/pull/390)

Tête : [`30b2a90633c7aa4511cfae8d806eff757574a3ab`](https://github.com/bcharthur/bouchaud-os/commit/30b2a90633c7aa4511cfae8d806eff757574a3ab). 7 commits non accessibles depuis main dans l’export ; 29 entrées de diff.

Derniers commits :

- 30b2a906 nvme: réserver le parking et la cession aux contextes préemptibles
- be72f724 nvme: endormir les demandeurs DMA et qualifier la restitution tardive
- 1397ca2f storage: éprouver le fsync incertain et sa reprise à chaud
- 56bb8c1d Synchroniser le décompte des suites et lire les lignes série complètes
- a5ac0ad0 Borner la copie de fin de fichier et vérifier fsync sur des erreurs du disque

Documents modifiés :

- M — [docs/AUDIT_12_CHANTIERS.md](https://github.com/bcharthur/bouchaud-os/blob/30b2a90633c7aa4511cfae8d806eff757574a3ab/docs/AUDIT_12_CHANTIERS.md)
- A — [docs/preuves/storage-fabric-390/README.md](https://github.com/bcharthur/bouchaud-os/blob/30b2a90633c7aa4511cfae8d806eff757574a3ab/docs/preuves/storage-fabric-390/README.md)
- A — [docs/preuves/storage-fabric-390/barrieres-tcg.txt](https://github.com/bcharthur/bouchaud-os/blob/30b2a90633c7aa4511cfae8d806eff757574a3ab/docs/preuves/storage-fabric-390/barrieres-tcg.txt)
- A — [docs/preuves/storage-fabric-390/fsync-tcg.tsv](https://github.com/bcharthur/bouchaud-os/blob/30b2a90633c7aa4511cfae8d806eff757574a3ab/docs/preuves/storage-fabric-390/fsync-tcg.tsv)
- A — [docs/preuves/storage-fabric-390/nvme-cession-tcg.tsv](https://github.com/bcharthur/bouchaud-os/blob/30b2a90633c7aa4511cfae8d806eff757574a3ab/docs/preuves/storage-fabric-390/nvme-cession-tcg.tsv)
- A — [docs/preuves/storage-fabric-390/nvme-quarantaine.txt](https://github.com/bcharthur/bouchaud-os/blob/30b2a90633c7aa4511cfae8d806eff757574a3ab/docs/preuves/storage-fabric-390/nvme-quarantaine.txt)
- A — [docs/preuves/storage-fabric-390/nvme-tcg.tsv](https://github.com/bcharthur/bouchaud-os/blob/30b2a90633c7aa4511cfae8d806eff757574a3ab/docs/preuves/storage-fabric-390/nvme-tcg.tsv)

## [PR #389](https://github.com/bcharthur/bouchaud-os/pull/389)

Tête : [`348446ab61b341aafd35b5a239e9f16e0939d5d1`](https://github.com/bcharthur/bouchaud-os/commit/348446ab61b341aafd35b5a239e9f16e0939d5d1). 10 commits non accessibles depuis main dans l’export ; 11 entrées de diff.

Derniers commits :

- 348446ab Raccourcir la section critique des producteurs et grouper les sorties UART
- 7acfbc5f Console Fabric: count deferred and partial drain progress
- 02ce6e12 Mesurer les producteurs série Ladybird sur les journaux utilisateur
- ebf0e9e8 Publier les résultats console appariés et leurs limites
- e7f0b719 Valider l’arrêt sur des copies privées du BIOS et du disque

Documents modifiés :

- A — [docs/current/CONSOLE_TELEMETRIE_EXPERIMENTALE.md](https://github.com/bcharthur/bouchaud-os/blob/348446ab61b341aafd35b5a239e9f16e0939d5d1/docs/current/CONSOLE_TELEMETRIE_EXPERIMENTALE.md)

## [PR #386](https://github.com/bcharthur/bouchaud-os/pull/386)

Tête : [`38d5cb104cbc53a82a116b7d531e0f80e2d4f049`](https://github.com/bcharthur/bouchaud-os/commit/38d5cb104cbc53a82a116b7d531e0f80e2d4f049). 29 commits non accessibles depuis main dans l’export ; 61 entrées de diff.

Derniers commits :

- 38d5cb10 reliability: nommer la faute fatale du soak SMP4 sans sonde
- 9c585448 ci: lier le gate aux archives nommées et à la tentative effective
- ae8148f6 Qualifier SMP8 sur hôte natif et sécuriser la collecte E2E Ladybird
- ee311e02 Intégrer main après #387 et isoler la concurrence Nightly
- eb8ac15c Généraliser les sources Ubuntu signées aux bancs Fabric

Documents modifiés :

- M — [docs/current/CI_AND_PROOFS.md](https://github.com/bcharthur/bouchaud-os/blob/38d5cb104cbc53a82a116b7d531e0f80e2d4f049/docs/current/CI_AND_PROOFS.md)
- A — [docs/current/CI_CD_FABRIC.md](https://github.com/bcharthur/bouchaud-os/blob/38d5cb104cbc53a82a116b7d531e0f80e2d4f049/docs/current/CI_CD_FABRIC.md)
- M — [docs/current/CPU_FABRIC.md](https://github.com/bcharthur/bouchaud-os/blob/38d5cb104cbc53a82a116b7d531e0f80e2d4f049/docs/current/CPU_FABRIC.md)
- M — [docs/current/E2E_LADYBIRD.md](https://github.com/bcharthur/bouchaud-os/blob/38d5cb104cbc53a82a116b7d531e0f80e2d4f049/docs/current/E2E_LADYBIRD.md)
- A — [docs/current/qualification-kvm.md](https://github.com/bcharthur/bouchaud-os/blob/38d5cb104cbc53a82a116b7d531e0f80e2d4f049/docs/current/qualification-kvm.md)

## [PR #379](https://github.com/bcharthur/bouchaud-os/pull/379)

Tête : [`9ae1954e72f045045d962f219387f31a467f74b2`](https://github.com/bcharthur/bouchaud-os/commit/9ae1954e72f045045d962f219387f31a467f74b2). 8 commits non accessibles depuis main dans l’export ; 13 entrées de diff.

Derniers commits :

- 9ae1954e Memoire : munmap rend les tables de pages devenues vides (#377)
- 2d91dbea Merge remote-tracking branch 'origin/main' into claude/bouchaud-services-fix-yabxhp
- 9595421c Demontage memoire : sonde d'INVARIANTS munmap/brk (et son temoin mutant)
- 7889ca03 Console : l'attente de vidange est bornee SANS PROGRES, plus en absolu
- 583488ca run_munmap_probe.sh : pas de lecteur tronquant sous pipefail

Documents modifiés :

- Aucun document modifié dans le diff exporté ; consulter les commits et le code de la PR.

## [PR #375](https://github.com/bcharthur/bouchaud-os/pull/375)

Tête : [`7d982ab2f0e0903c896ba3cb3e3b5607771f548f`](https://github.com/bcharthur/bouchaud-os/commit/7d982ab2f0e0903c896ba3cb3e3b5607771f548f). 8 commits non accessibles depuis main dans l’export ; 11 entrées de diff.

Derniers commits :

- 7d982ab2 Merge remote-tracking branch 'origin/main' into claude/bouchaud-services-fix-yabxhp
- 2d91dbea Merge remote-tracking branch 'origin/main' into claude/bouchaud-services-fix-yabxhp
- 9595421c Demontage memoire : sonde d'INVARIANTS munmap/brk (et son temoin mutant)
- 7889ca03 Console : l'attente de vidange est bornee SANS PROGRES, plus en absolu
- 583488ca run_munmap_probe.sh : pas de lecteur tronquant sous pipefail

Documents modifiés :

- Aucun document modifié dans le diff exporté ; consulter les commits et le code de la PR.

## [PR #369](https://github.com/bcharthur/bouchaud-os/pull/369)

Tête : [`27c75985b068f15907a441503e15bb372f36ad3d`](https://github.com/bcharthur/bouchaud-os/commit/27c75985b068f15907a441503e15bb372f36ad3d). 18 commits non accessibles depuis main dans l’export ; 17 entrées de diff.

Derniers commits :

- 27c75985 Register the test finalizer and assert post-GC callback ordering
- cd3e9387 Add a pinned LibGC post-collection lifetime test
- c13af6e3 Gate Windows Ladybird download on the canonical artifact producer
- 97461151 Keep Performance out of strict WHPX A/B runs
- fa84136b Qualify parser lifetime fix from #365

Documents modifiés :

- A — [docs/current/WHPX_P0_VALIDATION.md](https://github.com/bcharthur/bouchaud-os/blob/27c75985b068f15907a441503e15bb372f36ad3d/docs/current/WHPX_P0_VALIDATION.md)

## [PR #366](https://github.com/bcharthur/bouchaud-os/pull/366)

Tête : [`218a556c733d412b30fc11c9ad0384e824edecf3`](https://github.com/bcharthur/bouchaud-os/commit/218a556c733d412b30fc11c9ad0384e824edecf3). 11 commits non accessibles depuis main dans l’export ; 16 entrées de diff.

Derniers commits :

- 218a556c Keep shared-file eviction outside descriptor table locks
- 32a113cd Merge branch 'main' into codex/p0-whpx-ladybird-20261122
- 71e27b70 Run paired WHPX BrowserHost trials with explicit scroll markers
- e1a92216 Keep the WHPX launcher comment ASCII for PowerShell 5.1
- f6458494 Pin the exact main boot image in both WHPX rendering arms

Documents modifiés :

- A — [docs/current/WHPX_P0_VALIDATION.md](https://github.com/bcharthur/bouchaud-os/blob/218a556c733d412b30fc11c9ad0384e824edecf3/docs/current/WHPX_P0_VALIDATION.md)

## [PR #365](https://github.com/bcharthur/bouchaud-os/pull/365)

Tête : [`c43d00cf95f904e01eee83ec3f9d23e9e00c780f`](https://github.com/bcharthur/bouchaud-os/commit/c43d00cf95f904e01eee83ec3f9d23e9e00c780f). 2 commits non accessibles depuis main dans l’export ; 3 entrées de diff.

Derniers commits :

- c43d00cf Require the parser GC preparation in the audited Ladybird build chain
- c8adea69 Defer Ladybird parser wakeups requested during garbage collection

Documents modifiés :

- Aucun document modifié dans le diff exporté ; consulter les commits et le code de la PR.

## [PR #363](https://github.com/bcharthur/bouchaud-os/pull/363)

Tête : [`d6ff2d1b4a400d66378fb1a5a9a0d8b2023e336a`](https://github.com/bcharthur/bouchaud-os/commit/d6ff2d1b4a400d66378fb1a5a9a0d8b2023e336a). 8 commits non accessibles depuis main dans l’export ; 5 entrées de diff.

Derniers commits :

- d6ff2d1b Merge remote-tracking branch 'origin/main' into codex/rapport-gel-detenteur-20261121
- 901f4498 Classify QEMU stalls using the final consecutive register samples
- 6dbc07fc Observe fixture image loads before assigning their source
- c5dfbb43 Merge remote-tracking branch 'origin/main' into codex/rapport-gel-detenteur-20261121
- 8598771d Do not publish a kernel desktop claim against a reserved screen

Documents modifiés :

- Aucun document modifié dans le diff exporté ; consulter les commits et le code de la PR.

## [PR #361](https://github.com/bcharthur/bouchaud-os/pull/361)

Tête : [`dac3981b8b3e112364d1bedc5cf36b068f7339f6`](https://github.com/bcharthur/bouchaud-os/commit/dac3981b8b3e112364d1bedc5cf36b068f7339f6). 12 commits non accessibles depuis main dans l’export ; 5 entrées de diff.

Derniers commits :

- dac3981b Merge remote-tracking branch 'origin/main' into codex/skia-vulkan-device-20261121
- 3b5efb77 Alternate full and partial Vulkan readbacks on identical inputs
- c1f29846 Trace complete Ladybird Vulkan readbacks on demand
- 2d157c1e Require the exact Venus renderer name in the guest
- fcbcd1a4 Select and verify the host Vulkan renderer in the Ladybird smoke

Documents modifiés :

- M — [docs/current/P10_GPU_RING3.md](https://github.com/bcharthur/bouchaud-os/blob/dac3981b8b3e112364d1bedc5cf36b068f7339f6/docs/current/P10_GPU_RING3.md)

## [PR #357](https://github.com/bcharthur/bouchaud-os/pull/357)

Tête : [`81f4e81a437c1c80a1aa5bee8e7cf533cfabe73e`](https://github.com/bcharthur/bouchaud-os/commit/81f4e81a437c1c80a1aa5bee8e7cf533cfabe73e). 5 commits non accessibles depuis main dans l’export ; 11 entrées de diff.

Derniers commits :

- 81f4e81a Merge remote-tracking branch 'origin/main' into codex/ladybird-whpx-correctifs
- 2eccb6c9 Lire les trames WHPX ligne par ligne
- 77aa1d89 Préparer des paires WHPX séparées pour profil RIP et réveils IPC
- 537fb0de Mémoriser une initialisation EGL CPU indisponible dans le Compositor
- c0cefc6b Distinguer un arrêt volontaire du courtier Ladybird d’un crash

Documents modifiés :

- Aucun document modifié dans le diff exporté ; consulter les commits et le code de la PR.

## [PR #354](https://github.com/bcharthur/bouchaud-os/pull/354)

Tête : [`ba3db64724f1d90737b2a4b11ddd58acfa5ac1d7`](https://github.com/bcharthur/bouchaud-os/commit/ba3db64724f1d90737b2a4b11ddd58acfa5ac1d7). 7 commits non accessibles depuis main dans l’export ; 10 entrées de diff.

Derniers commits :

- ba3db647 Merge remote-tracking branch 'origin/main' into HEAD
- 54cc0227 Correlate QEMU lock reports with the sampled holder
- 81bb0a6f Merge remote-tracking branch 'origin/main' into HEAD
- ecc72f55 Sonde TCP : publier chaque verdict dans une seule écriture
- e6206e1b Merge remote-tracking branch 'origin/main' into HEAD

Documents modifiés :

- Aucun document modifié dans le diff exporté ; consulter les commits et le code de la PR.

## [PR #345](https://github.com/bcharthur/bouchaud-os/pull/345)

Tête : [`6a214d093593fe19f0b2ad027e65ad380f6c4dae`](https://github.com/bcharthur/bouchaud-os/commit/6a214d093593fe19f0b2ad027e65ad380f6c4dae). 8 commits non accessibles depuis main dans l’export ; 20 entrées de diff.

Derniers commits :

- 6a214d09 Perf : documenter les deux sessions WHPX et le banc persistance
- f20f06b1 Ladybird : correler les traces et repeter les essais WHPX
- 14aca8a3 Persistance : reutiliser les contenus confirmes par demi-zone
- 7849961a Perf : consigner les mesures A/B sous TCG et leurs limites
- 8b420265 Memoire : publier les pages allouees sans second parcours des tables

Documents modifiés :

- A — [docs/current/LADYBIRD_P0_TCG.md](https://github.com/bcharthur/bouchaud-os/blob/6a214d093593fe19f0b2ad027e65ad380f6c4dae/docs/current/LADYBIRD_P0_TCG.md)
- A — [docs/current/LADYBIRD_P0_WHPX.md](https://github.com/bcharthur/bouchaud-os/blob/6a214d093593fe19f0b2ad027e65ad380f6c4dae/docs/current/LADYBIRD_P0_WHPX.md)
- A — [docs/current/ladybird-p0-tcg-results.json](https://github.com/bcharthur/bouchaud-os/blob/6a214d093593fe19f0b2ad027e65ad380f6c4dae/docs/current/ladybird-p0-tcg-results.json)

## [PR #341](https://github.com/bcharthur/bouchaud-os/pull/341)

Tête : [`9b4b9b4fecade3b6b7a5f0c19b9abcee6330a742`](https://github.com/bcharthur/bouchaud-os/commit/9b4b9b4fecade3b6b7a5f0c19b9abcee6330a742). 5 commits non accessibles depuis main dans l’export ; 24 entrées de diff.

Derniers commits :

- 9b4b9b4f Fusionne main dans la branche JIT (#341) : garde les etapes CI reveil cible et JIT
- 9b013a04 Merge branch 'main' into claude/vibrant-cerf-erkko5
- e2b9131e Merge branch 'main' into claude/vibrant-cerf-erkko5
- 2579e8fd Revue #341 : JIT accorde avec JIT_RWX, getrusage sans recul, conversion flock
- 02af045a Java : exception W^X bornee (JIT_RWX) et appels systeme de HotSpot

Documents modifiés :

- M — [docs/AUDIT_12_CHANTIERS.md](https://github.com/bcharthur/bouchaud-os/blob/9b4b9b4fecade3b6b7a5f0c19b9abcee6330a742/docs/AUDIT_12_CHANTIERS.md)
