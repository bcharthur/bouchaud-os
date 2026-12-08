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

Bouchaud OS démarre sur x86_64 avec son propre noyau Rust, son ordonnanceur et ses pilotes. Son bureau Atelier accueille des applications natives et un navigateur Ladybird multiprocessus. Le projet vise une machine interactive dont on peut expliquer la latence sous charge, confiner une panne et retrouver une version saine après une mise à jour.

**Au 4 décembre 2026**, le code publié est `9549e5f1`. Une autre image, `0d1be736`, a démarré par OTA sur la clé A/B du Trigkey et satisfait les huit contrôles de santé du laboratoire. Sur cette image, Ladybird a chargé GitHub deux fois et Wikipédia trois fois. YouTube et la stabilité multi-onglets restent des obstacles à un usage quotidien. [État et niveaux de preuve](docs/current/STATUS_CURRENT.md) · [Campagnes physiques](docs/current/TRIGKEY_CAMPAIGN.md)

## L'interface Atelier

**Atelier** est le bureau de Bouchaud OS : barre haute, dock, centre de contrôle, fenêtres animées, icônes [Lucide](https://lucide.dev) et fond photographique. La marque est le nom seul (le croissant provisoire a été retiré le 10 novembre 2026) et **aucune fenêtre ne s'ouvre d'elle-même au démarrage** : ni Terminal, ni navigateur.

> **Captures du 10 novembre 2026**, branche `claude/c22-p13-p10-gpu-kernel-0y2ucg` (archivée par `archive/prune-20261117/claude/c22-p13-p10-gpu-kernel-0y2ucg`). Ce sont des **captures réelles de l'écran de l'hôte** (QEMU 8.2, `virtio-gpu-gl-pci`, sortie SDL sous Xvfb), en 1280×720, sans retouche. Le contenu des fenêtres DOOM et Mire y est **composé par le GPU de l'hôte** (VIRGL) ; le reste du bureau est peint par le processeur.

<table>
<tr>
<td width="50%"><img src="docs/current/atelier/2026-11-10/bureau.png" alt="Bureau Atelier au démarrage, sans fenêtre ouverte"></td>
<td width="50%"><img src="docs/current/atelier/2026-11-10/doom.png" alt="DOOM composé par le GPU"></td>
</tr>
<tr>
<td><sub><b>Le bureau au démarrage</b> : aucune fenêtre imposée, marque sans croissant.</sub></td>
<td><sub><b>DOOM</b> (Freedoom, processus ring 3) : sa fenêtre est une texture GPU, posée par un <code>BLIT</code> VIRGL.</sub></td>
</tr>
<tr>
<td><img src="docs/current/atelier/2026-11-10/fichiers-doom.png" alt="Fichiers et DOOM côte à côte"></td>
<td><img src="docs/current/atelier/2026-11-10/mire.png" alt="Mire de vérification au pixel"></td>
</tr>
<tr>
<td><sub><b>Fichiers</b> (application native, CPU) sous <b>DOOM</b> (GPU) : la découpe des fenêtres superposées est exacte.</sub></td>
<td><sub><b>Mire</b> : chaque pixel code sa position ; la capture décodée montre 254 934 pixels exacts, 0 faux (banc <code>run_gpu_composition.sh</code>).</sub></td>
</tr>
</table>

Captures plus anciennes (Atelier 2.0, PR #242 à #244) : [`docs/current/atelier/`](docs/current/atelier/).

---

## Ce qui existe réellement

| Couche | Fonctionnement et périmètre démontré |
|---|---|
| Noyau et CPU | Rust bare-metal, interruptions x86_64, SMP, files par CPU, affinité, migration et préemption. Les bancs distinguent détection d’une échéance, élection et reprise du fil. |
| Mémoire | Espaces virtuels par processus, ELF chargé à la demande, fork/COW et pages partagées. La carte VMA indexée traite les recouvrements par priorité d’insertion. Le noyau cible les invalidations TLB avant restitution des frames. |
| Applications | Les programmes du SDK natif utilisent des handles à droits, canaux IPC et waitsets (ABI 1.8). Une couche Linux/POSIX permet d’exécuter des ports ELF dont les processus Ladybird. La compatibilité dépend des appels système réellement implémentés. |
| Bureau et graphique | Atelier gère fenêtres, dock, Fichiers et diagnostic. Le framebuffer GOP sert le Trigkey. Sous QEMU, VIRGL sait composer des fenêtres. Le raster CPU reste essentiel, Vulkan/Venus est expérimental et le GPU AMD natif reste à développer. |
| Réseau et stockage | Ethernet, DHCP, DNS, TCP et HTTPS sont exercés sur le Web. Les pilotes couvrent notamment RTL8168, ATA, NVMe et USB. RAMFS et la persistance transactionnelle servent le bureau. Un système de fichiers disque généraliste reste à construire. |
| Sécurité et récupération | Les espaces ring 3, profils et permissions mémoire bornent les processus. Le chargeur choisit le slot, les services natifs confirment sa santé, le manifeste signé et le plancher anti-retour encadrent l’installation. Le laboratoire exerce aussi rollback, télémétrie et collecte de la boîte noire. La distribution de production a ses propres exigences de clés. |

[Architecture et chemins de code](docs/current/ARCHITECTURE_CURRENT.md) · [ABI native](docs/current/NATIVE_ABI.md) · [Architecture A/B](docs/current/UPDATE_RECOVERY.md)

## Performances mesurées

Sur le Trigkey **Ryzen 7 5800H**, la comparaison de trois chargements de Wikipédia Paris par image montre un temps système médian de WebContent de **15,7 à 9,2 s** entre `cdb228a4` et `0d1be736`. Le temps de chargement à chaud passe de 48 à 53 s, dans la variabilité observée. Sur QEMU/KVM SMP16, les optimisations de la mémoire virtuelle et des IPI font passer le coût médian par faute de **21,6 à 3,5 µs** sur les arbres du banc. Le mode x2APIC contribue à la mesure virtuelle uniquement. [Protocole, SHA et résultats](docs/current/PERF_LADYBIRD.md)

## Laboratoire physique

Le Trigkey démarre en UEFI sur USB. Le NVMe interne est protégé en écriture. Le PC de développement en Wi-Fi collecte les diagnostics du Trigkey relié en Ethernet au réseau domestique. La santé du slot, la stabilité des services, la progression de l’anneau RTL8168 et la navigation se mesurent séparément. Les extensions d’autonomie réseau et de sécurisation du miroir OTA sont en revue dans #398. [Matériel](docs/current/TRIGKEY_REFERENCE.md) · [Laboratoire](docs/current/PHYSICAL_LAB.md)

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

Sous Windows, `run.ps1` construit et lance une configuration complète, avec le bureau et le runtime Ladybird :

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
d’intégrité et de provenance Ladybird s’applique dans tous les modes.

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

## Tests et CI

Quatre checks protègent main. Sur le push du 4 décembre, huit workflows ont réussi, dont Ladybird. P13 a échoué sur un bras du banc KVM SMP4 de réveil précis. HOST vérifie le code sur l’hôte, TCG et KVM exercent des machines QEMU différentes, WHPX est le chemin Windows et PHYSICAL désigne une image démarrée sur la machine réelle. Les résultats d’un push, d’une fusion de test et d’une image de lots ont chacun leur SHA. [Politique CI](docs/current/CI_AND_PROOFS.md) · [Registre des PR](docs/current/PR_EVIDENCE_REGISTER.md)

## Travaux en cours et feuille de route

Le premier jalon consolide les Fabric CPU, mémoire, stockage, GPU, console et CI. Le second vise une navigation quotidienne et mesurable. Le bureau matériel, l’énergie et le multimédia viennent ensuite. L’ambition de différenciation porte sur la réactivité sous charge, l’autonomie et la reprise automatique. [Limites](docs/current/KNOWN_LIMITATIONS.md) · [Feuille de route](docs/current/ROADMAP_CURRENT.md)

## Se repérer et contribuer

Le noyau est sous `src/`, la politique de mise à jour sous `system/`, les services et le SDK sous `userland/`. Les bancs, constructeurs et outils de diagnostic vivent sous `tools/`. Pour une modification, partir du code du SHA visé, vérifier le contrat concerné et joindre les preuves obtenues à la PR. [Index technique](docs/current/README.md) · [Passation](BOUCHAUD_AI_CONTEXT.md)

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
