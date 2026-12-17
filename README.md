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

Bouchaud OS démarre sur x86_64 avec son propre noyau Rust, son ordonnanceur et ses pilotes. Il est **installé sur le disque d'un mini-PC réel** (Trigkey, Ryzen 7 5800H), y démarre sans clé USB et se met à jour tout seul, avec retour à la version précédente prévu en cas d'échec. Son bureau accueille des applications natives, le navigateur Navigateur, et des éléments d'interface de [BouchaudVisuels](third_party/visuels/AUTORISATION.md) exécutés depuis leur code d'origine.

**État au 17 décembre 2026.** [Détail et niveaux de preuve](docs/current/STATUS_CURRENT.md) · [Ce qui manque](docs/current/KNOWN_LIMITATIONS.md) · [Feuille de route](docs/current/ROADMAP_CURRENT.md)

**En qualification (17 décembre 2026).** Plusieurs PR sont ouvertes, regroupées dans un candidat de livraison pour le Trigkey : socle self-hosting et ordonnancement équitable (#430), fork concurrent (#437), magasins de frames par CPU et présentation GOP par lignes (#438), cache de pages fragmenté (#439), sonde AMD du scanout (#440) et correctif des cookies du navigateur (#441). Niveau de preuve atteint à ce jour : compilé et CI hébergée ; PHYSICAL (Trigkey) : `NOT_RUN`. Les gains de rapidité, fluidité et mémoire ne sont pas annoncés tant qu'ils ne sont pas mesurés sur la machine réelle.

## À quoi ça ressemble

> Captures réelles du 11 décembre 2026, dans l'émulateur QEMU en 1280×720, sans retouche. Les icônes sont celles livrées dans le dépôt.

<table>
<tr>
<td width="50%"><img src="docs/current/captures/2026-12-11/bureau.png" alt="Bureau avec les widgets horloge, calendrier et horloge mondiale"></td>
<td width="50%"><img src="docs/current/captures/2026-12-11/centre.png" alt="Centre de contrôle ouvert en haut à droite"></td>
</tr>
<tr>
<td><sub><b>Le bureau</b> : widgets horloge, calendrier et fuseaux, dock.</sub></td>
<td><sub><b>Centre de contrôle</b> : luminosité, volume, mode sombre.</sub></td>
</tr>
<tr>
<td><img src="docs/current/captures/2026-12-11/systeme.png" alt="Réglages, page Système"></td>
<td><img src="docs/current/captures/2026-12-11/services.png" alt="Réglages, page Services"></td>
</tr>
<tr>
<td><sub><b>Réglages &gt; Système</b> : version, santé, processeur, mémoire, en direct.</sub></td>
<td><sub><b>Réglages &gt; Services</b> : chaque service du noyau et son état.</sub></td>
</tr>
<tr>
<td><img src="docs/current/captures/2026-12-11/wifi.png" alt="Réglages, page Wi-Fi"></td>
<td></td>
</tr>
<tr>
<td><sub><b>Réglages &gt; Wi-Fi</b> : allumer la radio et chercher les réseaux (l'émulateur n'a pas de carte Wi-Fi).</sub></td>
<td></td>
</tr>
</table>

## Ce qui marche, ce qui ne marche pas

**Machine réelle** = vérifié sur le Trigkey. **Émulateur** = vérifié seulement sous QEMU.

| Fonction | État | Vérifié sur |
|---|---|---|
| Installation sur le SSD interne, démarrage sans clé | ✅ | Machine réelle |
| Mise à jour A/B à distance, santé confirmée | ✅ | Machine réelle |
| Retour arrière sur une mise à jour cassée | ⚠️ pas rejoué depuis l'installation sur SSD | Émulateur |
| Bureau, fenêtres, dock, clavier, souris | ✅ (la souris n'a parfois pas été détectée au démarrage) | Machine réelle |
| Widgets BouchaudVisuels (horloge, calendrier, fuseaux) | ✅ | Machine réelle |
| Centre de contrôle BouchaudVisuels | ✅ ouverture · curseurs testés sous émulateur | Machine réelle / Émulateur |
| Réglages : état du système en direct | ✅ | Machine réelle (page Système) |
| Réglages : volume, luminosité, mode sombre | ✅ | Émulateur |
| Réglages : recherche Wi-Fi et Bluetooth | ✅ lancement de la recherche | Émulateur (sans radio) |
| Ethernet, DHCP, DNS, HTTPS | ✅ | Machine réelle |
| Wi-Fi : recherche, connexion WPA2, navigation | ✅ en ligne de commande | Machine réelle |
| Wi-Fi : choisir un réseau et taper le mot de passe à l'écran | ❌ | — |
| Bluetooth : recherche d'appareils | ✅ | Machine réelle |
| Bluetooth : appairage, casque, clavier | ❌ | — |
| Navigateur (GitHub, Wikipédia) | ✅ | Machine réelle |
| Vidéo YouTube | ⚠️ plutôt fluide selon l'utilisateur ; dernier correctif non mesuré | Machine réelle |
| Son (HDMI et prise jack) | ❌ aucun son entendu | — |
| Capteurs (température, ventilateurs) | ❌ pas de pilote | — |
| GPU AMD (accélération matérielle) | ❌ | — |
| Développer Bouchaud OS depuis Bouchaud OS | ❌ objectif, pas commencé | — |

## Sous le capot

| Couche | Contenu |
|---|---|
| Noyau | Rust bare-metal, x86_64, SMP (16 cœurs logiques sur le Trigkey), préemption, mémoire virtuelle par processus, fork/COW. |
| Applications | SDK natif (handles à droits, IPC, waitsets) et compatibilité Linux pour des programmes ELF, dont Navigateur. |
| Graphique | Compositeur « Atelier » sur le framebuffer UEFI ; composition GPU VIRGL sous QEMU ; Vulkan expérimental. |
| Réseau et stockage | Ethernet RTL8168, Wi-Fi Intel AX200, TCP/TLS, NVMe, USB. Pas encore de système de fichiers disque généraliste. |
| Mise à jour | Deux emplacements A/B, manifeste signé, anti-retour, confirmation de santé. |

[Architecture](docs/current/ARCHITECTURE_CURRENT.md) · [ABI native](docs/current/NATIVE_ABI.md) · [Mises à jour](docs/current/UPDATE_RECOVERY.md) · [Wi-Fi et Bluetooth](docs/current/WIFI_BT_QUALIFICATION.md) · [Réglages](docs/current/REGLAGES.md) · [Performances](docs/current/PERF_LADYBIRD.md)

## Construire et démarrer

### Prérequis

- Linux x86_64 ou WSL2 sous Windows, avec `git`, `python3`, `qemu-system-x86_64` (version 8 ou plus) et `ovmf` pour l'UEFI.
- [rustup](https://rustup.rs). La toolchain nightly exacte est épinglée dans [`rust-toolchain.toml`](rust-toolchain.toml) et s'installe automatiquement, avec `rust-src` et `llvm-tools-preview`.
- `cargo-bootimage`, que le script de construction installe s'il manque.

### Compiler et démarrer sous QEMU (BIOS)

```bash
git clone https://github.com/bcharthur/bouchaud-os.git
cd bouchaud-os
tools/ci/build_kernel.sh            # produit target/x86_64-bouchaud_os/debug/bootimage-bouchaud-os.bin
qemu-system-x86_64 -m 2048 -smp 2 -serial stdio \
  -drive format=raw,file=target/x86_64-bouchaud_os/debug/bootimage-bouchaud-os.bin
```

Le noyau démarre jusqu'à l'écran de connexion, puis jusqu'au shell. La commande `desktop` lance le bureau. Le journal du noyau sort sur la console série (`-serial stdio`, ou `-serial file:serie.log`).

Sous Windows, `run.ps1` construit et lance une configuration complète, avec le bureau et le runtime Navigateur :

```powershell
.\run.ps1
```

### Profil interactif Performance

```powershell
.\run.ps1 -Performance
```

Le lanceur sélectionne le profil de référence WHPX à un vCPU, avec IRQchip
désactivé, surface simple, rendu CPU et journalisation de production.
Il lit la mémoire physique disponible et choisit 2, 4, 8 ou 12 Gio.
Le palier minimal exige 4 Gio libres et en réserve 2 à Windows. Les paliers
supérieurs en réservent au moins 3. Si le relevé est indisponible, le lanceur
l’indique et retient le palier minimal. Le lanceur indique la
mémoire et les périphériques détectés. Une carte GPU détectée ne suffit pas
à qualifier VIRGL ou Vulkan.

Si l’hyperviseur Windows ou le support WHPX de QEMU ne sont pas détectés,
le lanceur annonce TCG avant le démarrage. Il peut également relancer en
TCG après un échec d’initialisation WHPX avant le démarrage du noyau.
Dans les deux cas, il indique que le profil matériel WHPX n’est pas atteint.
Un arrêt en cours d’exécution reste une erreur. Le verdict QEMU et la
signature de l’hyperviseur invité restent dans les journaux.

Une valeur explicite qui contredit le profil est refusée. Une valeur
identique est acceptée. `-Accel whpx` interdit la relance TCG même si le
profil sélectionne WHPX. Les options indépendantes comme `-Fullscreen`,
`-Audio` et `-LadybirdUrl` restent utilisables. Pour les bancs A/B, omettre
`-Performance` et fixer les paramètres comme auparavant. Le contrôle
d’intégrité et de provenance Navigateur s’applique dans tous les modes.

### Démarrer avec la composition GPU (VIRGL)

Il faut un QEMU avec `virtio-gpu-gl-pci` (virglrenderer) et une sortie OpenGL (SDL ou GTK). Le noyau négocie VIRGL tout seul quand l'hôte le propose, vérifie la convention du `BLIT` par un autotest relu au pixel, puis compose les fenêtres par le GPU ; sans VIRGL, rien ne change.

```bash
qemu-system-x86_64 -m 2048 -smp 2 -serial stdio -vga none \
  -device virtio-gpu-gl-pci -display sdl,gl=on \
  -drive format=raw,file=target/x86_64-bouchaud_os/debug/bootimage-bouchaud-os.bin
```

Pour lancer aussi DOOM, qui est facultatif, le système invité doit trouver `/doom` et `/freedoom1.wad` sur un disque de runtime. Ce sont les mêmes étapes que le banc CI `tools/ci/run_gpu_composition.sh` :

```bash
tools/doom/build-linux.sh                         # Doomgeneric épinglé, Freedoom vérifié
mkdir -p target/doom-runtime/scen
cp target/doom-bouchaud/doom-bouchaud target/doom-runtime/scen/doom
cp tools/doom/wads/freedoom1.wad target/doom-runtime/scen/
chmod +x target/doom-runtime/scen/doom
echo desktop > target/doom-runtime/scen/autorun
IMAGE="$PWD/target/doom-runtime/disque.img" tools/userland/mkdisk.sh "$PWD/target/doom-runtime/scen"
qemu-system-x86_64 -m 2048 -smp 2 -serial stdio -vga none \
  -device virtio-gpu-gl-pci -display sdl,gl=on \
  -drive format=raw,file=target/x86_64-bouchaud_os/debug/bootimage-bouchaud-os.bin \
  -drive format=raw,file=target/doom-runtime/disque.img
```

Sous Windows : `.\run.ps1 -P10GPU` (et `-Doom` pour ajouter DOOM). Dans le journal, `BOUCHAUD_GPU_COMPOSITION_AUTOTEST_OK` puis `BOUCHAUD_GPU_COMPOSITION_OK` confirment le chemin GPU ; `gpu-composition off` (shell) revient à la composition processeur pour comparer.

### Image UEFI

Le noyau UEFI se compile avec :

```bash
cargo build --target targets/x86_64-bouchaud_os_uefi.json --no-default-features --features uefi-boot,reference-desktop
```

Le [banc A/B sous QEMU et OVMF](tools/ci/run_ab_rollback.sh) exerce le choix du slot, la santé et la récupération en injectant des pannes.

L’image système de laboratoire utilise le [constructeur A/B](tools/release/build_trigkey_ab_image.sh) et un ramdisk avec les services natifs. Pour les prérequis, le support autorisé et les contrôles d’identité, consulter le [guide Trigkey](docs/current/TRIGKEY_INSTALL_UPDATE.md).

## Tests

| Niveau | Quoi | Commande ou lieu |
|---|---|---|
| Gardes du dépôt | environ 190 vérifications statiques et tests rapides | `for g in tools/verifie-*.py; do python3 $g; done` |
| Émulateur | plus de 100 bancs QEMU : démarrage, mise à jour A/B, SMP, réseau, navigateur | `tools/ci/run_*.sh` |
| Capture du bureau | démarre le système, clique et photographie l'écran | `tools/ci/run_bureau_capture.sh` |
| CI GitHub | quatre contrôles obligatoires pour fusionner dans `main` | `fast-gate`, `integration-gate`, `reliability-gate`, `non-regression-gate` |
| Machine réelle | construire, signer, installer sur le Trigkey et juger la santé | `tools/lab/bplab.py deployer <commit>` ([guide](docs/current/PHYSICAL_LAB.md)) |

Un résultat vaut pour un commit et un niveau précis : un test réussi dans l'émulateur ne prouve rien sur la machine réelle. [Politique CI](docs/current/CI_AND_PROOFS.md)

## Contribuer

`main` est la version de production. Tout changement part de `main` dans une branche `features/…`, `fix/…`, `docs/…` ou `chore/…`, et revient par une pull request courte. Le détail est dans [CONTRIBUTING.md](CONTRIBUTING.md).

Le noyau est sous `src/`, la politique de mise à jour sous `system/`, les services et applications sous `userland/`, les outils sous `tools/`. [Index de la documentation](docs/current/README.md)

## Licences et attributions

Le code de Bouchaud OS est publié sous **double licence MIT ou Apache-2.0**, au choix ([`LICENSE`](LICENSE), [`LICENSE-MIT`](LICENSE-MIT), [`LICENSE-APACHE`](LICENSE-APACHE)). Cette licence ne s'applique pas aux composants tiers, qui gardent la leur :

- **Ladybird** (BSD 2-Clause), épinglé et patché, ainsi que ses dépendances (ICU, OpenSSL, Skia, HarfBuzz, FreeType…) : voir [`THIRD_PARTY_NOTICES.md`](THIRD_PARTY_NOTICES.md) et [`THIRD_PARTY_LICENSES/`](THIRD_PARTY_LICENSES/).
- **Crates Rust** du noyau (fontdue, smoltcp, wasmi, hashbrown, x86_64…) : licences permissives, recensées dans les notices.
- **Polices DejaVu** : licence Bitstream Vera / DejaVu.
- **Atelier** :
  - icônes [Lucide](https://lucide.dev) (ISC) ;
  - photographie de fond « summer 1am » de Risto Saukonpää (LGPL-3.0, KDE plasma-workspace-wallpapers) ;
  - sous-ensemble de DejaVu Sans.

  Leurs attributions et le manifeste des assets sont dans [`assets/atelier/ATTRIBUTIONS.md`](assets/atelier/ATTRIBUTIONS.md). Le logo provisoire (croissant) n'est plus affiché ; le fichier reste dans les assets.
- **BouchaudVisuels** : code repris avec l'autorisation écrite de son auteur, voir [`third_party/visuels/PROVENANCE.md`](third_party/visuels/PROVENANCE.md). **plutovg** (MIT), polices **Lato** (OFL) et **Material Icons** (Apache-2.0).
