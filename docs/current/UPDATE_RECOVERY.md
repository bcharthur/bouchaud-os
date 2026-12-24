# Mise à jour atomique, santé, rollback et recovery — conception et frontières

Le chargeur et les services natifs ont démarré sur le Trigkey, confirmé des candidats et exercé un retour au dernier slot sain. La qualification physique du 4 décembre porte sur `0d1be736`. Le rollback de `c7643021` est enregistré comme `REPRISE_DEMONTREE`. Les preuves cryptographiques HOST, les injections de panne QEMU et les essais physiques ont des périmètres distincts. [Rapports par SHA](TRIGKEY_CAMPAIGN.md) · [Incident de publication OTA](PHYSICAL_LAB.md)

## Architecture

```text
UEFI ─▶ BOOTX64.EFI = Bouchaud Loader (shim)            tools/reference/uefi-preboot-probe
          │ lit META (2 copies) ─ choisit_boot ─ consomme l'essai ─ ÉCRIT ─ FLUSH ─ RELIT
          │ compteur d'échecs du slot actif (bloc META 2) ─ touche R ─ RECOVERY
          │ dépose le PASSAGE (une page EfiACPIReclaimMemory, enregistrement unique)
          ▼
        partition SYS-A | SYS-B | RECOVERY  →  bootloader 0.11 → noyau (+ ramdisk du slot)
          ▼
        noyau : kernel::update = MÉCANISME (aucune politique)
          │  passage → slot réellement booté, META identifiée par GUID unique
          │  capacités Update (objet natif, jamais créé par un appel système)
          ▼
        serviced system (ring 3)  ── santé : healthd + updated + logd Running 3 s ──▶ bo_update_commit_health
          ├─ healthd            (capacité : aucune)
          ├─ updated            (INSPECT|UPDATE_INSTALL : slot INACTIF seulement)
          └─ logd               (événements structurés, file bornée)
          ▼
        bureau / Ladybird  (aucune décision de mise à jour n'en dépend)
```

La **politique** (candidat, bon, mauvais, essais, rollback, échecs répétés, commit de santé, manifeste, signature) est dans `system/update-core` (`no_std`, sans allocation, sans dépendance). Le noyau n'en porte que le mécanisme.

## Disposition disque (GPT, `disposition.rs::plan_ab` + `uefi-image-builder --disque-ab`)

| Partition | Type GUID | Contenu |
|---|---|---|
| BOUCHAUD-ESP | EFI | le shim seul (`BOOTX64.EFI`) |
| BOUCHAUD-META | `B0DC8A5D-0002-…` | 1 Mio brut : copie 0 (bloc 0), copie 1 (bloc 1), compteur d'échecs (bloc 2), plancher anti-retour (blocs 3 et 4) |
| BOUCHAUD-SYS-A / SYS-B | `…-0003-` / `…-0004-` | FAT : `BOUCHAUD-LOADER.EFI`, noyau, `boot.json`, ramdisk (userland système) |
| BOUCHAUD-RECOVERY (option) | `…-0005-` | FAT : système minimal (même format qu'un slot) |
| STATE | `…-0001-` | persistance utilisateur (`fs::persistance`) |

Partitions trouvées **par type GPT sur le disque de démarrage**, jamais par numéro.

### Taille d'un slot

SYS-A et SYS-B font 107 Mio chacun sur les disques en service ; les agrandir exige de réécrire tout le disque. Un slot est une image unique : chargeur, noyau, `boot.json` et le système complet compressé en **zstd** (`BOUCHAUD_RAMDISK_ZSTD_V1`). Une seule signature couvre le tout, donc une mise à jour reste entière ou absente.

| Système complet du 22/12/2026 (257 Mo en clair) | Compressé |
|---|---|
| gzip -9 (avant) | 97,3 Mo, 0,3 Mo de marge |
| zstd -19, fenêtre 16 Mio | 73,5 Mo, 24,1 Mo de marge |

- Le noyau lit la taille dans l'en-tête, réserve la mémoire, décompresse et exige longueur et somme de contrôle (`system/ramdisk-core`). Il accepte encore les images gzip. Sur le Trigkey (`11c500dd`) : 1,76 s, contre 2,24 s en gzip.
- La construction affiche `SLOT_MARGE … marge=… alerte=…` : `alerte=1` sous 10 Mio, refus si le contenu ne tient pas.
- Le noyau n'est qu'une fois dans le slot (`BOUCHAUD_NOYAU_DU_SLOT_V1`) : le ramdisk n'en porte que l'empreinte SHA-256. Pour installer sur un disque, le noyau est lu dans le slot démarré et refusé s'il en diffère.
- Prochaine réserve si la marge fond : `freedoom1.wad` (9 Mo), qui peut devenir un paquet hors du slot.

## Invariants

- **I1–I6** (update-core) : actif toujours Bon ; essais bornés ; jamais de boot d'un slot Vide/Mauvais ; deux copies, la plus ancienne réécrite ; aucune installation sur l'actif ni sur le slot en cours (`running_slot != update_target`).
- **Chargeur** : un candidat n'est booté que si son essai consommé est durable (écriture, flush, relecture décodée) ; sinon l'actif. Deux copies invalides → RECOVERY, ou arrêt sans partition RECOVERY ; jamais un boot deviné.
- **Disque interne d'abord** (`BOUCHAUD_DISQUE_D_ABORD_V1`). Le `BOUCHAUD-LOADER.EFI` d'un slot est une enveloppe du chargeur du noyau. Depuis un disque NVMe ou SATA, elle pose `BootNext` et la tête de `BootOrder` sur l'entrée qui vient de démarrer : une clé démarrable laissée branchée ne prend plus la place du disque au redémarrage. Elle vit dans le slot, donc une mise à jour l'apporte. Elle ne vaut qu'à partir du premier démarrage sur ce slot. Démarrer sur une clé reste possible par le menu du micrologiciel. Preuve : QEMU/OVMF, témoin compris (`tools/ci/run_disque_d_abord.py`) ; Trigkey (`aa236616918e`, 24 décembre) : redémarrage avec une clé démarrable branchée, retour sur le SSD en 20 s.
- **Passage** : le noyau lit le slot réellement booté dans le passage ; il ne le déduit pas de META.
- **Passage en mémoire standard** (`BOUCHAUD_PASSAGE_TYPE_STANDARD_V1`). La page est en `EfiACPIReclaimMemory`. Le noyau parcourt ces régions et n'accepte qu'un enregistrement valide unique, puis l'efface. Le préchargeur efface d'abord tout enregistrement périmé. Plusieurs enregistrements : aucun n'est pris, et la raison est `passage_ambigu`.
  - La première version utilisait un type mémoire de chargeur d'OS (`0x8000B0AB`). Le firmware AMI du Trigkey se fige alors dans `ExitBootServices`, constaté le 2026-12-01. OVMF, lui, l'accepte.
- **Commit de santé** : seul le candidat booté comme tel, sur l'enregistrement exact d'où il a booté, est promu ; vidange réelle exigée ; un boot RECOVERY ne confirme rien.
- **Échecs répétés** : 3 boots de l'actif sans santé → RECOVERY ; rollback = compteur à 0 ; compteur illisible = 0.

## Chaîne d'installation et frontière TOCTOU

```text
updated lit /update/manifest + .sig      (fichiers : données NON fiables)
  ↓ bo_update_install_begin(slot, octets, sig)
noyau : copie les octets (usercopy) → verifie_signe(cles_de_confiance)      SIGNATURE TRUSTED
        → session = { pid, slot, image_sha256, image_octets, essais } capturés ICI
  ↓ write(off, buf)   borné au slot cible, aligné, ≤ 1 Mio
  ↓ verify(len)       vidange réelle, puis relecture DU DISQUE par morceaux → SHA-256 courant
  ↓ finish(sha, len, essais)   doit égaler la session ; tout relu ; SHA relu = SHA signé     HASH VALID
noyau : marque_candidat(slot, sha) → META persistée (copie ancienne, vidange, relecture)
```

- **Source de vérité** : ce que le noyau a capturé à `begin` (octets signés, puis valeurs analysées), puis les octets **relus du slot**. Modifier `/update/manifest` après `begin` n'a aucun effet (le noyau a sa copie). Modifier `/update/system.img` change ce qui est écrit, donc ce qui est relu : l'empreinte relue ne correspond plus à l'empreinte signée, et `finish` refuse.
- **Session liée au pid** : un autre processus — y compris un `updated` relancé — doit refaire `begin` ; il ne reprend aucune autorité de la session précédente.
- **Sérialisation** (`BOUCHAUD_INSTALL_SERIALISE_V1`) : `begin`, `write`, `verify` et `finish` s'exécutent entièrement sous un mutex dormant, E/S comprises. Sans lui, une écriture encore en vol d'un `updated` tué pouvait atterrir après le `begin` de son successeur, au pire sur une zone déjà relue, et `finish` aurait accepté une empreinte que le disque ne porte plus. Un détenteur ne peut pas mourir en le tenant : les attentes d'E/S cèdent le processeur sans parquer, et le mutex attend en `wait_noyau`, si bien que la mort prend effet à la frontière de l'appel.
- **Battements** : `updated` répond à `serviced` avant chaque lecture, entre chaque morceau de 64 Kio, et entre chaque étape longue avant l'écriture (`BOUCHAUD_UPDATED_BATTEMENT_ETAPES_V1`) : lecture du manifeste, chaque `begin` (une vérification Ed25519 dans le noyau), auto-tests de refus. Sans ce dernier point, sous TCG, cette séquence enchaînait environ 1,4 s sans service, pour une tolérance de 4 × 250 ms. Une demande d'arrêt reçue pendant l'une de ces réponses est retenue et termine le travail. La taille vient d'une mesure (lecture paresseuse du ramdisk > 1 s pour 256 Kio sous TCG), pas d'un seuil. Le banc publie les durées de lecture, d'écriture et de relecture, ainsi que l'écart maximal entre deux services (`UPDATED_MESURE`), et échoue si un battement est manqué.

## Racine de confiance : Ed25519 (`system/update-core/src/ed25519.rs`)

### Provenance

| Élément | Origine | Différence |
|---|---|---|
| `car`, `sel`, `pack25519`, `unpack25519`, `fa/fz/fm/fs`, `inv25519`, `pow2523`, `add`, `cswap`, `pack`, `scalarmult`, `scalarbase`, `mod_l`, `reduce`, `unpackneg` | TweetNaCl 20140427 (`car25519`, `sel25519`, `pack25519`, `unpack25519`, `A/Z/M/S`, `inv25519`, `pow2523`, `add`, `cswap`, `pack`, `scalarmult`, `scalarbase`, `modL`, `reduce`, `unpackneg`) — domaine public | traduction 1-pour-1 ; l'index `(i+1)*(i<15)` de `car25519` devenu un `if` (même arithmétique : `o[0] += 38·(c−1)`) ; tableaux Rust bornés |
| constantes `D`, `D2`, `X`, `Y`, `I`, `L` | TweetNaCl | identiques |
| `neq` | `neq25519` | `!=` au lieu de `crypto_verify_32` : temps variable, voulu (entrées publiques) |
| SHA-512 | **pas** TweetNaCl : FIPS 180-4, constantes **calculées** (racines cubiques / carrées des premiers) | vérifié contre OpenSSL à chaque frontière de bloc |
| `verifie` | `crypto_sign_open`, forme détachée | hache `R‖A‖M` en flux ; **ajouts** : S < L (RFC 8032 §5.1.7) ; décodage strict de A et R (y < p, pas de zéro négatif, RFC 8032 §5.1.3) ; refus de A et R de petit ordre (règle libsodium) |

Vérification seulement (jamais de signature sur la machine) ; temps variable accepté car clé, message et signature sont publics.

### Défaut trouvé par la revue et corrigé

Avant `BOUCHAUD_ED25519_STRICT_V1`, le port se comportait **exactement comme OpenSSL 3** : il acceptait une clé de petit ordre (identité comprise), avec laquelle `R = [r]B, S = r` vérifie **n'importe quel message**, ainsi que les encodages non canoniques de clé (`y = 1 + p`, zéro négatif). L'attaquant ne choisit pas la clé de confiance, donc ce n'était pas exploitable avec une vraie clé. Mais une clé mal configurée (`0100…00`) aurait fait confiance à tout. Le correctif n'ajoute que des refus ; les équations sont inchangées.

### Preuves (HOST)

- `tools/update/test_signature.rs` (CI Fast) : vecteurs RFC 8032 §7.1 ; SHA-512 contre OpenSSL ; signatures OpenSSL acceptées et 768 inversions de bits refusées par message ; S + L ; clé et R pathologiques ; manifeste canonique et entrées hostiles.
- `tools/update/ed25519_adversarial.py --strict` (CI Fast) : 332 cas construits avec l'arithmétique de référence RFC 8032 §6, comparés à **OpenSSL** et **libsodium** :
  - les 8 points de torsion, en clé et en R ;
  - S ∈ {0, L, > L, 2²⁵⁶−1} ;
  - encodages limites de y et points hors courbe ;
  - contrefaçon universelle sur clé de petit ordre ;
  - signature du **détenteur de la clé** avec nonce r = 0 (R = identité, S = k·a), où l'équation sans cofacteur est vraie ;
  - 64 signatures aléatoires et leurs altérations.

  Résultat : Bouchaud = libsodium sur les 332 cas. Bouchaud ≠ OpenSSL sur 16 cas, tous des entrées de petit ordre ou non canoniques qu'OpenSSL accepte. Le script échoue si une référence manque.
- Contrôles de débordement actifs (comme le profil `dev` du noyau) : corpus entier + 20 000 entrées arbitraires, aucune panique.
- Preuve par mutation (chaque refus retiré séparément) :
  - refus de clé de petit ordre : 5 divergences, et le test hôte échoue ;
  - [8]P calculé en deux doublements au lieu de trois : 2 divergences ;
  - refus de R de petit ordre : 2 divergences, grâce aux cas r = 0, ajoutés après qu'une première mutation était passée inaperçue ;
  - refus du zéro négatif : **mutation équivalente**. Les seuls points d'abscisse nulle sont l'identité et le point d'ordre 2, déjà refusés comme petit ordre. Ce refus est une défense en profondeur ; aucun test ne peut le distinguer.

### Coût dans le noyau

La vérification s'exécute dans l'appel système `begin`, pendant que `serviced` attend le battement de `updated` (contrat v3 : 4 battements manqués de 250 ms, soit environ 1 s, puis mort).

La première version stricte calculait [8]P avec l'échelle complète de 256 bits, plus deux inversions. La vérification en devenait environ 2× plus lente sur l’hôte. Sous TCG, cela a suffi pour que `serviced` tue `updated` pendant ses auto-tests de refus : `heartbeat_missed`, trouvé par le scénario `mise-a-jour-morts`.

`BOUCHAUD_ED25519_PETIT_ORDRE_V2` calcule [8]P en trois doublements et teste l'identité en coordonnées projectives (X = 0, Y = Z), sans inversion. Coût mesuré sur l'hôte, `-C opt-level=2`, 200 vérifications du vecteur RFC 1 :

| Version | µs par vérification |
|---|---:|
| `21fca026` (non stricte) | 1465 |
| stricte v1 | 2868 |
| stricte v2 | 1539 |

Le seuil de battement n'a pas été touché.

### Décision : `KEEP_INTERNAL_IMPLEMENTATION`

`ed25519-dalek` (avec `curve25519-dalek`, `sha2`, `digest`, `signature`, `subtle`, `zeroize`) est `no_std`, maintenu et largement audité. Son intégration casserait pourtant trois contraintes actuelles :
- `update-core` est compilé tel quel par le shim UEFI, par le noyau en `build-std`, et par les tests hôte en `rustc --test #[path]`, sans cargo ;
- elle ajouterait sept crates à la base de confiance du chargeur et du noyau ;
- il faudrait vendre les dépendances pour une construction reproductible.

Pour une vérification seule, sur entrées publiques, le port de 250 lignes est plus petit et intégralement relu. Il est adossé à une suite adverse contre deux implémentations reconnues, exécutée à chaque modification. **À réévaluer** si la machine doit un jour signer, ou si une exigence de temps constant apparaît.

## Clés de confiance

| Clé | État | Comment |
|---|---|---|
| Production | **NOT_CONFIGURED** — toute installation est refusée (`aucune_cle_de_confiance`) | à créer hors dépôt sur décision humaine (hors ligne / HSM, rotation, sauvegarde, révocation) ; seule la moitié publique entre dans `cles_de_confiance` |
| Développement | banc seulement | exige **à la fois** la feature `banc-cle-dev` et `BOUCHAUD_CLE_VERSION_DEV`. La variable seule fait **échouer la construction** (`BOUCHAUD_CLE_DEV_GARDE_V1`). `tools/verifie-cle-dev.py` vérifie que ni la release, ni l'image Trigkey, ni `default` ne la posent, et qu'aucune clé privée n'est commitée. La clé du banc naît et meurt dans un répertoire temporaire. Le noyau imprime au boot `BOUCHAUD_UPDATE_CLES confiance= production= developpement=`. |

Le scénario QEMU `sans-cle` prouve une image normale : `confiance=0`, `begin` refusé même pour un manifeste correctement signé, B reste vide, la clé publique du banc est absente de l'ELF noyau et aucune clé privée n'apparaît dans les sorties du banc.

## Authenticité ≠ anti-rollback

Le manifeste signé prouve **qui** a publié une image, pas **qu'elle est plus récente** que celle installée.

**`ANTI_ROLLBACK_POLICY = IMPLEMENTED (HOST + QEMU TCG)`** — `BOUCHAUD_ANTI_RETOUR_V1`. La campagne physique de santé ne teste pas tous les refus de downgrade.

### Manifeste v2

Sept lignes canoniques :

```text
bouchaud-manifeste-v2
version=…
sequence=<u64 > 0>
materiel=<[a-z0-9_-]{1,32}>
image_sha256=…
image_octets=…
essais=…
```

- `sequence` est le numéro de release **monotone**, couvert par la signature.
- `materiel` est la famille matérielle. Le noyau accepte `x86_64-uefi` (`kernel::update::MATERIEL`) ; une autre famille est refusée avec `materiel_incompatible`.
- Un manifeste v1 reste lu, avec la séquence 0. Il n'est accepté **que tant qu'aucun plancher n'existe**.

### Plancher : META blocs 3 et 4

Le plancher est stocké dans `system/update-core/src/anti_retour.rs` :
- deux copies, avec séquence et CRC ;
- **à côté** de l'enregistrement A/B (blocs 0 et 1), dont le format n'a pas changé.

La raison : le chargeur UEFI de l'ESP lit le format A/B, et une mise à jour réécrit les slots, jamais l'ESP. Le chargeur ignore ces deux blocs.

Lecture :

| Contenu des blocs 3 et 4 | Interprétation |
|---|---|
| tout à zéro | installation neuve, plancher 0 |
| au moins une copie valide | la plus récente des copies valides |
| sinon | **illisible**, et toute installation est refusée (`anti_retour_illisible`) — jamais une remise à 0 silencieuse |

Politique :
- `begin` refuse une release dont la séquence est inférieure au plancher (`version_retrograde`). Il refuse aussi une v1 dès qu'un plancher existe (`manifeste_sans_sequence`). Réinstaller la même release reste permis, pour une réparation.
- `finish` **revérifie** le plancher : un commit de santé a pu l'élever depuis `begin` (revue #305). Puis il enregistre la release du slot cible **avant** de le marquer candidat.
- Le commit de santé prend le **même verrou** (`SERIALISE`) que `begin`, `write`, `verify` et `finish`, pour toute la lecture-modification-écriture de META. Un `finish` en vol ne peut donc pas réécrire un registre lu avant que le plancher monte.
- Le **commit de santé** élève le plancher à la release du slot qui tourne. Il ne le fait jamais descendre et il est idempotent : une coupure entre le commit A/B et l'écriture du plancher est réparée au prochain démarrage confirmé.
- Le **rollback local** (A/B ou `rollback --confirme`) n'est pas affecté.
- Une **image complète neuve** (clé) porte le même système dans A et B, tous deux déclarés Bons : le retour est possible avant toute mise à jour. Une **installation interne neuve** n'écrit que A ; son seul secours est la recovery, jusqu'à la première mise à jour.

### Preuves

**HOST** — `tools/update/test_anti_retour.rs`, 12 tests :
- aller-retour du format et refus de chaque octet altéré ;
- lectures neuf, valide et illisible ;
- copie la plus récente ;
- coupure à chaque octet de l'écriture ;
- politique ;
- plancher qui ne descend jamais ;
- réparation après coupure ;
- un plancher monté entre `begin` et `finish` fait refuser `finish` ;
- manifeste v2 canonique et 13 formes non canoniques.

**QEMU TCG** — `run_ab_rollback.sh mise-a-jour` :
- **Données initiales** : le plancher 1000 est posé dans META par un encodeur Python **indépendant** (`tools/update/pose_anti_retour.py`).
- **Au démarrage 1**, `updated` présente deux manifestes **correctement signés** :
  - la release 999, refusée avec `version_retrograde` ;
  - une release pour `arm64-uefi`, refusée avec `materiel_incompatible`.

  Il installe ensuite la release 1001.
- **Au démarrage 2**, le commit de santé de B porte le plancher à 1001. Le banc exige cette ligne et refuse tout plancher sous 1000.
- `mise-a-jour-morts`, `sans-cle` et `sante` restent verts.

### Reste à faire

- **Révocation** d'une release précise, au-delà du plancher monotone.
- **Rotation et révocation de clés.**
- Le plancher initial d'une installation physique doit être posé par l'installateur.

Contrainte pour le futur mécanisme : distinguer

- le **rollback local** (candidat B mauvais → retour à A ; `rollback --confirme` en recovery vers la version précédente Bonne), qui doit rester possible sans réseau ni signature nouvelle ;
- le **downgrade hostile** (un attaquant fournit une ancienne release signée → installée), qui doit être refusé : numéro de version monotone signé dans le manifeste, plancher persisté et avancé seulement après un commit de santé, révocation de versions vulnérables.

## Recovery : frontière gelée

`kernel::update::recovery` est un **mécanisme minimal de secours** dans le noyau : lecture seule par défaut (`etat`, `manifestes`, `verifie A|B`, `boite-noire`, `panique`, `redemarre`, `arrete`), deux écritures nommées avec `--confirme` (`rollback`, `remet-compteur`). Il ne doit pas devenir un second système dans le noyau. Toute fonctionnalité plus riche (réseau, réinstallation, diagnostic) ira dans un environnement de recovery **ring 3**.

## Boîte noire par boot

`BOUCHAUD_BOOT_RECORD boot_id system_slot system_version boot_reason candidate_attempts_left previous_boot_result meta_sequence`, imprimé dès que le stockage est prêt. `previous_boot_result` ne dit que ce que les enregistrements prouvent. `logd` estampille chaque événement avec ce `boot_id`.

## Limites connues

- L’image A/B du laboratoire embarque les services natifs. La preuve LAB ne qualifie pas les clés ni la distribution de production.
- Le commit exige un volume à vidange réelle : un NVMe sans cache volatil (VWC=0) est refusé (sûr ; à assouplir en distinguant « pas de cache » de « inconnu »).
- `verifie` (recovery) mesure le volume FAT (taille du BPB).
- META et slots : prouvés sous QEMU NVMe seulement.
