<div align="center">

# Bouchaud OS

**Souverain. Moderne. Durable.**

Un système d'exploitation natif expérimental, écrit principalement en Rust, avec son propre noyau x86_64.

[![CI Fast](https://github.com/bcharthur/bouchaud-os/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/bcharthur/bouchaud-os/actions/workflows/ci.yml)
[![Integration](https://github.com/bcharthur/bouchaud-os/actions/workflows/integration.yml/badge.svg?branch=main)](https://github.com/bcharthur/bouchaud-os/actions/workflows/integration.yml)
[![Reliability V3](https://github.com/bcharthur/bouchaud-os/actions/workflows/reliability-v3.yml/badge.svg?branch=main)](https://github.com/bcharthur/bouchaud-os/actions/workflows/reliability-v3.yml)
[![Native IPC](https://github.com/bcharthur/bouchaud-os/actions/workflows/native-ipc-runtime.yml/badge.svg?branch=main)](https://github.com/bcharthur/bouchaud-os/actions/workflows/native-ipc-runtime.yml)
[![Ladybird](https://github.com/bcharthur/bouchaud-os/actions/workflows/ladybird-native-browser.yml/badge.svg?branch=main)](https://github.com/bcharthur/bouchaud-os/actions/workflows/ladybird-native-browser.yml)

</div>

Bouchaud OS démarre avec son propre noyau Rust, son ordonnanceur et ses pilotes. Il est **installé sur un mini-PC réel** (Trigkey, Ryzen 7 5800H), s'y met à jour à distance et sert à développer Bouchaud OS lui-même.

[État détaillé](docs/current/STATUS_CURRENT.md) · [Ce qui manque](docs/current/KNOWN_LIMITATIONS.md) · [Feuille de route](docs/current/ROADMAP_CURRENT.md)

## À quoi ça ressemble

> Captures des 22 et 24 décembre 2026, prises sur le Trigkey en 1920×1080, sans retouche.

<table>
<tr>
<td width="50%"><img src="docs/current/captures/2026-12-22/bureau.png" alt="Bureau avec horloge, calendrier, fuseaux et dock"><br><sub><b>Bureau</b> : widgets et dock.</sub></td>
<td width="50%"><img src="docs/current/captures/2026-12-22/lanceur.png" alt="Lanceur d'applications"><br><sub><b>Lanceur</b> : toutes les applications.</sub></td>
</tr>
<tr>
<td><img src="docs/current/captures/2026-12-22/rustrover.png" alt="RustRover ouvert sur le dépôt bouchaud-os"><br><sub><b>RustRover</b> : le projet Bouchaud OS, ouvert sur la machine.</sub></td>
<td><img src="docs/current/captures/2026-12-22/youtube.png" alt="YouTube dans Nautile"><br><sub><b>Nautile</b> : YouTube, écran à 100 Hz.</sub></td>
</tr>
<tr>
<td><img src="docs/current/captures/2026-12-22/moniteur.png" alt="Moniteur système"><br><sub><b>Moniteur système</b> : 16 cœurs, mémoire, stockage, réseau.</sub></td>
<td><img src="docs/current/captures/2026-12-22/fichiers.png" alt="Explorateur de fichiers"><br><sub><b>Fichiers</b> : copier, coller, renommer, corbeille.</sub></td>
</tr>
<tr>
<td><img src="docs/current/captures/2026-12-24/nautile.png" alt="Accueil du navigateur Nautile"><br><sub><b>Nautile</b> : l'accueil du navigateur.</sub></td>
<td><img src="docs/current/captures/2026-12-24/usb.png" alt="Gestionnaire des périphériques USB"><br><sub><b>Périphériques USB</b> : les ports, ce qui est branché, les clés.</sub></td>
</tr>
<tr>
<td><img src="docs/current/captures/2026-12-22/osi.png" alt="Tableau OSI"><br><sub><b>Tableau OSI</b> : le système couche par couche, en direct.</sub></td>
<td><img src="docs/current/captures/2026-12-22/doom.png" alt="DOOM avec les niveaux Freedoom"><br><sub><b>DOOM</b> : avec les niveaux libres Freedoom.</sub></td>
</tr>
</table>

## Ce qui marche

| Fonction | État | Vérifié sur |
|---|---|---|
| Démarrage sur SSD, mise à jour A/B à distance | ✅ | Machine réelle |
| Clés USB : branchement annoncé, ouvrir, écrire, éjecter, formater | ✅ FAT32 | Machine réelle |
| Retour arrière après une mise à jour cassée | ⚠️ pas rejoué sur SSD | Émulateur |
| Bureau, fenêtres, dock, clavier, souris | ✅ | Machine réelle |
| Notes, Fichiers, Terminal qui comprend le français | ✅ | Machine réelle |
| Applications Linux et Windows téléchargées | ⚠️ selon l'application | Machine réelle |
| RustRover, terminal, `cargo check` sur 16 cœurs | ✅ image de laboratoire | Machine réelle |
| Ethernet, HTTPS, navigateur Nautile (moteur Ladybird) | ✅ | Machine réelle |
| Wi-Fi WPA2 | ⚠️ connexion prouvée depuis le laboratoire, pas encore depuis les Réglages | Machine réelle |
| Bluetooth | ⚠️ recherche seule, pas d'appairage | Machine réelle |
| Vidéo YouTube | ✅ 60 à 78 images/s | Machine réelle |
| Son | ⚠️ entendu sur la prise jack, pas en HDMI | Machine réelle |
| Écran en 1080p à 100 Hz natifs | ✅ automatique au démarrage | Machine réelle |
| Copies du bureau par le GPU AMD | ✅ automatiques si l'image contient le microcode AMD, sinon par le processeur | Machine réelle |
| 3D OpenGL par le GPU AMD, en fenêtre | ⚠️ endurance non jouée, pas de Vulkan | Machine réelle |
| Capteurs, gestion d'énergie | ❌ | — |

## Construire et démarrer

Sous Linux x86_64 ou WSL2, avec `git`, `python3`, `qemu-system-x86_64` et [rustup](https://rustup.rs) :

```bash
git clone https://github.com/bcharthur/bouchaud-os.git
cd bouchaud-os
tools/ci/build_kernel.sh            # produit target/x86_64-bouchaud_os/debug/bootimage-bouchaud-os.bin
qemu-system-x86_64 -m 2048 -smp 2 -serial stdio \
  -drive format=raw,file=target/x86_64-bouchaud_os/debug/bootimage-bouchaud-os.bin
```

Le noyau démarre jusqu'à l'écran de connexion, puis jusqu'au shell. La commande `desktop` lance le bureau.

Sous Windows, `.\run.ps1` lance une configuration complète, navigateur compris.

Profil Performance, GPU, DOOM, UEFI : [guide de construction](docs/current/CONSTRUIRE.md). Machine réelle : [guide Trigkey](docs/current/TRIGKEY_INSTALL_UPDATE.md).

## Tests

| Niveau | Commande ou lieu |
|---|---|
| Gardes du dépôt | `for g in tools/verifie-*.py; do python3 $g; done` |
| Émulateur | `tools/ci/run_*.sh` |
| CI, sur chaque PR | `fast-gate`, `integration-gate`, `reliability-gate`, `non-regression-gate` |
| Campagne complète, avant publication | étiquette `ci-fabric/FULL/<sha>/main` |
| Machine réelle | `tools/lab/bplab.py deployer <commit>` ([guide](docs/current/PHYSICAL_LAB.md)) |

Aucune version stable n'est publiée à ce jour : [ce qui reste à prouver](docs/current/STATUS_CURRENT.md#où-en-est-la-stabilisation). Un résultat vaut pour un commit et un niveau précis. [Politique CI](docs/current/CI_AND_PROOFS.md)

## En savoir plus

[Architecture](docs/current/ARCHITECTURE_CURRENT.md) · [ABI native](docs/current/NATIVE_ABI.md) · [Mises à jour](docs/current/UPDATE_RECOVERY.md) · [Développer sur le Trigkey](docs/current/AUTO_DEVELOPPEMENT.md) · [Index de la documentation](docs/current/README.md) · [Contribuer](CONTRIBUTING.md) · [Méthode de travail, pour une IA](BOUCHAUD_AI_CONTEXT.md)

## Licences et attributions

Le code de Bouchaud OS est publié sous **double licence MIT ou Apache-2.0**, au choix ([`LICENSE`](LICENSE), [`LICENSE-MIT`](LICENSE-MIT), [`LICENSE-APACHE`](LICENSE-APACHE)). Cette licence ne s'applique pas aux composants tiers, qui gardent la leur :

- **Ladybird** (BSD 2-Clause), épinglé et patché, ainsi que ses dépendances (ICU, OpenSSL, Skia, HarfBuzz, FreeType…) : voir [`THIRD_PARTY_NOTICES.md`](THIRD_PARTY_NOTICES.md) et [`THIRD_PARTY_LICENSES/`](THIRD_PARTY_LICENSES/).
- **DOOM**, **frame-rust** (GPL-3.0, fond du bureau) et **VirtualGL** (wxWindows, image de laboratoire) : programmes séparés du noyau. Ce que la diffusion d'une image oblige à fournir est listé dans [`THIRD_PARTY_NOTICES.md`](THIRD_PARTY_NOTICES.md).
- **Crates Rust** du noyau (fontdue, smoltcp, wasmi, hashbrown, x86_64…) : licences permissives, recensées dans les notices.
- **Polices DejaVu** : licence Bitstream Vera / DejaVu.
- **Atelier** :
  - icônes [Lucide](https://lucide.dev) (ISC) ;
  - photographie de fond « summer 1am » de Risto Saukonpää (LGPL-3.0, KDE plasma-workspace-wallpapers) ;
  - sous-ensemble de DejaVu Sans.

  Leurs attributions et le manifeste des assets sont dans [`assets/atelier/ATTRIBUTIONS.md`](assets/atelier/ATTRIBUTIONS.md). Le logo provisoire (croissant) n'est plus affiché ; le fichier reste dans les assets.
- **BouchaudVisuels** : code repris avec l'autorisation écrite de son auteur, voir [`third_party/visuels/PROVENANCE.md`](third_party/visuels/PROVENANCE.md). **plutovg** (MIT), polices **Lato** (OFL) et **Material Icons** (Apache-2.0).
