# Dépendances et licences

Inventaire à jour (crates Rust, Ladybird et ses dépendances, userland, assets Atelier) : [`THIRD_PARTY_NOTICES.md`](../../THIRD_PARTY_NOTICES.md). Textes intégraux : [`THIRD_PARTY_LICENSES/`](../../THIRD_PARTY_LICENSES/). Licence du code du dépôt : MIT OR Apache-2.0 ([`LICENSE`](../../LICENSE)).

Bouchaud Navigateur dérive de Ladybird, sous BSD 2-Clause au snapshot concerné.
D'autres dépendances peuvent inclure Skia, ICU, OpenSSL, HarfBuzz, FreeType et
d'autres bibliothèques.

Règles :
- conserver notices et copyrights ;
- documenter les dépendances ;
- épingler les versions importantes ;
- distinguer build et runtime ;
- ne pas présenter un moteur tiers comme from scratch.

## Inventaire du code tiers importé ou adapté

Source unique des provenances. Vérifié à chaque CI par `tools/verifie-inventaire-tiers.py` : chaque chemin listé existe, chaque texte de licence cité existe, chaque fichier d'un répertoire listé porte un `SPDX-License-Identifier`, aucun firmware binaire n'est versionné. Règle d'entrée : licence explicite et permissive (domaine public, CC0, Unlicense, 0BSD, MIT-0, MIT, ISC, BSD-2/3, Apache-2.0), vérifiée **fichier par fichier** ; une licence du pilote ne couvre jamais son firmware.

<!-- INVENTAIRE:DEBUT -->
| Composant | Source (dépôt @ commit) | SPDX | Dans le dépôt | Nature | Obligations |
|---|---|---|---|---|---|
| Pilote Wi-Fi OpenBSD `if_iwx.c` | github.com/openbsd/src @ `e0d6a1edf51b` (`sys/dev/pci/`) | ISC | `src/drivers/network/iwx/fw.rs`, `src/drivers/network/iwx/hw.rs`, `src/drivers/network/iwx/ctxt.rs`, `src/drivers/network/iwx/pilote.rs`, `src/drivers/network/iwx/cmd.rs`, `src/drivers/network/iwx/proto.rs`, `src/drivers/network/iwx/nvm.rs` | adaptation (Rust, flux et valeurs d'origine) | notice ISC conservée : `THIRD_PARTY_LICENSES/openbsd-if_iwx-ISC.txt` |
| Constantes Intel `if_iwxreg.h` | github.com/openbsd/src @ `e0d6a1edf51b` | BSD-3-Clause (option du fichier double BSD/GPLv2) | `src/drivers/network/iwx/regs.rs` | généré par `tools/iwx/genere_constantes.py` | copyright + conditions reproduits dans la documentation des binaires : `THIRD_PARTY_LICENSES/intel-iwlwifi-BSD-3-Clause.txt` ; pas d'usage du nom Intel |
| Pilote audio Haiku `hda` | github.com/haiku/haiku @ `cbe073b1d95c` (`src/add-ons/kernel/drivers/audio/hda/`) | MIT | `src/drivers/audio/hda.rs` | adaptation (Rust, flux du pilote) | notice MIT : `THIRD_PARTY_LICENSES/haiku-hda-MIT.txt` |
| vibeOS `libs/gfx` (vibe-gfx) | github.com/DimitriFourny/vibeOS @ `95012b38d239` | MIT | `third_party/vibeos/LICENSE`, `third_party/vibeos/gfx/Cargo.toml` | copie sans modification de code | licence MIT conservée dans `third_party/vibeos/LICENSE` |
| Firmware Wi-Fi Intel `iwlwifi-cc-a0-77.ucode`, et ceux des portables `iwlwifi-Qu*-77.ucode` (facultatifs) | linux-firmware (paquet `linux-firmware-intel-wireless` 20240318) | LicenseRef-Intel-iwlwifi-firmware (« Redistributable ») | **non versionné** | binaire propriétaire, chargé à l'exécution | redistribuable avec son texte de licence, sans modification ; **non couvert** par la licence du pilote ; déposé par `tools/lab/prepare-firmware-wifi-bt.py` |
| Firmware Bluetooth Intel `ibt-20-1-3.sfi`, `ibt-0040-0041.ddc` | linux-firmware (idem) | LicenseRef-Intel-ibt-firmware (« Redistributable ») | **non versionné** | binaire propriétaire | idem ; le code Linux `btintel` (GPL-2.0) n'est **pas** repris |
| glibc, libstdc++, X11, glib, D-Bus, ALSA, polices (exécution des programmes Linux téléchargés) | paquets binaires Debian listés dans `tools/release/prepare_glibc.sh` | LGPL-2.1-or-later (glibc, glib, alsa-lib, libsystemd) ; GPL-3.0 avec exception GCC Runtime ; AFL-2.1 ou GPL-2.0-or-later (D-Bus) ; MIT, BSD, FTL, Zlib, libpng (les autres) ; texte exact par paquet : LicenseRef-Debian-copyright (`copyright` du paquet) | **non versionnées**, image LAB complète seulement | bibliothèques dynamiques, non modifiées, remplaçables | sources : paquets sources Debian correspondants ; à joindre avant toute distribution publique |
| Mesa (OpenGL et Vulkan, processeur et carte AMD), chargeur Vulkan, LLVM, Z3, ICU et leurs dépendances | paquets binaires Debian listés avec leur empreinte dans `userland/apps/bopkg/opengl.liste` | MIT (Mesa, Z3) ; Apache-2.0 avec exception LLVM ; Unicode-3.0 (ICU) ; LGPL ou GPL avec exception (libelf) ; texte exact par paquet : LicenseRef-Debian-copyright | **non versionnés**, absents de l'image : téléchargés par l'utilisateur depuis Debian | bibliothèques dynamiques, non modifiées | aucune redistribution par Bouchaud OS |
| frame-rust 3.0.0 (lecteur de fonds) et ses dépendances Cargo | github.com/aliumutidiz/frame-rust @ `c355a288a0a4`, pris par `userland/apps/frame/construit.sh` | **GPL-3.0-only** ; `userland/apps/frame/` aussi | `userland/apps/frame/construit.sh`, `userland/apps/frame/src/main.rs` | source amont prise à la construction, absente du dépôt ; binaire `/usr/lib/frame/frame-fond`, programme ring 3 séparé, modifié (OpenGL, sans Pango), relié au bureau par un canal et une mémoire partagée | `THIRD_PARTY_LICENSES/frame-rust-GPL-3.0.txt` ; textes joints au binaire ; toute diffusion de l'image doit offrir la source correspondante (commit, `construit.sh`) |
| VirtualGL 3.1.5 (`libvglfaker.so`, `libdlfaker.so`) | paquet officiel github.com/VirtualGL/virtualgl, empreinte dans `tools/release/prepare_glibc.sh` | LicenseRef-wxWindows-3.1 (LGPL avec exception) | **non versionné**, image LAB complète seulement | bibliothèques dynamiques, non modifiées, chargées par `prog` pour les programmes Linux téléchargés | `THIRD_PARTY_LICENSES/virtualgl-wxWindows-3.1.txt` ; accès aux sources à joindre à toute redistribution de l'image |
| doomgeneric (moteur DOOM) | github.com/ozkl/doomgeneric @ `dcb7a8dbc7a1`, pris par `tools/doom/build-linux.sh` | **GPL-2.0** (l'ensemble lié ; l'adaptateur du dépôt reste MIT) | `tools/doom/build-linux.sh`, `tools/doom/doomgeneric_bouchaud.c` | source amont prise à la construction, absente du dépôt ; binaire `/doom`, programme ring 3 séparé | `THIRD_PARTY_LICENSES/doomgeneric-GPL-2.0.txt` ; toute diffusion de l'image doit offrir la source correspondante |
| Freedoom 0.13.0 (niveaux) | github.com/freedoom/freedoom, version `v0.13.0`, empreinte dans `tools/doom/build-linux.sh` | BSD-3-Clause | `tools/doom/build-linux.sh` | données prises à la construction, absentes du dépôt | `THIRD_PARTY_LICENSES/freedoom-BSD-3-Clause.txt` |
| Microcodes AMD `green_sardine_{sdma,ce,pfp,me,mec,rlc}.bin` | linux-firmware (`amdgpu/`) | LicenseRef-AMD-amdgpu-firmware (« Redistributable ») | **non versionné** | binaire propriétaire, vérifié et chargé par le PSP du GPU | redistribuable avec son texte de licence, sans modification ; désassemblage interdit ; déposé par `tools/lab/prepare-firmware-wifi-bt.py` |
| RustCrypto `aes` 0.8.4, `ccm` 0.5.0, `aes-kw` 0.2.1 (et `cipher`, `aead`, `ctr`, `cpufeatures`, `generic-array`, `crypto-common`, `inout` transitifs) | crates.io (versions épinglées par `Cargo.lock`) ; github.com/RustCrypto | MIT OR Apache-2.0 | `src/net/wifi/ccmp.rs` | dépendances Cargo (code non copié) | notices des crates à fournir avec les binaires ; la licence du dépôt (MIT OR Apache-2.0) est compatible |
| `ruzstd` 0.9.1 (et `twox-hash` 2.1.5 transitif) | crates.io (versions épinglées par `Cargo.lock`) ; github.com/KillingSpark/zstd-rs | MIT | `system/ramdisk-core/src/lib.rs` | dépendances Cargo (code non copié) | notices MIT à fournir avec les binaires |
<!-- INVENTAIRE:FIN -->

Les composants listés plus haut (`THIRD_PARTY_NOTICES.md` : crates Rust, Ladybird et ses dépendances, polices, assets) restent régis par ce fichier de notices ; tout nouveau code importé s'ajoute au tableau ci-dessus **dans le même commit**.
