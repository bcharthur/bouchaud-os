# Réseau et stockage

QEMU : e1000 de référence CI.
Physique : RTL8111/8168.

Chaîne exercée : Ethernet → ARP/IP → UDP/DNS → TCP → services navigateur.

Le flush ATA après chaque write a été retiré ; les vraies barrières déclenchent
désormais `FLUSH CACHE`.

Le banc ATA écrit/relit/compare, injecte une erreur via `blkdebug` et vérifie
le fallback PIO sans corruption.

Le NVMe de la TRIGKEY est un chemin matériel distinct.

## Contrats et candidats

RAMFS, backing fichier et /persist transactionnel ne sont pas un VFS disque généraliste. Les demi-zones, superblocs, checksums et barrières sont décrits dans [STOCKAGE_S1.md](STOCKAGE_S1.md) et [UPDATE_RECOVERY.md](UPDATE_RECOVERY.md). Le candidat #397 intègre #390 et le delta de #354. Conserver les barrières de durabilité et la restitution unique des commandes DMA.

Le réseau existant n’est pas un Network Fabric qualifié. Les chemins e1000 et RTL8168, la gestion de buffers, TCP, sockets et TLS doivent conserver des preuves séparées. Voir [registre des PR](PR_EVIDENCE_REGISTER.md).

## Durabilité : contrat réellement observable
Sur main, `synchronise_snapshot` écrit la demi-zone inactive, sa table puis le superbloc alternatif ; contrôle des écritures et du checksum. Les deux appels `volume_barriere()` (avant et après le superbloc) sont exécutés mais leur booléen est ignoré ; ne pas annoncer un commit durable si la vidange n'a pas été confirmée. #397 reprend de #390 le contrôle des deux résultats et invalide le cache en cas d'échec ; ce changement n'est pas fusionné. Les preuves de coupure TCG sont historiques et ne démontrent pas la tenue électrique du NVMe physique. Cette analyse concerne `/persist`, pas une généralisation à la chaîne de boot A/B.
Sources : [`src/fs/persistance/io.rs`](https://github.com/bcharthur/bouchaud-os/blob/11c5b17ebc2d1e9ee0cf3d1851452e938bb2ea6f/src/fs/persistance/io.rs), [`src/fs/persistance/volume.rs`](https://github.com/bcharthur/bouchaud-os/blob/11c5b17ebc2d1e9ee0cf3d1851452e938bb2ea6f/src/fs/persistance/volume.rs), [candidat #390, io.rs](https://github.com/bcharthur/bouchaud-os/blob/30b2a90633c7aa4511cfae8d806eff757574a3ab/src/fs/persistance/io.rs).

Sur le LAN physique, #398 ajoute bail renouvelable, découverte et télémétrie vers le pair BRDP authentifié. La continuité après absence du PC et le résultat de la répétition KVM sont détaillés dans le [laboratoire](PHYSICAL_LAB.md).

## vibe-fs sur partition dédiée (`BOUCHAUD_VIBEFS_V1`)
Système de fichiers à blocs de vibeOS (MIT, copie sur écriture, commit par bascule atomique du superbloc, fsck), importé sans modification de code dans `third_party/vibeos/fs` ([provenance](../../third_party/vibeos/fs/PROVENANCE.md)). Adaptation : `src/fs/vibefs/` — volume borné à UNE partition GPT de type `B0DC8A5D-0002-4B0D-9E21-424F55434844` (aucune E/S hors de ses LBA), montage en écriture refusé sans vidange réelle, reformatage d'une partition non vierge seulement avec `--ecrase`, horloge murale du noyau. Commande `vibefs` (shell noyau) ; tant qu'il est monté, le volume est servi en LECTURE sous `/donnees` par la table de montages du VFS. Ne remplace ni `/persist` ni le RAMFS.

Preuves : `tools/ci/run_host_tests.sh` (suites amont, dont coupure de courant avec écritures perdues/réordonnées/déchirées, et banc `tools/fs/vibefs-hote`) ; `tools/ci/run_vibefs.sh BOOTIMAGE` (QEMU TCG, NVMe virtuel, redémarrage de QEMU, témoin de partition étrangère) → `VIBEFS_QEMU_OK`. PHYSICAL : NOT_RUN. Écriture depuis le ring 3 : non branchée (VFS en lecture seule).
