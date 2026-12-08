# Atlas stockage — choix du système de fichiers généraliste (2026-12-08)

Niveau de preuve de ce document : **lecture de code**. Aucun build ni test des projets étudiés n'a été exécuté (tout `NOT_RUN`).
Aucun accès disque physique. OpenZFS et littlefs : principes cités de mémoire, docs web non relues (ÉTUDE uniquement).

## 1. Fiches

### 1.1 RedoxFS
- **URL / dépôt** : https://gitlab.redox-os.org/redox-os/redoxfs (crate `redoxfs` 0.9.1). Clone : `os-references/redoxfs`.
- **SHA étudié** : `581378a4d6f4e2750478c1d010a65cdaca24cf03` (2026-12-03, clone superficiel, 1 commit visible).
- **Licence vérifiée** : `LICENSE` MIT (c) 2016 Jeremy Soller ; `Cargo.toml` `license-file` ; aucun en-tête SPDX/Copyright dans `src/`.
  Dépendances lourdes : aes, argon2, xts-mode, lz4_flex, seahash, zerocopy, redox_syscall, pollster, libc, trait-variant (licences crate par crate à auditer avec cargo-deny).
- **Modules clés** :
  - `src/lib.rs:13-20` constantes (BLOCK_SIZE 4096, RECORD_SIZE 128 Kio, VERSION 8, ALLOC_GC_THRESHOLD 1024).
  - `src/header.rs:10` HEADER_RING=256, `:14-40` Header (génération, tree, alloc, 64 key slots, hash seahash).
  - `src/filesystem.rs:36-111` `open` (balaye jusqu'à 65536 blocs, retient la génération max), `:239` cleanup, `:246` tx, `:269` reset_allocator (rejoue tout le journal d'allocation au montage).
  - `src/transaction.rs:93` commit, `:175-265` sync_allocator, `:268-324` sync, `:461-499` sync_block/write_block, `:676-712` sync_trees (copie du chemin jusqu'à la racine), `:1976-2006` compression lz4 des records.
  - `src/block.rs:258-260` BlockPtr {addr, hash} ; `src/allocator.rs:38` `levels: Vec<BTreeSet<u64>>` (buddy) ; `src/tree.rs:11` arbre fixe 4 niveaux × 256 ; `src/htree.rs` répertoires hachés.
  - `src/disk/mod.rs:29-57` trait `Disk` : `read_at`, `write_at`, `write_at_batched`, `size` — **aucun flush**.
  - `src/mount/fuse.rs`, `src/mount/redox/scheme.rs` : démons (FUSE Linux, scheme Redox).
- **Architecture** : CoW intégral inspiré de ZFS. Chaque bloc modifié est réécrit ailleurs et le chemin jusqu'à la racine est recopié. L'en-tête de génération N est écrit dans l'emplacement `N % 256` de l'anneau (`transaction.rs:304-316`).
  Allocation : journal AllocList chaîné par `prev`, compacté toutes les 1024 générations. Records de 128 Kio compressés en lz4 quand c'est utile. Chiffrement AES-128-XTS par bloc, clés dérivées par argon2.
- **Invariants** : le hash seahash 64 bits de chaque bloc est stocké dans le pointeur parent et vérifié à la lecture (`transaction.rs:365`), ce qui forme un arbre de Merkle non cryptographique.
  Un en-tête est valide si signature, version et hash concordent. Une libération est différée au sync_allocator de la même transaction (`transaction.rs:147,469`).
- **Défaut bloquant (durabilité)** : `sync` écrit le lot puis l'en-tête sans aucune barrière (`transaction.rs:278-316`). FUSE `flush`/`fsync` répondent `reply.ok()` sans rien faire (`fuse.rs:316,337`).
  Les blocs libérés par la génération N redeviennent allouables dès N+1. Avec un cache d'écriture volatil, une coupure peut donc laisser l'en-tête N durable alors que ses blocs sont déjà réécrits : la lecture échoue alors en EIO par hash.
  Il n'y a pas de repli sur une génération antérieure (`open` prend toujours le max).
- **no_std** : il est déclaré (`lib.rs:3`), mais des indices montrent qu'il est cassé : `disk/mod.rs:59-60` `DynDisk::DiskFile` n'est pas gardé alors que `mod file` est `cfg(std)` (`:5,16`), et `filesystem.rs:16` utilise `Vec` sans import alloc.
  `pollster` (std) est une dépendance inconditionnelle. API `async` : il faut un exécuteur. Compilation `--no-default-features` : NOT_RUN.
- **Concurrence** : `&mut FileSystem`, une transaction à la fois, démon mono-fil (`scheme.rs` : `block_on` partout).
- **Tests** : `src/tests.rs` (9 : taille stable après création/suppression, découpes htree) ; `tests/tests.rs` (10, FUSE requis).
  `fuzz/fuzz_targets/fuse_fuzz_target.rs` : opérations aléatoires via FUSE, au plus 3 remontages. **Aucun** test de coupure, aucune image corrompue, **aucun fsck**. Outils : mkfs, resize, clone, ar (`src/bin`).

### 1.2 vibe-fs (vibeOS `libs/fs`)
- **URL / dépôt** : https://github.com/DimitriFourny/vibeOS, chemin `libs/fs` (crate `vibe-fs`).
- **SHA étudié** : `95012b38d239eb24bb902412b7308bf8873d0edc` (2026-12-03, clone superficiel, 1 commit).
- **Licence vérifiée** : `LICENSE` racine MIT (c) 2026 DimitriFourny ; pas de champ `license` dans les Cargo.toml ; aucun en-tête par fichier ; **zéro dépendance** (`libs/fs/Cargo.toml`).
  Le dépôt porte un `CLAUDE.md` : auteur unique, code probablement assisté par IA, projet récent sans utilisateurs connus. La maturité réelle est faible malgré les tests.
- **Taille** : 4524 lignes dans `src/`, 2108 lignes de tests.
- **Modules clés** :
  - `src/lib.rs:1-162` spécification normative (format, modèle de coupure, cache, concurrence) ; `:164` `#![no_std]` ; `:166` `#![forbid(unsafe_code)]` ; `:262-275` trait `BlockDevice` {block_size, num_blocks, read_only, read_blocks, write_blocks, **flush**}.
  - `src/fs.rs:221` mount ; `:351` sync ; `:424-484` commit (écriture du cache → bitmap → **flush** `:460` → superbloc `seq%2` → **flush** `:478`) ; `:80,408` empoisonnement ; `:494-500` meta_bound et réserve.
  - `src/tree.rs` B+arbre CoW. `src/layout.rs:50-112` superbloc avec bits `incompat`/`ro_compat`/`compat` ; `:189-250` inode de 64 o (octets 60..64 libres).
  - `src/space.rs:1-12` bitmap en RAM et libérations différées. `src/cache.rs` LRU borné (4 Mio par défaut, `fs.rs:41`). `src/fsck.rs:63` fsck complet.
  - `src/host.rs` (feature std) : CLI `vibefs` (mkfs, fsck `:310`, ls, put, get, mv, df…).
- **Architecture** : CoW avec bascule atomique de superbloc (deux emplacements, seq pair/impair) et bitmap ping-pong en deux régions.
  Un seul B+arbre de métadonnées, clés `(ino<<4|type, off)` : inode, inline ≤ 1024 o, extents 64 bits, entrées de répertoire par hash48, orphelins.
- **Invariants** (`lib.rs:79-118`) :
  - Une écriture n'est durable qu'après un flush rendu. Un bloc de l'état committé n'est jamais réécrit. Les libérations sont différées jusqu'au commit durable.
  - Chaque nœud porte un CRC-32C, son numéro de bloc et sa génération : les écritures déchirées, mal dirigées ou périmées sont détectées.
  - Les nœuds sont validés en entier à la lecture (`Corrupt`, jamais de panique). Les boucles progressent de façon monotone, donc sans blocage possible.
  - ENOSPC est contrôlé avant toute mutation, et une réserve garantit que la suppression reste possible. Une erreur empoisonne la transaction ; le disque reste au dernier commit.
- **Limites** :
  - Pas de lien dur ni symbolique, pas d'uid/gid, pas d'atime/ctime, pas de xattr, aucune somme de contrôle des **données**, ni snapshot, ni chiffrement, ni TRIM.
  - Bitmap en RAM de 32 Kio par Gio. Un seul verrou externe (`&mut self`). `sync` = commit global (pas de fsync par fichier).
  - vibeOS l'exécute en ring 0 (`kernel/src/fs/disk.rs:1-20`, FairMutex) et **formate automatiquement** un disque vierge (`disk.rs:6-8`).
- **Tests** (2108 lignes) :
  - `tests/crash.rs:1-6,158-219` : coupure à **chaque frontière d'écriture**, 400 graines × 120 opérations. Les écritures non vidangées sont perdues, réordonnées ou déchirées par secteur de 512 o. Chaque image doit monter, passer fsck et égaler le modèle à une frontière d'opération ; un soak est `#[ignore]`.
  - `corrupt.rs` (5 : bit flips, blocs détruits, nœuds invalides à CRC valide, `fuzz_mount`, erreurs E/S → empoisonnement sans corruption). `model.rs` (4, modèle de référence aléatoire), `functional.rs` (24), `noalloc.rs`. Exécution ici : NOT_RUN.

### 1.3 Impossible OS — IXFS / VFS / AHCI / FAT32 (GPL-3.0 : ÉTUDE uniquement)
- **URL / dépôt** : https://github.com/rizonesoft/impossible-os. SHA `b7e7ea94d4cfed81870785b29c5da8d3ef7955bf`. `LICENSE` GPL-3.0, sans SPDX dans `src/kernel/fs/ixfs`. **Aucun code repris ni traduit.**
- **Modules** : `include/kernel/fs/ixfs.h` (format v2) ; `src/kernel/fs/ixfs/` (journal.c 182, cow.c 276, fsck.c 911, ops.c 1252 lignes…) ; `src/kernel/fs/vfs.c` ; `include/kernel/fs/vfs.h:92-110` (table d'ops C, offsets en `uint32_t`) ; `src/kernel/drivers/ahci/` (NCQ, hotplug).
- **Architecture** : superbloc de 512 o à CRC32C partiel. Régions fixes : bitmap, table de checksums, table d'inodes (128 o, nombre fixé au format), journal de 16 blocs (`ixfs.h:97`), refcount, 8 snapshots (`ixfs.h:105`).
  Chaque inode a 4 extents inline et un bloc de débordement. Cache de 64 blocs par volume (`ixfs_internal.h:23`), un verrou par volume.
- **État, de son propre aveu** (`docs/storage/ixfs-advanced.md`) :
  - « nothing is crash-consistent » : le journal n'est jamais rejoué (non vide ⇒ montage RO).
  - Les snapshots sont désactivés (le refcount ne suit pas l'allocation, Q94).
  - Les CRC ne couvrent que les données, et une divergence n'est qu'un avertissement.
  - Le fsck n'est testé que fonction par fonction (`test_ixfs_fsck.c`), jamais sur un volume endommagé.
- **Intérêt** : catalogue de pièges (table d'inodes fixe, journal non rejouable, snapshots sans modèle de propriété, checksum non bloquant, VFS en 32 bits).

### 1.4 Bouchaud OS (état réel)
- **Référence** : `bo-lot4`, branche `claude/lot-integration-20261208`, SHA `2d881ebd01a7b524a92dccb367b8604c2f043975` (pas `main`). Licence MIT/Apache-2.0.
- **Système de fichiers existant** :
  - RAMFS en mémoire (`src/fs/ramfs.rs`).
  - `/persist` = instantané du RAMFS sérialisé (`src/fs/persistance/*`). Deux demi-zones et deux superblocs ; table de 256 o par entrée ; CRC-32 IEEE sur la table et le superbloc (`superbloc.rs:182`) ; **contenu non checksummé**.
  - Chaque transaction réécrit tout. Limites : `ENTREES_MAX` 2048 (`persistance.rs:84`), 64 Mio par demi-zone, secteurs de 512 o seulement (`volume.rs:44-51`).
  - Barrières vérifiées dans cette branche (`io.rs:116,148`), mais ignorées sur `main` selon `NETWORK_STORAGE.md`. Écriture différée : 1,5 s de calme / 8 s au plus.
  - VFS à montages (`src/fs/vfs/mod.rs` : devfs, procfs, repli sur RAMFS). FAT32 en **écriture seule** pour l'ESP (`fat32.rs`), GPT, tar.
- **Couche bloc** (`src/drivers/api/bloc.rs`) :
  - `:123-159` `Descripteur` {taille_bloc, blocs, profondeur_file, **vidange_reelle**} et trait `PiloteBloc`.
  - `:228-256` `lit`/`ecrit`/`vidange` ; une vidange ne vaut que si elle réussit **et** que `vidange_reelle` est vrai.
- **Pilotes** :
  - ATA PIO (`block/ata_bloc.rs:62-68`, FLUSH CACHE).
  - NVMe (`block/nvme.rs:1163` : VWC → vidange_reelle, `:1244`).
  - USB BOT (`usb/xhci_active.rs:6273`, `usb/stockage/liaison.rs` : vidange sondée).
  - Fenêtre de partition `nvme0p2` (`platform/pc/installation.rs:197-211`).
  - **Pas d'AHCI.**
- **Ring 3** : ABI native 1.8 **sans handle bloc**. Précédent : le handle Update (`0x73 update_install_write`, borné à la partition cible). Services ring 3 en C (`updated`, `serviced`) et en Rust std (`userland/services/ota`).
- **Tests** : `tools/fs/test_commit_crash.rs` (17), `test_persist_meta`, `test_ecriture_differee`, `run_coupure_persistance.sh` (TCG).

## 2. Tableau comparatif

| Critère | RedoxFS | vibe-fs | IXFS (étude) | Bouchaud `/persist` |
|---|---|---|---|---|
| Copy-on-write | Oui, intégral (blocs + chemin racine) | Oui, B+arbre et extents, path-copying | Partiel (`ixfs_cow.c`, refcount incohérent) | Non : demi-zone A/B réécrite en entier |
| Journalisation | Non (CoW + anneau de 256 en-têtes) | Non (CoW + 2 superblocs) | Journal de 16 blocs jamais rejoué | Non (A/B) |
| Checksums | seahash-64 de **chaque bloc** dans le parent (Merkle) | CRC-32C sur métadonnées, bitmap, superbloc ; **pas les données** | CRC32C des données seules, divergence = avertissement | CRC-32 table + superbloc ; contenu non couvert |
| Atomicité | Transaction = 1 en-tête, mais **pas de barrière** | Commit = flush, superbloc, flush ; opération entière dans ou hors du commit | Aucune garantie (aveu) | Superbloc alterné + 2 vidanges vérifiées (branche) |
| Extents / allocation | Buddy en BTreeSet par niveau ; records de 128 Kio ; pas d'extents | Extents 64 bits ; first-fit depuis un indice ; bitmap | 4 extents inline + débordement ; bitmap | Contigu par demi-zone |
| Snapshots | Non (anneau d'en-têtes, mais blocs réutilisés) | Non | Codés puis désactivés (Q94) | Non |
| Reprise après coupure | Génération max ; pas de repli ; EIO possible sans barrière | Sans scan : superbloc valide de plus haut seq ; orphelins réclamés | RO si journal non vide | Superbloc valide de plus haute génération |
| Fragmentation | Buddy : arrondi aux puissances de 2 | Faible : appends contigus, sinon plus grande plage | Bitmap simple, 4 extents | Nulle (réécriture complète) |
| Cache | Le FS n'en a pas (`DiskCache` std, HashMap + FIFO) | LRU borné 4 Mio, sans allocation en lecture, read-ahead 128 Kio | 64 blocs par volume | Copie RAMFS complète |
| Flush / barrières | **Absents du trait `Disk`** | Exigés par le contrat `BlockDevice::flush` | Ordre d'écriture « TODO » | `bloc::vidange` honnête (`vidange_reelle`) |
| Concurrence | `&mut`, 1 transaction, démon mono-fil | `&mut`, un verrou dormant externe | Un verrou par volume | Verrou RAMFS pendant l'instantané |
| Coût mémoire | Allocateur ∝ fragmentation ; rejeu du journal au montage | Bitmap 32 Kio/Gio + cache configurable ; fsck ∝ métadonnées | Fixe (cache de 64 blocs) | ∝ contenu (≤ 64 Mio copiés) |
| Dépendances | ~15 crates (crypto, lz4, pollster, redox_syscall) | **Aucune** | C noyau | Aucune |
| std / no_std | no_std déclaré, cassé selon les indices ; API async | no_std + alloc, `forbid(unsafe)`, std optionnel | Noyau C | no_std noyau |
| Tests | 19 unitaires/FUSE | 36 + coupure à chaque écriture + corruption + modèle | Disposition et helpers fsck | 17 commits de coupure hôte + bancs TCG |
| Fuzz | Ops via FUSE | `fuzz_mount` (images) | FAT32 seul | Non |
| fsck / mkfs | mkfs, resize, clone ; **pas de fsck** | format, fsck lib + CLI hôte | mkfs hôte ; fsck non exercé | Montage = vérification CRC |
| Licence réelle | MIT (racine, aucun en-tête) | MIT (racine, aucun en-tête) | **GPL-3.0** | MIT/Apache-2.0 |
| Attributs POSIX | mode, uid, gid, 3 temps, symlinks, liens | mode u16, crtime, mtime ; ni uid/gid ni liens | Win32-like, nlink=1 | mode, uid, gid (meta.rs) |
| Extras | Chiffrement XTS, lz4 | — | — | — |
| Intégration Bouchaud | Forte : réparer no_std, ajouter flush, porter l'async, écrire un fsck | Faible : `BlockDevice` ≈ `PiloteBloc` ; ajouter uid/gid | Interdite (GPL) | — |

## 3. Recommandation

**ADAPTER vibe-fs** : bibliothèque vendorée dans `system/`, au même titre que `update-core`, et exécutée en **ring 3** par un service `fsd`. **Ne pas adopter RedoxFS** comme FS principal.

Arguments, dans l'ordre de poids :
1. **Contrat de durabilité.** Le modèle de coupure de vibe-fs (écriture durable seulement après un flush ultérieur) est celui que la couche bloc de Bouchaud expose déjà : `BlockDevice::flush` ≡ `bloc::vidange` avec `vidange_reelle`. RedoxFS n'a pas de flush (`disk/mod.rs:29-57`), et ce n'est pas un détail : la réutilisation des blocs dès N+1 le rend non sûr face à un cache volatil.
2. **Preuve existante.** vibe-fs vise exactement nos invariants : coupure à chaque écriture, déchirure par secteur, fsck après coupure. RedoxFS n'a ni test de coupure ni fsck.
3. **Maintenabilité.** 4,5 k lignes, zéro dépendance, `forbid(unsafe_code)`, spécification dans `lib.rs`. RedoxFS : 13,7 k lignes, async, ~15 crates, pilotes FUSE/Redox à jeter.
4. **Ring 3 naturel.** Une bibliothèque synchrone, sans global ni horloge (Clock fournie par l'appelant), se lie aussi bien dans un service Rust que dans un outil hôte mkfs/fsck.

**Conditions** (aucune n'est remplie aujourd'hui) :
- **C1** Rejouer la suite vibe-fs au SHA figé, sur l'hôte, crash et soak compris, avant tout usage. Niveau visé : HOST.
- **C2** Vendoring tracé : SHA d'origine, `LICENSE` MIT conservé, entrée dans `THIRD_PARTY_LICENSES`. Une seule copie, refactorée sur place, sans `-v2`.
- **C3** Extensions de format **uniquement par bits de fonctionnalité** (`layout.rs:50-112`) :
  - uid/gid/ctime : nouvel item ou inode v2, bit `incompat`.
  - Symlinks seulement si la couche Linux l'exige ; aujourd'hui `readlink` ne sert que /proc et /sys (`compat/linux/file.rs:2004`).
  - Checksum des données en option `ro_compat`, plus tard.
- **C4** Montage RW refusé si `vidange_reelle` est faux, comme le commit A/B (`UPDATE_RECOVERY.md:232`). **Jamais de formatage automatique** : la politique vibeOS est rejetée.
- **C5** `/persist` reste en place tant qu'un retour A/B vers un noyau qui ne connaît pas le nouveau FS est possible. Le nouveau FS va sur une partition **distincte** (`DATA`) ; pas de conversion en place.

**Où l'exécuter** : ring 3, `fsd` en Rust. Trois prérequis noyau, dans cet ordre :
- (a) Un handle typé `Volume` dans l'ABI native, sur le modèle du handle Update : droits LIRE, ECRIRE, VIDANGER ; borné à une partition GPT par GUID de type ; délivré par `serviced` seul ; tampons via SharedRegion ; la vidange rend un booléen honnête.
- (b) Un protocole client sur canal + SharedRegion, pour les applications natives.
- (c) Un « montage délégué » dans `src/fs/vfs` (proxy `SystemeFichiers` vers `fsd`) pour la couche POSIX/Linux. C'est la partie la plus coûteuse.

Le ring 0 n'est acceptable qu'en repli explicite et mesuré. Il est contraire à la priorité « sortir du ring 0 ».

**Plan en étapes vérifiables (images virtuelles uniquement)** :
| Étape | Contenu | Preuve attendue |
|---|---|---|
| E0 | Vendoring dans `system/` ; `cargo test` de la crate (crash, corrupt, model, functional), soak lancé en arrière-plan | HOST au SHA |
| E1 | Adaptateur hôte `BlockDevice` sur fichier image (512 et 4096 o) ; test « vidange absente ⇒ RW refusé » | HOST |
| E2 | Extensions C3 (uid/gid/ctime) + modèle et crash étendus + fsck des nouveaux items | HOST |
| E3 | `tools/fs` mkfs/fsck hôte ; `mkdisk.sh` ajoute une partition `DATA` sur l'image QEMU ; garde `tools/verifie-*.py` contre tout formatage auto | HOST + garde |
| E4 | Handle `Volume` + `fsd` ring 3 ; banc QEMU NVMe virtuel (cache=writeback) et ATA : format hôte → montage → écriture → sync → relecture après reboot | TCG puis KVM |
| E5 | Banc de coupure virtuel : serveur NBD hôte **enregistreur** (écritures + flush) sous QEMU, images de coupure reconstruites hors ligne à chaque frontière (méthode de `crash.rs`, mais avec le vrai pilote) ; + SIGKILL de QEMU et de `fsd` en charge | TCG |
| E6 | Montage délégué VFS (`/data`), applications natives puis couche Linux ; migration opt-in depuis `/persist` (copie, pas de conversion) | TCG/KVM |
| E7 | PHYSICAL : hors périmètre ; seulement sur un support explicitement autorisé par Arthur, jamais le NVMe interne du Trigkey | — |

**Risques** :
- **Maturité de vibe-fs** : auteur unique, code récent et probablement généré, aucune base installée. Mitigation : nos propres tests (C1, E2, E5), fuzz cargo-fuzz sur images, revue des invariants de `space.rs` et `fs.rs:424-484`.
- **Pas de checksum des données** : la corruption silencieuse NVMe ou USB n'est pas détectée (RedoxFS, lui, la détecte).
- **Performance** : verrou unique, `sync` global (fsync = commit global), bitmap de 32 Mio en RAM par To. Acceptable pour un bureau ; à mesurer avant tout volume de plusieurs To.
- **Nouvelle surface ABI** : le handle `Volume` (bornes de partition, droits, réutilisation de tampons partagés) exige ses propres tests de refus.
- **Mort de `fsd`** : la transaction est empoisonnée et le disque reste au dernier commit ; `serviced` relance. À prouver (T9).
- **Le format devient un contrat** : toute évolution passe par des bits de fonctionnalité, et l'ancien noyau doit ignorer la partition `DATA` (T10).
- **NVMe sans VWC connu** : `vidange_reelle` est faux ⇒ montage RO. Il faudra distinguer « pas de cache » de « inconnu » (déjà noté dans `UPDATE_RECOVERY.md:232`).

**Tests d'invariants à écrire** (côté Bouchaud, en plus de ceux de vibe-fs) :
- **T1** Coupure à chaque écriture, écritures non vidangées perdues, réordonnées ou déchirées par 512 o. Au remontage : fsck propre et état ∈ [dernier sync durable, opération en cours]. Modèle étendu uid/gid/mode.
- **T2** Échec de vidange (avant ou après le superbloc) ⇒ `sync` en erreur, rien d'annoncé comme durable, transaction empoisonnée.
- **T3** `vidange_reelle=false` ou volume RO ⇒ montage RW refusé.
- **T4** fsck : images propres = 0 erreur ; injection d'un bit flip, d'un bloc mal dirigé (numéro propre), d'une génération future ⇒ `Corrupt`, sans panique ni boucle.
- **T5** Disque plein : ENOSPC sans aucune modification ; suppression toujours possible ; tout remplir puis tout supprimer ramène au libre initial.
- **T6** Fuzz d'images (mount, fsck, parcours) avec délai max : aucune panique, aucun blocage.
- **T7** Orphelins : unlink pendant open, puis coupure ⇒ libérés au montage suivant.
- **T8** Géométries : secteurs 512 et 4096, volume minimal de 1 Mio, grand fichier creux multi-Gio.
- **T9** QEMU : SIGKILL de `fsd` en pleine opération ⇒ remontage = dernier commit, fsck propre.
- **T10** A/B : l'ancien noyau démarre avec `DATA` présente sans y écrire ; `/persist` intact.
- **T11** Garde statique : `fsd` n'accède au stockage que par le handle `Volume` ; aucun appel de format hors outil explicite.

## 4. Décisions par élément

| Élément | Source | Décision | Motif |
|---|---|---|---|
| Crate vibe-fs (fs, tree, space, cache, layout, fsck, crc) | vibe-fs `libs/fs/src` | **ADAPTER** | Base du FS DATA ; vendorée sous MIT, étendue par bits de fonctionnalité |
| Trait `BlockDevice` + modèle de coupure | vibe-fs `lib.rs:262-275,79-118` | **RÉUTILISER** | Correspond à `PiloteBloc`/`vidange` ; l'adaptateur se contente de transmettre |
| Tests crash/corrupt/model + `RecDev` | vibe-fs `tests/` | **RÉUTILISER** | Base de T1, T4, T6 ; à étendre au modèle Bouchaud |
| CLI hôte `vibefs` (mkfs/fsck) | vibe-fs `host.rs` | **ADAPTER** | Outil `tools/fs` ; pas de formatage implicite |
| Formatage auto d'un disque vierge, montage en ring 0 | vibeOS `kernel/src/fs/disk.rs` | **REJETER** | Interdit d'écriture disque ; priorité au ring 3 |
| Format et code RedoxFS | RedoxFS | **REJETER** comme FS principal | Pas de flush, no_std cassé, async + pollster, pas de fsck ni de test de coupure |
| Checksum Merkle des données dans le pointeur | RedoxFS `block.rs:258-260` | **ÉTUDE** | Modèle pour une future option `ro_compat` de checksum des extents |
| Chiffrement XTS + key slots argon2 | RedoxFS `header.rs`, `key.rs` | **ÉTUDE** | Chiffrement de volume futur ; la crypto doit passer par `system/` |
| Records lz4, htree | RedoxFS `transaction.rs:1976-2006`, `htree.rs` | **ÉTUDE** | Pas prioritaire ; vibe-fs a déjà ses répertoires hachés |
| Démon scheme (`mount/redox`) | RedoxFS + noyau Redox `src/scheme/user.rs` (SQE/CQE, `fmap`) | **ÉTUDE** | Modèle du montage délégué (E6) : file SQE/CQE, réponses avec fd, fmap |
| IXFS (journal, CoW, fsck), VFS, AHCI, FAT32 | Impossible OS | **ÉTUDE** (GPL-3.0, zéro code) | Contre-exemples : journal non rejoué, snapshots sans propriété, CRC non bloquant, offsets 32 bits |
| `/persist` A/B actuel | Bouchaud `src/fs/persistance` | **GARDER** jusqu'à E6 + fenêtre A/B | Compatibilité de rollback ; puis gel |
| Couche bloc `api::bloc` + `vidange_reelle` | Bouchaud | **RÉUTILISER** | Fournit déjà le flush honnête exigé par vibe-fs |
| FAT32 Bouchaud | Bouchaud `src/fs/fat32.rs` | **GARDER** (ESP seule) | Hors FS généraliste |
| OpenZFS (uberblocks, txg, Merkle) | Principes, CDDL | **ÉTUDE** | Licence incompatible pour inclusion ; vocabulaire de conception |
| littlefs (paires de métadonnées, RAM bornée) | Principes, BSD-3 | **REJETER** comme FS généraliste | Conçu pour la flash des microcontrôleurs, pas pour des volumes de bureau |
