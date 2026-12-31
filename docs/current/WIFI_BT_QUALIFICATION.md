# Wi-Fi AX200 et Bluetooth — état, preuves, qualification physique

Branche `claude/beta-next-20261210`. Niveaux : **implémenté → compilé → HOST (simulation) → PHYSICAL**. Chaque section dit son niveau.

## 2026-12-23 : rejoindre un réseau et connecter un appareil depuis les Réglages

La page Wi-Fi cherche, rejoint (mot de passe ou réseau ouvert) et oublie un réseau ; la page Bluetooth connecte et quitte un appareil HID ; la page Son coupe le son. La demande passe par le genre 9 du protocole graphique, accepté du seul `/bin/visuels-reglages` au premier plan ; ni le nom du réseau ni le mot de passe n'est journalisé, et seule la clé dérivée est gardée, une fois la connexion réussie. Un réseau retenu comme protégé n'est jamais rejoint s'il se présente ouvert.

| Étape | Niveau |
|---|---|
| Mémoire du réseau (protégé, ouvert, fichier abîmé), annonces Bluetooth | HOST `PASS` |
| Dessin des pages | HOST `PASS` (`visuels-reglages --image`) |
| Recherche Wi-Fi et Bluetooth depuis la page, sur la carte (`78f9136c`) | PHYSICAL `PASS` |
| Mot de passe faux : message clair en moins de 22 s, aucune trace du mot de passe dans le journal (`78f9136c`) | PHYSICAL `PASS` |
| Rejoindre avec le bon mot de passe, oublier, retrouver après redémarrage | `NOT_RUN` : le labo n'a pas le mot de passe |
| Appairage et frappes d'un appareil Bluetooth | `NOT_RUN` : aucun périphérique à nous disponible |

## 2026-12-10 (nuit) : Internet et Navigateur par le Wi-Fi (PHYSICAL, `302b324c`)

| Étape | Résultat |
|---|---|
| Mise à jour OTA A/B `456eade7` (slot A) → `302b324c` (slot B), nouvel identifiant de démarrage, santé confirmée | PHYSICAL `PASS` |
| Connexion WPA2, 5 GHz | PHYSICAL `PASS` |
| Coupure provoquée (`wifi-coupe`), reconnexion automatique | PHYSICAL `PASS` (moins de 10 s) |
| Internet par la radio : ARP, DNS (9 ms), TCP 80/443, TLS certificat vérifié, HTTP 200 | PHYSICAL `PASS` |
| Navigateur charge Wikipédia en HTTPS par la radio (trames radio 30 → 1424 émises, 42 → 1489 reçues), pilotage resté sur Ethernet | PHYSICAL `PASS` |
| Redémarrage piloté, retour en 40 s | PHYSICAL `PASS` |
| Reconnexion après redémarrage | `NOT_RUN` : un démarrage sur clé USB n'a pas de partition d'état montée ; la persistance n'existe que sur un système installé |
| Appairage Bluetooth, HID | `NOT_RUN` : aucun périphérique à nous disponible |

## 2026-12-10 (soir) : Wi-Fi et Bluetooth scannent sur le Trigkey (PHYSICAL)

Image LAB flashée une fois (`a40672d6`), puis trois mises à jour OTA A/B par la box, toutes `CANDIDAT_SAIN` / `QUALIFIE_PHYSIQUE`, jusqu'à `9fc16259`. Relevés par `bplab radio tout` :

| Étape | Résultat à `9fc16259` |
|---|---|
| Démarrage automatique des deux radios | PHYSICAL `PASS` |
| Wi-Fi : firmware prêt (10 commandes, 10 réponses) | PHYSICAL `PASS` |
| Wi-Fi : scan, 2,4 et 5 GHz | PHYSICAL `PASS` (5 réseaux) |
| Wi-Fi : connexion, trafic | `NOT_RUN` (pas de `wifi.json`) |
| Bluetooth : amorce de l'AX200 | PHYSICAL `PASS` |
| Bluetooth : scan LE | PHYSICAL `PASS` (8 périphériques) |
| Bluetooth : appairage, HID | `NOT_RUN` |

Causes corrigées en chemin : `DQA_ENABLE` envoyé à un firmware qui ne l'annonce pas (`b081e299`) ; balises 5 GHz au canal 0 (`24b7b251`) ; une clé Bluetooth TP-Link `2357:0604` pilotée à la place de l'AX200, et événement LE Meta masqué après `HCI Reset` (`9fc16259`).

## 2026-12-10 : Trigkey, Wi-Fi jusqu'à ALIVE (PHYSICAL), configuration en échec

`wifi demarre` sur la machine : `etape=Alive hw_rev=0x340 firmware=77.249.0 … ECHEC=configuration non acceptee (delai)`.
**PHYSICAL** : détection PCI, BAR0, réveil, chargement du firmware, ALIVE. Bluetooth : pas encore tenté (`NOT_RUN`).

Cause : `INIT_COMPLETE_NOTIF` est la notification `0x0004`, le moteur attendait `0x0204`. Corrigé à `b5e3e49e`
(HOST + boot QEMU ; PHYSICAL `NOT_RUN`), avec la séquence d'`iwx_init_hw` (sans `PHY_CONFIGURATION` sur AX200).
`wifi etat` y donne le build, la commande attendue (groupe, code, version, séquence), les files, les registres
et les derniers paquets reçus.

## 2026-12-10 : premier démarrage physique (4546b485), ni Wi-Fi ni Bluetooth

Causes trouvées par lecture comparée (OpenBSD `iwx`, protocole `btintel`), corrigées à `3110ebd4` (HOST + boot QEMU ; PHYSICAL `NOT_RUN`) :

- rien ne démarrait les radios hors des commandes du terminal → fil noyau `radios` au boot ;
- Wi-Fi : l'AX200 restait en MSI-X, `ALIVE` n'apparaissait pas dans `CSR_INT` → bascule MSI (`UREG_CHICK`) ;
- Bluetooth : version lue en TLV (l'AX200 répond au format d'origine), firmware envoyé par le contrôle au lieu du bulk OUT sans accusés, attente d'une réénumération au lieu des événements `0xFF/06` et `0xFF/02`.

Le profil production n'a ni BRDP ni télémétrie : le diagnostic se lit à l'écran (`wifi etat`, `bluetooth etat`, centre de contrôle).

## Ce qui existe

| Brique | Fichier | Niveau |
|---|---|---|
| Analyse du firmware iwlwifi (TLV), adaptée d'OpenBSD `iwx` (ISC) | `src/drivers/network/iwx/fw.rs` | HOST sur le **vrai** `iwlwifi-cc-a0-77.ucode` ; lecture VFS + analyse **dans le noyau sous QEMU** |
| Constantes registres/TLV générées depuis `if_iwxreg.h` | `regs.rs` (`tools/iwx/genere_constantes.py`) | généré, pas recopié |
| Réveil de la carte, verrou NIC, périph, mémoire, lancement du firmware | `hw.rs` | HOST contre un NIC **simulé** (poignées de main + défaillances) |
| Context info (structure lue par le matériel, 1792 octets) | `ctxt.rs` | HOST (taille et décalages vérifiés) |
| Liaison noyau : PCI, MMIO, DMA, VFS, jusqu'à **ALIVE**, journal d'étapes | `pilote.rs`, commande `wifi` | compilé ; chemin d'erreur « carte absente » sous QEMU |
| Firmware Bluetooth Intel `.sfi` : découpage en commandes `0xFC09` « secure send » + reset de démarrage | `bluetoothd/src/intel.rs` | HOST sur le **vrai** `ibt-20-1-3.sfi` (3234 commandes, recomposition sans reste) ; jamais exécuté sur un contrôleur |
| File de commandes (TFD, grosses charges, groupe 0 -> LONG_GROUP, bouclage de l'anneau) et décodage des paquets reçus | `src/drivers/network/iwx/cmd.rs` | HOST contre des tampons ; jamais présentée à un matériel |
| Séquence d'initialisation : encodage de `INIT_EXTENDED_CFG`, `NVM_ACCESS_COMPLETE`, `PHY_CONFIG`, `TX_ANT`, `DQA_ENABLE`, décodage d'`ALIVE`, machine d'états | `proto.rs` | HOST |
| Adresse MAC (fusibles OEM puis OTP), décodage de `NVM_GET_INFO` v4 | `nvm.rs` | HOST |
| Client ATT/GATT HID sur GATT (découverte, mode d'amorçage, notifications) contre un serveur GATT simulé ; rapports → décodeur HID USB existant → files clavier/souris existantes | `bluetoothd/src/att.rs`, noyau `entree.rs` | HOST (ATT) ; compilé (raccord à l'entrée) |
| Clé de groupe : AES Key Wrap (crate RustCrypto). Le chiffrement des trames est fait par la carte | `wifid/src/eapol.rs` | HOST (vecteur RFC 3394) |
| WPA2 (PBKDF2/PRF/MIC) et balises 802.11 | `wifid/src/wpa.rs`, `trame.rs` | HOST, vecteurs IEEE 802.11i et RFC 2202 |
| HCI Bluetooth (commandes, événements, amorçage, scan LE) | `bluetoothd/src/hci.rs` | HOST contre un contrôleur simulé |
| Moteur iwx : anneau RX 512×4 Kio, file de commandes déclenchée par `HBUS_TARG_WRPTR`, pompe par scrutation de `CSR_INT`, séquence ALIVE → INIT_EXTENDED_CFG → INIT_COMPLETE → config → `NVM_GET_INFO` → MAC ; branché à `pilote.rs` (étape `Pret`) | `moteur.rs`, `pilote.rs` | HOST contre un NIC/firmware **simulé** (30 tests) ; compilé ; jamais exécuté sur la carte |
| Configuration après INIT (BT, SOC, alimentation, MCC, SCAN_CFG, filtre de balises), scan UMAC v14/v17, décodage `RX_MPDU` | `wifid/src/scan.rs`, `moteur.rs` | HOST contre firmware simulé ; tailles des commandes vérifiées sur `if_iwxreg.h` compilé en C |
| Connexion : contextes PHY/MAC, liaison, station, protection de session, file d'émission, trames auth/assoc, clés CCMP ; données Ethernet ↔ 802.11 | `wifid/src/assoc.rs`, `connexion.rs`, `tx.rs` | HOST (machine d'états contre un AP simulé ; moteur contre firmware simulé) |
| Demandeur WPA2-PSK : poignée de main à 4 messages, GTK, renouvellement de groupe | `wifid/src/eapol.rs` | HOST (AP simulé, MIC, rejeu, IE RSN) |
| Transport HCI sur USB : interface E0/01/01 énumérée par le pilote xHCI (interruption IN = événements, bulk IN/OUT = ACL, contrôle classe = commandes) | `xhci_active.rs` (kinds 9/10/11), `bluetooth/transport.rs` | compilé ; jamais exécuté sur un contrôleur |
| Mise en route Intel : version TLV (boot loader / opérationnel), envoi du `.sfi`, réénumération, amorce HCI | `bluetoothd/src/main.rs`, `intel.rs` | HOST (TLV, découpage) ; compilé |
| L2CAP (fragmentation/réassemblage), SMP legacy « Just Works » (vecteurs c1/s1 de la spécification), liaison LE → appairage → chiffrement → HOGP → files d'entrée existantes | `bluetoothd/src/l2cap.rs`, `smp.rs`, `lien.rs` | HOST contre un contrôleur et un périphérique **simulés** |

## Le Bluetooth est hors du noyau (`BOUCHAUD_BLUETOOTHD_V1`)

Tout ce que dit un appareil se lit dans `/bin/bluetoothd` (`userland/services/bluetoothd`), construit avec le noyau. Il n'a ni fichier, ni réseau, ni droit de lancer un programme : deux tubes seulement. Le noyau garde l'USB, les entrées, le son et les secrets, et juge chaque demande : une frappe ne compte que pendant la connexion d'un clavier, une clé que pendant celle d'une enceinte, un fichier que si c'est un firmware Bluetooth. Tué ou tombé, il repart au premier ordre.

De même, le protocole du firmware Wi-Fi, les balises, la poignée de main et les clés de la liaison sont dans `/bin/wifid` (`userland/services/wifid`), confiné de la même façon. Le noyau garde la carte : PCI, registres, mémoire et anneaux (`iwx/anneaux.rs`). Il n'envoie que les commandes d'une liste fixe, à leur tour, et écrit lui-même la seule qui donne des adresses à la carte. Si `wifid` tombe ou sort de ce cadre, il est arrêté, la carte remise à zéro, et la liaison reprise. Preuve HOST : `tools/wifi/banc_wifid.py` joue le vrai programme devant une fausse carte et un point d'accès WPA2 indépendants (17 contrôles, dont 40 radios hostiles).

`tools/ci/banc_bluetooth.py` branche une fausse clé USB à QEMU (`cle_bluetooth.py`, écrite d'après les spécifications) : recherche, clavier apparié et chiffré dont les frappes arrivent à un programme, enceinte appariée qui reçoit le son codé, clavier hostile, service tué. KVM : 21 contrôles.

## Ce qui N'existe PAS (limites réelles)

- **Wi-Fi** : écrits mais jamais exécutés sur la carte : balayage (`wifi scan`), connexion ouverte ou WPA2-PSK (`wifi connecte SSID [mot-de-passe]`), clés CCMP, données Ethernet <-> 802.11 branchées à la pile réseau via la façade `e1000`. Non écrits : WPA3/SAE, 802.11n/ac/ax (débits historiques uniquement, pas de TLC), économie d’énergie, itinérance, reconnexion automatique. Navigateur sur Wi-Fi dépend de DHCP/DNS via cette façade : non vérifié.
- **Bluetooth** : pas de LE Secure Connections (seulement legacy Just Works), pas de reconnexion d'un clavier avec sa clé mémorisée, pas d'autre profil que clavier/souris d'amorçage et enceinte A2DP. Le clavier à appairer doit accepter l'appairage legacy.
- **Atelier** : pas de sélection de réseau, de mot de passe ni d'état de connexion. Le centre de contrôle affiche l’état réel des deux pilotes (une ligne chacun).
- Protocole Intel Bluetooth : le code de référence (Linux `btintel`, GPL-2.0) n'est pas repris ; la séquence suit le format observé du fichier et la documentation.

## Procédure de qualification physique (Trigkey, à lancer par Arthur)

Prérequis : firmwares préparés hors dépôt.

```bash
mkdir -p /tmp/fw && apt-get download linux-firmware-intel-wireless && dpkg-deb -x linux-firmware-intel-wireless_*.deb /tmp/fw
pip install zstandard
python3 tools/lab/prepare-firmware-wifi-bt.py /tmp/fw/lib/firmware /tmp/fw-bo
BO_FIRMWARE_WIFI_BT=/tmp/fw-bo python3 tools/lab/bplab.py file ajoute <COMMIT>     # dépôt d'un candidat ; ne redémarre rien
python3 tools/lab/bplab.py etat                                                    # verdict plus tard
```

Une fois le candidat installé sur le Trigkey (action du labo, avec ton autorisation), dans le terminal d'Atelier :

| Étape | Commande | Attendu si tout va bien | Si ça échoue |
|---|---|---|---|
| 1. Détection | `wifi etat` | `AX200 present : pci 02:00.0 (8086:2723)` | absent : relever `lspci` |
| 2. Firmware lu | `wifi firmware` | `firmware ok : 1368096 octets, version 77.249.0` | fichier absent du ramdisk |
| 3. Démarrage | `wifi demarre` | `etape=Alive` | l'étape atteinte et `ECHEC=` disent où (voir ci-dessous) |

Lecture du diagnostic (`BOUCHAUD_IWX etape=… statut=…` sur la télémétrie UDP 2223 / `bplab telemetrie`) : `Detecte` (carte vue) → `BarMappe` → `FirmwareLu` → `MaterielPret` (réveil et horloge MAC OK) → `DmaAlloue` → `FirmwareLance` (context info remis) → `Alive` (le firmware a répondu). Un échec à `FirmwareLance` avec `csr_int=…` est une erreur du firmware : joindre la valeur.

`wifi demarre` va désormais jusqu'à `etape=Pret` (journal : `mac=…`) ; un échec dit l'étape (`Alive` + `ECHEC=` : INIT_COMPLETE ou NVM non reçus dans le délai).

Bluetooth (terminal d'Atelier), à lancer dans l'ordre :

| Étape | Commande | Attendu | Si ça échoue |
|---|---|---|---|
| 1. Contrôleur + firmware | `bluetooth demarre` | `etape=Amorce`, journal `BOUCHAUD_BT etape=… adresse=…` | `ECHEC=` dit l'étape (détection, version, envoi, réénumération, amorce) ; joindre la ligne `BOUCHAUD_BT` |
| 2. Scan LE | `bluetooth scan` | adresses des périphériques à proximité | 0 périphérique : mettre le clavier en mode appairage |
| 3. Appairage + HID | `bluetooth connecte AA:BB:CC:DD:EE:FF 60` | `etat=Actif evenements_d_entree=N` ; les touches/mouvements arrivent dans Atelier | message d'échec (appairage refusé, chiffrement refusé, HOGP) |
| 4. État | `bluetooth etat` | étape et pertes d'événements | |

Étapes **non qualifiables aujourd'hui** (code absent) : recherche des réseaux Wi-Fi, connexion Wi-Fi, navigation Navigateur sans Ethernet, reconnexion Bluetooth.

## Commandes de contrôle côté hôte (sans matériel)

```bash
tools/ci/run_host_tests.sh                                   # inclut tools/iwx, tools/wifi, tools/bt
BO_FW_IWX=<…>/iwlwifi-cc-a0-77.ucode /tmp/iwx                # banc iwx contre le vrai firmware
BO_SFI=<…>/intel/ibt-20-1-3.sfi /tmp/hci                      # banc Bluetooth contre le vrai .sfi
tools/ci/run_wifi_firmware.sh <bootimage> /tmp/fw-bo         # QEMU : firmware lu et analysé par le noyau
```

## Provenance et licences

- OpenBSD `sys/dev/pci/if_iwx.c`, `if_iwxreg.h` (genua gmbh, Stefan Sperling, Intel ; **ISC**) : `fw.rs`, `hw.rs`, `ctxt.rs`, `regs.rs` (notice : `THIRD_PARTY_NOTICES.md`).
- Firmware Intel (`iwlwifi-*`, `ibt-*`) : licence « Redistributable », **non versionné** ; copier la licence avec tout système qui l'embarque.

## Qualification à distance (image LAB)

Aucune commande à taper sur le Trigkey. Depuis le PC, BRDP par Ethernet :

```bash
python3 tools/lab/bplab.py radio etat    # version, démarrage auto, états des pilotes
python3 tools/lab/bplab.py radio tout    # les huit actions, relevé dans runs/*-radio-*/radio.json
```

Actions (liste fermée, une à la fois, aucune commande libre) : `wifi-demarre`,
`wifi-diag`, `wifi-scan`, `wifi-connecte`, `wifi-trafic`, `bt-demarre`,
`bt-scan`, `bt-diag`.

`wifi-trafic` émet un DHCPDISCOVER sur la radio et attend l'OFFER : il prouve
association, clés, émission et réception pendant qu'Ethernet reste branché. Il ne
prouve pas la navigation : la pile IP n'utilise le Wi-Fi que sans lien Ethernet.

### Mémorisation de la clé Wi-Fi et limites de sa protection

Après une connexion réussie, le Trigkey écrit le nom du réseau et la clé dérivée (PMK) dans `/persist/.bouchaud/wifi` (mode 0600) et se reconnecte seul au démarrage suivant. Une connexion refusée n'est pas mémorisée.

**La PMK suffit à rejoindre le réseau : elle vaut un mot de passe.** Limites : elle est **en clair sur la partition d'état** (pas de chiffrement de disque, pas de TPM) — qui détient la clé USB ou le disque peut la lire ; les processus bac à sable de Ladybird n'y ont pas accès, les processus système non confinés si. Pour l'effacer : changer le mot de passe du réseau, ou supprimer le fichier.

### Internet par le Wi-Fi

`bplab radio wifi-internet` fait passer la pile réseau (DHCP, DNS, TCP, TLS, HTTP, Navigateur) sur la radio ; le pilotage reste sur Ethernet. Retour automatique à Ethernet après 15 minutes, si le Wi-Fi tombe, ou au redémarrage. `bplab radio ethernet-internet` y revient tout de suite ; `bplab radio wifi-coupe` provoque une coupure et mesure la reconnexion.

### Identifiants Wi-Fi

Créer sur le PC, hors dépôt, `~/.config/bouchaud-lab/wifi.json` en mode 0600 :

```json
{"ssid": "...", "mot_de_passe": "..."}
```

Seule la clé dérivée (PMK) part sur le réseau, voilée par le jeton BRDP et le
nonce de la connexion ; le Trigkey la garde en RAM, donc elle est à renvoyer
après chaque redémarrage (`bplab radio wifi-connecte` le fait). Sans ce fichier,
`wifi-connecte` et `wifi-trafic` sont `NOT_RUN`.
