# Wi-Fi AX200 et Bluetooth — état, preuves, qualification physique

Branche `claude/atelier2-nocturne-20261209` (PR #416). Niveaux : **implémenté → compilé → HOST (simulation) → PHYSICAL**. Rien ci-dessous n'est PHYSICAL.

## Ce qui existe

| Brique | Fichier | Niveau |
|---|---|---|
| Analyse du firmware iwlwifi (TLV), adaptée d'OpenBSD `iwx` (ISC) | `src/drivers/network/iwx/fw.rs` | HOST sur le **vrai** `iwlwifi-cc-a0-77.ucode` ; lecture VFS + analyse **dans le noyau sous QEMU** |
| Constantes registres/TLV générées depuis `if_iwxreg.h` | `regs.rs` (`tools/iwx/genere_constantes.py`) | généré, pas recopié |
| Réveil de la carte, verrou NIC, périph, mémoire, lancement du firmware | `hw.rs` | HOST contre un NIC **simulé** (poignées de main + défaillances) |
| Context info (structure lue par le matériel, 1792 octets) | `ctxt.rs` | HOST (taille et décalages vérifiés) |
| Liaison noyau : PCI, MMIO, DMA, VFS, jusqu'à **ALIVE**, journal d'étapes | `pilote.rs`, commande `wifi` | compilé ; chemin d'erreur « carte absente » sous QEMU |
| Firmware Bluetooth Intel `.sfi` : découpage en commandes `0xFC09` « secure send » + reset de démarrage | `src/drivers/bluetooth/intel.rs` | HOST sur le **vrai** `ibt-20-1-3.sfi` (3234 commandes, recomposition sans reste) ; jamais exécuté sur un contrôleur |
| File de commandes (TFD, grosses charges, groupe 0 -> LONG_GROUP, bouclage de l'anneau) et décodage des paquets reçus | `src/drivers/network/iwx/cmd.rs` | HOST contre des tampons ; jamais présentée à un matériel |
| Séquence d'initialisation : encodage de `INIT_EXTENDED_CFG`, `NVM_ACCESS_COMPLETE`, `PHY_CONFIG`, `TX_ANT`, `DQA_ENABLE`, décodage d'`ALIVE`, machine d'états | `proto.rs` | HOST |
| Adresse MAC (fusibles OEM puis OTP), décodage de `NVM_GET_INFO` v4 | `nvm.rs` | HOST |
| Client ATT/GATT HID sur GATT (découverte, mode d'amorçage, notifications) contre un serveur GATT simulé ; rapports → décodeur HID USB existant → files clavier/souris existantes | `src/drivers/bluetooth/att.rs`, `entree.rs` | HOST (ATT) ; compilé (raccord à l'entrée) |
| CCMP (WPA2) et AES Key Wrap via les crates RustCrypto | `src/net/wifi/ccmp.rs` | HOST |
| WPA2 (PBKDF2/PRF/MIC) et balises 802.11 | `src/net/wifi/` | HOST, vecteurs IEEE 802.11i et RFC 2202 |
| HCI Bluetooth (commandes, événements, amorçage, scan LE) | `src/drivers/bluetooth/hci.rs` | HOST contre un contrôleur simulé |

## Ce qui N'existe PAS (limites réelles)

- **Wi-Fi** : les briques pures existent (file TFD, séquence d'init, NVM, CCMP) mais **rien n'est branché au matériel au-delà d'ALIVE** : anneau RX réel et gestion des interruptions, envoi effectif des commandes au NIC, MCC, scan (commande UMAC), authentification/association, installation des clés dans le firmware, émission/réception de données, branchement à la pile réseau, DHCP/DNS/TCP/TLS **via Wi-Fi**, reconnexion. Donc **pas de navigation Ladybird en Wi-Fi**.
- **Bluetooth** : transport USB (point de contrôle/interruption/bulk) non branché dans la pile xHCI (aucun périphérique Bluetooth n'existe sous QEMU 8.2 pour l'essayer) ; L2CAP et SMP (appairage) non écrits ; envoi effectif du firmware (le découpage existe, pas l'envoi) ; appairage ; HID Bluetooth ; intégration à la couche d'entrée.
- **Atelier** : pas de sélection de réseau, de mot de passe ni d'état de connexion (rien à afficher de réel avant le scan). Le centre dit « Wi-Fi, Bluetooth (aucun pilote) ».
- Protocole Intel Bluetooth : le code de référence (Linux `btintel`, GPL-2.0) n'est pas repris ; le découpage est écrit d'après le format observé du fichier réel.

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

Étapes **non qualifiables aujourd'hui** (code absent) : recherche des réseaux, connexion, navigation sans Ethernet, détection Bluetooth, appairage, reconnexion.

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
