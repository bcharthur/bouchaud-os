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

RAMFS, backing fichier et /persist transactionnel ne sont pas un VFS disque généraliste. Les demi-zones, superblocs, checksums et barrières sont décrits dans [STOCKAGE_S1.md](STOCKAGE_S1.md) et [UPDATE_RECOVERY.md](UPDATE_RECOVERY.md). Conserver les barrières de durabilité et la restitution unique des commandes DMA.

Le réseau existant n’est pas un Network Fabric qualifié. Les chemins e1000 et RTL8168, la gestion de buffers, TCP, sockets et TLS doivent conserver des preuves séparées.

## Durabilité : contrat réellement observable
`synchronise_snapshot` écrit la demi-zone inactive, sa table, puis le superbloc alternatif, avec une barrière avant et une après. Une barrière en échec fait échouer la transaction : rien n’est annoncé durable. La coupure de courant est jouée sous émulateur et sur clé USB en test hôte ; sur le SSD du Trigkey, `NOT_RUN`.

Sur le réseau local, le bail renouvelable, la découverte et la télémétrie vers le PC authentifié sont détaillés dans le [laboratoire](PHYSICAL_LAB.md).
