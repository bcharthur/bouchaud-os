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

RAMFS, backing fichier et /persist transactionnel ne sont pas un VFS disque généraliste. Les demi-zones, superblocs, checksums et barrières sont décrits dans [STOCKAGE_S1.md](STOCKAGE_S1.md) et [UPDATE_RECOVERY.md](UPDATE_RECOVERY.md). Le candidat #390 modifie la persistance et les attentes NVMe ; ses essais Unix/FS ne clôturent pas ses échecs Ladybird. Garder les barrières de durabilité et la restitution unique des commandes DMA ; comparer la première erreur au main avant correction. #354 et #345 proposent des travaux de persistance à comparer, sans présumer leur redondance.

Le réseau existant n’est pas un Network Fabric qualifié. Les chemins e1000 et RTL8168, la gestion de buffers, TCP, sockets et TLS doivent conserver des preuves séparées. Voir [registre des PR](PR_EVIDENCE_REGISTER.md).
