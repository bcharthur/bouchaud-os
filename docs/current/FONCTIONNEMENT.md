# Comment Bouchaud OS fonctionne, couche par couche

**17 décembre 2026, branche `fix/memfd-creux`.** Ce document est écrit pour un ingénieur qui découvre le projet. Pour chaque morceau il dit **pourquoi il existe**, **ce qui y entre** et **ce qui en sort**, avec le chemin du code. Le parcours du démarrage jusqu'à une page web est dans [ARCHITECTURE_CURRENT.md](ARCHITECTURE_CURRENT.md). Les termes sont définis dans [GLOSSARY.md](GLOSSARY.md).

## 1. Vue d'ensemble

```text
  ring 3  ┌─────────────────────────────────────────────────────────────────┐
          │ Applications : Ladybird, RustRover (Java), node/claude, DOOM,   │
          │ Notes, Tâches, Logiciels…   Services : serviced, healthd, logd, │
          │ updated, bo-ota, composited, windowd                            │
          └───────▲─────────────────────────────▲───────────────────────────┘
       syscall    │ ABI Linux (src/compat/linux) │ ABI native (src/kernel/native)
  ring 0  ┌───────┴─────────────────────────────┴───────────────────────────┐
          │ Noyau : processus, ordonnanceur, mémoire, VFS/RAMFS, pile       │
          │ réseau, compositeur Atelier, boîte noire, BRDP                  │
          ├─────────────────────────────────────────────────────────────────┤
          │ Pilotes : NVMe, ATA, xHCI/USB, HID, RTL8168, e1000, AX200,      │
          │ HDA, GOP, DCN (lecture), virtio-gpu, série 16550                │
          └───────▲─────────────────────────────────────────────────────────┘
                  │ MMIO, ports d'E/S, DMA, interruptions (MSI/APIC)
               Matériel (Trigkey : Ryzen 7 5800H, RTL8168h, AX200, NVMe)
```

Deux règles structurent le code :

- **la décision est pure, le matériel est à part.** Chaque pilote garde sa logique (calculs d'anneau, choix de registres, verdicts) dans un module sans `unsafe`, testé sur l'hôte par `tools/**/test_*.rs`. Le module matériel ne fait qu'écrire et lire les registres. Exemple : `anneau_rx.rs` (pur) et `rtl8168.rs` (matériel) ;
- **sortir du ring 0 ce qui n'a pas besoin du noyau** : les services, l'agent OTA, le navigateur et les applications tournent en ring 3.

## 2. Le réseau selon le modèle OSI

Le code de `src/net/` est rangé par couche (`src/net/mod.rs`, en-tête). Le tableau donne, pour chaque couche, ce qui entre et ce qui sort.

| Couche | Rôle | Code | Entrée | Sortie |
|---|---|---|---|---|
| **1 Physique** | Le câble et l'onde. Le PHY de la carte négocie la vitesse (10/100/1000 Mb/s) | `drivers/network/rtl8168.rs` (`relance_autonegociation`, `vitesse_mbps`), `iwx/` pour le Wi-Fi | Signal électrique ou radio | Bit « lien monté », vitesse, duplex |
| **2 Liaison** | Trames Ethernet entre deux machines du même réseau, adresses MAC | `drivers/network/{rtl8168,e1000}.rs` (anneaux DMA), `net/link/ethernet.rs`, `net/link/arp.rs`, `userland/services/wifid` (802.11, WPA2) | Trame brute de l'anneau de réception de la carte | Charge utile IPv4 ou ARP ; une trame ARP-réponse pour qui nous demande |
| **3 Réseau** | Datagrammes IPv4 de bout en bout, routage vers la passerelle | `net/internet/ipv4.rs`, `icmp.rs`, `net/stack.rs` | Paquet IPv4 | Segment TCP ou datagramme UDP vers la bonne socket ; réponse `ping` |
| **4 Transport** | Flux fiable (TCP) ou datagrammes (UDP), ports | `net/transport/tcp.rs` (`TcpConn` : retransmission, RTT), `udp.rs`, `smol_tcp.rs` (smoltcp, utilisé par BRDP) | Segment ou datagramme | Octets ordonnés et acquittés pour l'application |
| **5 Session** | Négociation et clés d'une session chiffrée | `system/tls-core/src/handshake.rs` (anneau 3) | ClientHello / ServerHello | Clés de trafic, certificat vérifié |
| **6 Présentation** | Chiffrement des enregistrements, décompression | `system/tls-core/src/record.rs` (AES-GCM, ChaCha20, anneau 3), `net/encoding/inflate.rs` | Enregistrements chiffrés, corps compressés | Texte clair, corps décompressé |
| **7 Application** | Les protocoles que voit l'utilisateur | `net/application/{dhcp,dns,http,http2,hpack,cookies}.rs` | Réponses des serveurs | Adresse IP (DHCP), noms résolus (DNS), pages (HTTP) |

### Chemin d'une trame reçue

1. La carte écrit la trame en mémoire par DMA dans un descripteur de l'anneau de réception (64 descripteurs de 2 Kio) et rend le descripteur au processeur (bit `OWN` à 0).
2. `net::draine_anneau` (`src/net/mod.rs`) prend `VERROU_RECEPTION` et appelle `e1000::receive`. Cette façade choisit le pilote présent, RTL8168 sur le Trigkey ou e1000 sous QEMU. Le pilote copie la trame et rend le descripteur à la carte.
3. `route_trame` remet la trame à son destinataire : ARP, pile IPv4 du noyau, ou pile de diagnostic BRDP (`net/diag_distant/tri.rs`). Une trame ne va qu'à un seul consommateur.
4. Pour une socket d'application, `TcpConn` range les octets ; le processus les lit par `recv`/`read`.

### Chemin d'une trame émise

1. Une application appelle `send`. `compat/linux/net.rs` traduit l'appel vers `TcpConn`, qui enregistre le segment dans sa file de retransmission **avant** de l'émettre.
2. IPv4 ajoute l'en-tête ; ARP fournit l'adresse MAC de la passerelle.
3. `e1000::send` prend le verrou `ANNEAU_TX`, puis `rtl8168::send` copie la trame dans un des 64 descripteurs d'émission et écrit `TxPoll` : la carte part chercher la trame par DMA.

### Ce qui surveille la carte (RTL8168)

| Panne | Comment elle se voit | Réaction |
|---|---|---|
| Réception silencieuse alors que le lien est monté | `RxOK` monte sans trame rendue (`demande_reparation_si_arretee`) | Réarmement de l'anneau, puis réinitialisation, avec verdict mesuré (`rx_recuperation.rs`) |
| Émission ou DMA figé | Des trames attendent depuis 250 ms sans qu'aucune parte (`moissonne_les_emissions`, `anneau::emission_bloquee`) | `remet_l_emission_en_route` : remise à zéro du MAC seul ; le lien et le bail DHCP restent |
| Demande `TxPoll` perdue | Anneau plein (`tx_anneau_plein`) | `send` repose `TxPoll` à chaque refus |

Les réglages FIFO du RTL8168h (`regle_le_8168h`) reprennent `rtl_hw_start_8168h_1` de Linux. Sans eux, la carte du Trigkey s'est figée le 17 décembre : `RxFIFOOver` en boucle, émission et réception mortes au même instant jusqu'au redémarrage.

### Sockets pour les programmes Linux

`src/compat/linux/net.rs` expose la pile sous l'ABI socket de Linux. TCP client, UDP (`sendto`/`recvfrom`, nécessaire à la résolution de noms d'une libc) et `socketpair` sont couverts. AF_UNIX et 127.0.0.1 passent par des canaux internes. Aucune écoute TCP n'est ouverte sur une interface réseau.

### BRDP, le canal de diagnostic

`net/diag_distant/` est une seconde pile TCP (smoltcp), sur une adresse dérivée de la MAC, port 2222. Elle reste utilisable quand la pile principale est en défaut. Elle reçoit des commandes JSON authentifiées et renvoie l'état du système : réseau, mémoire, processus, journal série, captures d'écran QOI, boîte noire. Elle accepte aussi des gestes souris et clavier. Le client est `tools/remote/bouchaud-lab.py`. Elle n'accepte qu'une session à la fois.

## 3. Pilotes

| Pilote | Pourquoi | Entrée | Sortie | Code |
|---|---|---|---|---|
| NVMe | Disque interne : système A/B, données, boîte noire | Demandes de blocs (LBA, nombre, tampon) | Blocs lus/écrits par DMA, files de soumission/complétion | `drivers/block/nvme.rs`, `nvme/` |
| ATA | Disques IDE sous QEMU | Idem | Idem (DMA, repli PIO) | `drivers/block/ata*.rs` |
| xHCI + USB | Clavier, souris, clés USB, Bluetooth sur le Trigkey | Événements de l'anneau xHCI ; descripteurs et rapports transmis tels quels à `/bin/usbd` | Touches et mouvements bornés, blocs de stockage, commandes HCI | `drivers/usb/xhci_active.rs`, `service.rs`, `stockage/` ; descripteurs, concentrateurs et rapports dans `userland/services/usbd` |
| PS/2 | Clavier et souris sous QEMU | Scancodes, paquets souris (IRQ 1 et 12) | Événements `Key`, déplacements | `drivers/input/` |
| RTL8168 | Ethernet du Trigkey | Trames DMA de la carte | Trames vers `net/` ; trames émises | `drivers/network/rtl8168.rs`, `anneau_rx.rs` |
| e1000 | Ethernet sous QEMU ; façade commune des deux cartes filaires | Idem | Idem | `drivers/network/e1000.rs` |
| AX200, AX201 (iwx) | Wi-Fi | Paquets du firmware, transmis tels quels à `/bin/wifid` | Commandes d'une liste fixe, trames Ethernet vers la pile | `drivers/network/iwx/` ; 802.11 et WPA2 dans `userland/services/wifid` |
| Bluetooth | Claviers, souris, enceintes | Transferts USB, transmis tels quels à `/bin/bluetoothd` | Rapports HID vers l'entrée commune, son vers le service | `drivers/bluetooth/` ; protocoles dans `userland/services/bluetoothd` |
| HDA / AC'97 | Son | Échantillons PCM de `/dev/dsp` | Son sur la sortie choisie (`hda_choix.rs`) | `drivers/audio/` |
| GOP + présentation | Écran du Trigkey : le firmware UEFI fournit un framebuffer linéaire | Rectangles du tampon arrière | Pixels dans la mémoire d'écran | `gui/framebuffer.rs`, `drivers/display/encodage_gop.rs` |
| DCN (AMD) | Lire la fréquence réelle de l'écran ; son HDMI | Registres OTG du moteur d'affichage (lecture) | Fréquence en mHz pour la cadence du compositeur | `drivers/display/dcn_cadence.rs`, `dcn_audio.rs` |
| virtio-gpu | Écran et 3D sous QEMU | Trames du compositeur, commandes VIRGL/Venus | Scanout, textures GPU | `drivers/display/virtio_gpu*.rs` |
| Série 16550 | Journal du noyau vers COM1 et la boîte noire | Lignes de journal | Octets sur le port série, anneau RAM relu par BRDP | `drivers/serial/` |

## 4. Noyau

| Sous-système | Pourquoi | Entrée | Sortie | Code |
|---|---|---|---|---|
| Entrée des appels système | Seule porte entre une application et le noyau | Instruction `syscall` (MSR `LSTAR`) | Résultat dans `rax`, ou `-errno` | `arch/x86_64/usermode.rs` (`syscall_entry`) |
| ABI native | Objets par handles typés : canaux, événements, waitsets, mémoire partagée | Appels `bo_*` | Handles, messages | `kernel/native/`, [NATIVE_ABI.md](NATIVE_ABI.md) |
| Couche Linux | Faire tourner sans modification les binaires Linux (Ladybird, Java, node) | Numéros d'appel Linux | Le même comportement que Linux pour les cas couverts | `compat/linux/` (`file.rs`, `mem.rs`, `net.rs`, `proc.rs`, `pty.rs`) |
| Processus et fils | Créer (`fork`, `clone`, `execve`), attendre, tuer | Fichier ELF, arguments | Fils ordonnançables, code de sortie | `kernel/process/` |
| Ordonnanceur | Choisir quel fil tourne sur quel cœur (16 cœurs) | Fils prêts, priorités, affinités, horloge LAPIC | Changements de contexte | `kernel/scheduler/`, [CPU_FABRIC.md](CPU_FABRIC.md) |
| Mémoire | Pages physiques, espaces d'adressage, copie sur écriture, mémoire partagée | Fautes de page, `mmap`, `brk`, `memfd` | Tables de pages, frames | `kernel/memory/` |
| Fichiers | Arbre vivant en mémoire (RAMFS), persistance sur disque | `open/read/write/fsync` | Données ; zone persistante réécrite sur `sync` et en écriture différée | `fs/` |
| Mise à jour A/B | Installer une nouvelle version sans risque, revenir en arrière si elle échoue | Image signée téléchargée par `bo-ota` | Slot candidat, essai, confirmation par `healthd` | `kernel/update/`, [UPDATE_RECOVERY.md](UPDATE_RECOVERY.md) |
| Boîte noire | Garder la trace d'un gel ou d'une panne après redémarrage | Journal série, échantillons, événements réseau | Enregistrements de 4 Kio sur une partition NVMe, relus par BRDP (`blackbox relue`, `blackbox lit`) | `kernel/debug/blackbox.rs`, `drivers/usb/blackbox_storage.rs` |
| Gardien et auditeur | Détecter un service ou un fil bloqué | Battements de cœur, compteurs | Verdicts dans le journal | `kernel/services/gardien.rs`, `kernel/debug/lab/auditeur.rs` |

### Les grands memfd (cas Ladybird)

Le compilateur WebAssembly de Ladybird réserve plusieurs centaines de Mio de `memfd` et n'en touche qu'une petite partie. Au-delà de 4 Mio, un memfd est **creux** (`fs/ramfs.rs`, `kernel/memory/shared.rs`) : seules les pages écrites existent, et la taille logique peut atteindre 1 Gio. Avant ce mécanisme, `ftruncate` refusait au-delà de 64 Mio. Ladybird restait alors dans l'interpréteur, et les captchas se figeaient plusieurs minutes.

## 5. Bureau Atelier (compositeur)

Le compositeur est un fil noyau (`gui/window_manager.rs`, fonction `boucle`). Il dort jusqu'à une entrée, un message d'un client ou la prochaine échéance. Il ne fait pas d'attente active.

| Étape | Entrée | Sortie | Code |
|---|---|---|---|
| Entrées | Rapports HID/PS2 | Position du pointeur, touches pour la fenêtre active | `gui/event.rs`, `gui/mouse.rs` |
| Dégâts | Ce qui a changé (fenêtre, horloge, curseur, fond vivant) | Liste de rectangles à repeindre (16 au plus) | `gui/degats.rs` |
| Scène | Fenêtres, barre, dock, widgets | Calques à dessiner pour un rectangle, sans ceux qui sont cachés | `gui/scene.rs` |
| Dessin | Calques | Pixels dans le tampon arrière | `gui/widgets.rs`, `gui/atelier/` |
| Présentation | Rectangles du tampon arrière | Mémoire d'écran (GOP), ou scanout virtio-gpu | `gui/framebuffer.rs` |
| Cadence | Fréquence mesurée de l'écran (`dcn_cadence`, 60 Hz sur le Trigkey) | Une trame par période d'écran au plus | `gui/cadence.rs` |

Le **fond vivant** est joué par frame-rust, un lecteur de scènes au format Wallpaper Engine (`userland/apps/frame/README.md`). Ce programme ring 3 dessine avec la carte AMD et livre une image par trame du bureau (`gui/atelier/fond_frame.rs`) ; vos scènes se posent dans `/home/atelier/Fonds`. Il démarre quand la carte sert les applications ; le bureau passe alors en fondu de son propre fond à la scène, et y revient si le programme s'arrête.

Le fond du bureau lui-même est une pile de plis d'étoffe (`gui/atelier/soie.rs`), calculée à partir d'une graine tirée à l'allumage : palette, formes et mouvements changent à chaque démarrage. Chaque pli glisse et ondule pour son compte, par déplacement vertical de sa texture. Le champ commun (`gui/atelier/fond_anime.rs`, grille de 32 points) porte la réaction à la souris : une lumière sous le pointeur. Des poussières dérivent et s'écartent du pointeur. Rien ne bouge sous la barre du haut ni sous le dock, et seules les parties visibles sont repeintes. Le fond se fige quand un menu, le centre de contrôle ou une animation de fenêtre est à l'écran. Sous hyperviseur, sans AVX2 ou à court de mémoire, c'est la même soie, immobile ou déformée d'un bloc ; de même quand le GPU peint le fond. Le journal donne la graine (`BOUCHAUD_ATELIER_FOND … graine=n`). Variables : `BO_ATELIER_FOND_ANIME=0|1`, `BO_ATELIER_FOND_GRAINE=n`.

Les applications ring 3 dessinent dans une **surface partagée**. Le compositeur la recopie dans leur fenêtre (`gui/surface.rs`, `gui/client.rs`, protocole dans [GUI_USERLAND_PROTOCOL.md](../GUI_USERLAND_PROTOCOL.md)).

## 6. Services ring 3

| Service | Pourquoi | Entrée | Sortie |
|---|---|---|---|
| `serviced` | Superviseur : démarre les services dans l'ordre de leurs dépendances, les relance avec un délai croissant, abandonne au-delà d'un budget de pannes | Mort d'un processus, battements de cœur | Démarrages, arrêts ; une ligne de journal par transition |
| `healthd` | Prouver que le système démarré est sain, ce qui confirme le slot A/B | `hello`, `ping` sur son canal de contrôle | `ready`, `pong` |
| `logd` | Journal structuré | Événements `sev= svc= pid= type=` | Anneau borné, lignes sur la console |
| `updated` | Installer une mise à jour sur le slot inactif | Image vérifiée | Slot candidat, demande d'essai |
| `bo-ota` | Télécharger et vérifier la mise à jour signée | Source HTTP | Image vérifiée remise à `updated` |
| `composited`, `windowd` | Parties du bureau sorties progressivement du noyau | Protocole GUI | Composition, politique de fenêtres |

Code : `userland/services/`. Chaque service ne reçoit au démarrage que les handles dont il a besoin, aux droits atténués : il n'a aucune autorité ambiante.

## 7. Où vérifier

- Tests hôte du réseau : `rustc --edition 2021 --test tools/net/test_anneau_rx.rs`.
- Tests hôte du fond vivant : `rustc --edition 2021 -O --test tools/gui/test_fond_anime.rs`.
- Gardes statiques : `python3 tools/verifie-*.py`.
- Sur le Trigkey : `bplab deployer <sha>`, puis `bouchaud-lab.py rtl8168` ou `blackbox-relue` ([PHYSICAL_LAB.md](PHYSICAL_LAB.md)).

## Programmes téléchargés

Ladybird enregistre dans `/persist/Downloads`, ou dans `/tmp` quand son profil est en mémoire (cas du Trigkey). La fenêtre **Logiciels** y montre les paquets `.apk` et les programmes, reconnus à leur contenu (`userland/apps/executables/format.h`), jamais à leur nom. Un double-clic dans l'explorateur ouvre cette fenêtre.

| Fichier | Installation | Ce qu'il faut |
|---|---|---|
| Programme Linux x86-64 (statique, musl, glibc) | copié dans `/home/atelier/Applications/NOM`, durable | bibliothèques Debian de l'image LAB complète pour la glibc |
| AppImage | copiée puis dépliée, sans FUSE | idem |
| Programme Windows | copié, lancé par Wine | Wine, que Logiciels installe seul (130 Mo la première fois) ; sans .NET |

**OpenGL et Vulkan.** Avant d'ouvrir un programme Linux, Logiciels prépare Mesa. Avec la permission Carte graphique et une carte AMD prise en charge, c'est la carte qui dessine ([PILOTE_AMD_3D.md](PILOTE_AMD_3D.md)) ; sinon, le processeur (OpenGL 4.5). Les paquets viennent de Debian et d'Alpine ; chacun est vérifié par l'empreinte de `userland/apps/bopkg/opengl.liste` ou par sa signature. Ils sont gardés dans `/home/atelier/.opengl`. Sans réseau la première fois, le programme s'ouvre quand même, sans OpenGL.

Tant qu'il reste dans Téléchargements, un programme garde le profil « non fiable » du noyau. L'installer lui donne le profil « installée » : réseau, autres programmes et JIT, mais ni périphérique ni droit système, même lancé par root. Ses réglages vont dans `/home/atelier/Applications/.maison`, conservés après désinstallation.

Limites : pas de vérification d'éditeur ni de signature pour ces programmes ; un programme en mode texte s'ouvre sans terminal.
