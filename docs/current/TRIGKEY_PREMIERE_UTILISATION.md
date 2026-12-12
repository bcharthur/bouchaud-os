# Première utilisation du Trigkey sur USB

Le Trigkey du laboratoire est déjà équipé. Pour consulter son état, commencer sur le PC de développement par `~/.local/share/bouchaud-lab/etat.json` et le dernier couple `rapport.json` / `qualification.json`. Le relevé du 4 décembre identifie le 5800H, le slot A sain et le précédent sain en B. La préparation Windows ci-dessous concerne une **nouvelle clé dédiée**.

## 0. Préparer le poste Windows (une fois)

1. **WSL 2** avec Ubuntu : `wsl --install -d Ubuntu`.
2. **Dans Ubuntu (WSL)** :
   ```
   sudo apt install -y build-essential musl-tools binutils python3 git qemu-system-x86 ovmf
   ```
   Puis rustup, avec la toolchain du dépôt (`rust-toolchain.toml`).
3. **GitHub CLI** (`gh auth login`) et **QEMU pour Windows**, pour le bureau interactif.

## 1. Ce que tu peux faire MAINTENANT

| Étape | Commande Windows (PowerShell, à la racine du dépôt) | Résultat attendu |
|---|---|---|
| Construire l'image de livraison | `.\tools\windows\Build-BouchaudOS.ps1` | `BOUCHAUD_BUILD_WINDOWS_OK … livrable=oui` (avec Navigateur récupéré de la CI) |
| La tester comme un utilisateur (WSL) | `.\tools\windows\Test-BouchaudOS.ps1 -Mode Livraison -ExigeLadybird` | `LIVRAISON_QEMU_OK` |
| Ouvrir son bureau dans une fenêtre | `.\tools\windows\Test-BouchaudOS.ps1 -Mode Bureau` | bureau Atelier, souris et clavier, sur une copie de l'image |
| Lister les disques | `.\tools\windows\Prepare-TrigkeyUSB.ps1 -Mode Liste` | identités `Modèle|Série|Octets` |
| Clé de validation : simulation | `.\tools\windows\Prepare-TrigkeyUSB.ps1 -Mode Validation -Disque N -Identite '…'` | `PLAN …` puis `USB_DRY_RUN` |
| Clé de validation : écriture | même commande + `-Execute`, puis taper `ECRIRE <SÉRIE>` | `BOUCHAUD_USB_ECRITE … relu=ok` |

Remarques :
- **`Test-BouchaudOS.ps1`** : les scripts Windows ne sont **pas qualifiés sur Windows**. La CI les exécute sous `pwsh` Linux, refus compris.
- **Clé de validation (`-Execute`)** : l'écriture est **non qualifiée** (aucune écriture physique faite par la session).
- **Ce que contient la clé de validation** : le même système que l'image de livraison, démarré en live.
  - Elle est compilée avec `cle-usb-test` : aucune écriture, vidange, formatage ni effacement vers un disque **interne** (ATA, NVMe).
  - Seule la clé elle-même, reconnue par son GUID GPT, est inscriptible.
  - Détails : `TRIGKEY_CLE_USB_TEST.md`.
  - Construction : `tools/release/build_cle_validation.sh`, le même script pour le script Windows et pour la CI.
  - **Testée en QEMU** (`tools/release/test_cle_validation_qemu.py`, CI `trigkey-ab-preflight`) :
    - démarrage comme clé USB, à côté d'un NVMe interne rempli d'octets connus ;
    - bureau, règle active, clé reconnue comme média autorisé, DHCP, Terminal et DOOM ;
    - **empreinte du NVMe interne identique avant et après**.
  - Résultat : `CLE_VALIDATION_QEMU_OK`. Ce témoin d’intégrité porte sur les disques virtuels du banc.

## Observer le premier démarrage

Vérifier que l’UEFI a démarré sur la clé autorisée, relever la chaîne CPUID et la résolution GOP, puis corréler le SHA et le slot réellement démarrés avec le manifeste. Le démarrage de l’Atelier, la santé confirmée des services et le verdict du laboratoire sont des observations distinctes. Sur le LAN domestique le Trigkey est en Ethernet et le PC en Wi-Fi. Le NVMe interne reste protégé. [Matériel](TRIGKEY_REFERENCE.md) · [Critères détaillés](TRIGKEY_CAMPAIGN.md)

Si un candidat échoue, les essais restants et la raison du boot déterminent le retour au slot sain. Une machine gelée peut nécessiter une intervention externe avant que le chargeur puisse reprendre. La console de recovery permet d’inspecter les slots et exige une confirmation pour une écriture. [Mise à jour et récupération](UPDATE_RECOVERY.md)
