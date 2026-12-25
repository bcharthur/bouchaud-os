# Construire et démarrer : options

Le démarrage simple est dans le [README](../../README.md). Ce guide couvre les profils Windows, le GPU, DOOM et l'image UEFI.

## Profil interactif Performance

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

## Démarrer avec la composition GPU (VIRGL)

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

## Assistant

`userland/apps/assistant/construit.sh DOSSIER` fabrique le moteur (llama.cpp, MIT, version épinglée ; Docker requis). `BOUCHAUD_ASSISTANT=DOSSIER` le met dans l'image. Sans lui, l'application s'ouvre et le dit. Le modèle (Luth-2-2B, Apache-2.0) n'est jamais dans l'image : l'application le télécharge et compare son empreinte à celle de l'image signée.

## Image UEFI

Le noyau UEFI se compile avec :

```bash
cargo build --target targets/x86_64-bouchaud_os_uefi.json --no-default-features --features uefi-boot,reference-desktop
```

Le [banc A/B sous QEMU et OVMF](../../tools/ci/run_ab_rollback.sh) exerce le choix du slot, la santé et la récupération en injectant des pannes.

L’image système de laboratoire utilise le [constructeur A/B](../../tools/release/build_trigkey_ab_image.sh) et un ramdisk avec les services natifs. Pour les prérequis, le support autorisé et les contrôles d’identité, consulter le [guide Trigkey](TRIGKEY_INSTALL_UPDATE.md).
