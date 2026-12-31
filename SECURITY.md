# Sécurité : signaler, auditer

## Signaler un défaut

Ouvrez une issue qui dit seulement « j'ai un défaut de sécurité à signaler », **sans détail** : un échange privé est ouvert ensuite. Seule la tête de `main` est corrigée ; il n'existe pas encore de version stable.

Aucun spécialiste extérieur n'a audité Bouchaud OS. Ce document est fait pour qu'il puisse commencer seul. Le modèle (frontières, permissions, chiffrement) est dans [SECURITY_MODEL.md](docs/current/SECURITY_MODEL.md), les trous connus dans [KNOWN_LIMITATIONS.md](docs/current/KNOWN_LIMITATIONS.md).

## Ce que nous promettons, donc ce qu'il faut casser

1. Une application téléchargée n'obtient ni réseau, ni documents, ni clé USB, ni carte graphique sans l'accord de la personne, et un accès retiré s'arrête tout de suite.
2. Une application native ne voit aucun chemin ni aucun autre processus.
3. Seule une mise à jour signée s'installe, et une version plus ancienne ne revient pas par ce chemin.
4. Un disque chiffré volé, machine éteinte, ne livre pas les documents du grand volume.
5. Ce que répond le modèle de langage ne déclenche aucune action.
6. Ce qui arrive du réseau, de la radio ou d'une clé USB n'arrête pas la machine et n'y exécute rien.

## Par où entrer

Tout ce tableau tourne **dans le noyau**, sauf mention contraire.

| Entrée | Qui peut l'atteindre | Code | Ce qui l'éprouve déjà |
|---|---|---|---|
| Trames Wi‑Fi, balises, poignée WPA2 | toute personne à portée radio | `userland/services/wifid`, hors du noyau ; la carte reste à `src/drivers/network/iwx` | `tools/fuzz/test_radio_fuzz.rs`, `tools/wifi/hote/tests`, `tools/wifi/banc_wifid.py` |
| Bluetooth : HCI, L2CAP, SMP, ATT, AVDTP | un appareil à portée que l'on choisit | `userland/services/bluetoothd`, hors du noyau | les mêmes, `tools/bt`, `tools/ci/banc_bluetooth.py` |
| Ethernet, IP, TCP, DHCP, DNS | le réseau local, un serveur | `src/net` | `tools/net` |
| Descripteurs USB, concentrateurs, rapports de clavier et de souris | qui branche un appareil | `userland/services/usbd`, hors du noyau ; ce que le noyau accepte de lui : `src/drivers/usb/service.rs` | `tools/usb/test_usbd.rs`, `tools/ci/banc_usbd.py` |
| Disques USB : commandes, GPT, FAT32 | qui branche une clé | `src/drivers/usb/stockage`, `src/fs/{gpt,fat32,cle_usb}.rs` | `tools/fuzz/test_decodeurs_fuzz.rs` |
| Images PNG | un paquet installé, un fichier ouvert ; toujours dans un programme, jamais dans le noyau | `userland/libs/image/png.rs` | `tools/fuzz/test_radio_fuzz.rs` |
| Archives compressées | un paquet installé | `src/net/encoding/inflate.rs` | `tools/fuzz/test_radio_fuzz.rs` |
| Programmes ACPI du fabricant | le micrologiciel | `system/aml-core` (sans `unsafe`) | ses tests, 361 tables de vrais portables |
| Appels système : ABI native, puis Linux | tout programme | `src/kernel/native`, `src/compat/linux` | `tools/ci/banc_api_native.py`, `tools/security` |
| Protocole des fenêtres | toute application graphique | `src/gui/protocole.rs`, `src/gui/client.rs` | `tools/gui` |
| Chargement ELF | tout fichier exécutable | `src/kernel/process/elf.rs` | bancs QEMU seulement : à attaquer |
| TLS, certificats, HTTP, pages | un serveur | `system/tls-core`, **hors du noyau** | ses tests, OpenSSL en face |
| Mises à jour du système et des applications | un miroir | `system/update-core`, vérification dans le noyau | `tools/ci/run_ab_rollback.sh`, `banc_maj_applications.py` |

La cryptographie est écrite ici (`system/tls-core`, `system/update-core`, `src/net/security`, `src/fs/chiffre_format.rs`). Elle suit des vecteurs publics, mais personne d'extérieur ne l'a relue et les fuites par le temps d'exécution ne sont pas mesurées.

## Par quoi commencer

1. **Les frontières mémoire** : lectures et écritures de la mémoire d'un programme par le noyau, `mmap` partagé, poignées transmises (`src/kernel/memory`, `src/kernel/native`). Environ 1 250 occurrences de `unsafe`, dont la moitié dans les pilotes.
2. **La carte graphique** : l'interface AMD (`src/compat/linux/amdgpu.rs`, `src/drivers/amd`) accepte des tampons de commandes préparés par une application.
3. **La cryptographie**, d'abord la vérification d'une mise à jour et le chiffrement du disque.
4. **La relève du noyau** (`src/kernel/releve.rs`) : après une panique, un fil repart. Peut-on s'en servir pour garder un verrou, un droit ou une page que l'on n'aurait plus ?

## Faiblesses que nous connaissons

- Bureau, pilotes et pile réseau ont tous les droits : une corruption mémoire y prend la machine.
- Le chiffrement couvre les fichiers, les clés du Wi‑Fi et des enceintes, et le profil du navigateur. Il ne couvre pas `/persist` : réglages du bureau, noms des comptes, dossiers jamais déplacés.
- Le démarrage n'est pas mesuré : pas de Secure Boot de production, un disque rendu a pu être modifié.
- Bluetooth : appairage « sans confirmation » faute d'écran sur l'appareil, donc sans protection contre un intermédiaire à cet instant. Le Wi‑Fi se limite à WPA2.
- Les images de laboratoire portent une clé d'accès à distance : elles ne se distribuent pas.

## Reproduire

Construire et démarrer dans QEMU : [CONSTRUIRE.md](docs/current/CONSTRUIRE.md). Rejouer une suite de fuzzing, 64 graines comme en CI :

```bash
rustc --edition 2021 --test -O -C overflow-checks=on -o /tmp/radio tools/fuzz/test_radio_fuzz.rs
for s in $(seq 64); do BOUCHAUD_PROP_SEED=$s /tmp/radio --test-threads=1 >/dev/null || echo "graine $s"; done
```

Hors périmètre : les services de GitHub, les logiciels tiers non modifiés (Ladybird, Wine, Mesa), et tout essai sur la machine de quelqu'un d'autre.

## Audits internes

| Date | Objet | Trouvé et corrigé |
|---|---|---|
| 31/12/2026 | Lecteurs radio, face à un appareil qui suit le protocole puis ment | un clavier Bluetooth pouvait faire durer la découverte sans fin en remplissant la mémoire ; une enceinte pouvait empiler 65 538 réponses ; de fausses balises Wi‑Fi remplissaient la liste sans limite |
| 31/12/2026 | Fichiers, vus par un programme ordinaire | environ 1 500 dossiers emboîtés débordaient la pile du noyau et corrompaient la mémoire voisine ; un compte sans privilège lisait un fichier ouvert à tous rangé dans un dossier fermé (`0700`) |
