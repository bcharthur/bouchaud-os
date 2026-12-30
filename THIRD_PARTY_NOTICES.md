# Composants tiers

Le code de Bouchaud OS est publie sous licence MIT OR Apache-2.0 (`LICENSE`,
`LICENSE-MIT`, `LICENSE-APACHE`). Il incorpore les composants ci-dessous, sous
leurs licences respectives, que la licence du depot ne remplace pas.

Les textes integraux sont dans `THIRD_PARTY_LICENSES/`.

## Crates Rust du noyau (`Cargo.toml`)

Licences relevees dans le `Cargo.toml` de chaque crate, aux versions resolues
par `Cargo.lock`.

| Crate | Licence | Usage |
|---|---|---|
| fontdue 0.9 (et ttf-parser) | MIT OR Apache-2.0 OR Zlib | rasterisation des polices |
| smoltcp 0.12 | 0BSD | pile TCP/IP |
| aes 0.8, ccm 0.5, aes-kw 0.2 (RustCrypto, et leurs dependances) | MIT OR Apache-2.0 | CCMP (WPA2) et Key Wrap du Wi-Fi |
| hashbrown 0.15 | MIT OR Apache-2.0 | tables de hachage `no_std` |
| linked_list_allocator 0.10 | Apache-2.0 / MIT | tas d'amorcage |
| x86_64 0.14 | MIT / Apache-2.0 | structures du processeur |
| pic8259 0.10 | Apache-2.0 / MIT | controleur d'interruptions historique |
| bootloader 0.9, bootloader_api 0.11 | MIT / Apache-2.0 | chargeurs BIOS et UEFI ; 0.9.34 vendu dans `third_party/bootloader-0.9.34` (licences jointes) avec une seule modification : le stage 2 lit le noyau par lots de 64 secteurs |

## Incorpore aujourd'hui

| Composant | Licence | Usage |
|---|---|---|
| **Ladybird** (SHA epingle dans `third_party/UPSTREAM.md`) | **BSD 2-Clause** | moteur du navigateur Nautile (userland) ; texte dans `THIRD_PARTY_LICENSES/ladybird-BSD-2-Clause.txt` |
| DejaVu Fonts | Bitstream Vera / licence DejaVu | polices systeme |
| musl | MIT | libc du userland |
| Smooth 0.7.1, `crates/motion`, `shapes`, `compose` : ressorts, couleurs, ombre et lisere du verre, reecrits pour ce noyau | MIT OR Apache-2.0 | bureau ; `third_party/smooth/PROVENANCE.md`, texte dans `THIRD_PARTY_LICENSES/smooth-MIT.txt` |
| Smooth 0.7.1, `crates/shell` : disposition et cotes de la barre, de la carte des applications et des reglages rapides | **GPL-3.0-only**, repris avec l'accord des auteurs | bureau ; meme document, texte dans `THIRD_PARTY_LICENSES/smooth-GPL-3.0.txt` |
| Smooth 0.7.1, sources d'origine de `third_party/smooth/crates` et `userland/apps/smooth` : le programme `/bin/smooth`, separe du noyau | **GPL-3.0-only** | barre du bureau ; meme document, memes textes |
| Selawik (Microsoft), non modifiee | OFL-1.1 | police du bureau ; `THIRD_PARTY_LICENSES/selawik-OFL.txt` |
| Fluent System Icons (Microsoft) | MIT | symboles du bureau ; `THIRD_PARTY_LICENSES/fluent-system-icons-MIT.txt` |
| Qt 5.15.13 | LGPL-3.0 | ancien navigateur (userland historique, `run.ps1 -Legacy`) |
| CPython 3.12.3 | PSF-2.0 | ancien navigateur et environnement Python (userland historique) |
| QuickJS | MIT | JavaScript de l'ancien navigateur (userland historique) |
| FFmpeg 6.1.1 | LGPL-2.1+ | media (userland) |

## Programmes sous GPL et bibliotheques jointes a l'image

Ces programmes sont separes du noyau et des services : leur licence couvre leur
binaire et les sources qui le construisent, pas le reste du depot.

| Composant | Licence | Dans l'image | Texte |
|---|---|---|---|
| frame-rust 3.2.0, commit `5e1c0e58e019`, modifie (`userland/apps/frame/`) | **GPL-3.0-only** | `/usr/lib/frame/{frame-ui,frame-fond,frame-tools}`, si `BOUCHAUD_FRAME` est donne a l'assemblage | `THIRD_PARTY_LICENSES/frame-rust-GPL-3.0.txt` |
| ses 259 paquets Cargo (dont 11 du portage et de frame-rust) | permissives, sauf Symphonia 0.5.5 (10 paquets) : **MPL-2.0** | lies dans ces programmes | recueillis par `construit.sh` dans `/usr/lib/frame/licences/` (5 paquets n'en publient aucun : dasp_sample, profiling, rquickjs-core, rquickjs-sys, spirv) ; `THIRD_PARTY_LICENSES/symphonia-MPL-2.0.txt` |
| mpv 0.40.0, FFmpeg 7.1.1, libplacebo 7.349.0, non modifies, construits sans leurs parties GPL (`userland/apps/frame/mpv.sh`) | **LGPL-2.1+** | `/usr/lib/frame/libmpv.so.2`, remplacable | `THIRD_PARTY_LICENSES/LGPL-2.1.txt`, `mpv-Copyright.txt` |
| EfficientViT-Seg B1, `efficientvit_seg_b1_ade20k` (MIT Han Lab), poids convertis en entiers par `userland/apps/frame/vision/exporte.py` ; entraine sur ADE20K, dont les images ne sont pas distribuees | Apache-2.0 | `/usr/lib/frame/vision.bin` | `THIRD_PARTY_LICENSES/efficientvit-Apache-2.0.txt` |
| « Cosmic Cliffs », NASA `carina_nebula` : NASA, ESA, CSA, STScI | libre d'usage, source a citer | `/usr/lib/frame/fonds/carene/`, recadree et animee | `userland/apps/frame/README.md` |
| doomgeneric, commit `dcb7a8dbc7a1`, lie a l'adaptateur `tools/doom/` du depot (MIT) | **GPL-2.0** | `/doom` | `THIRD_PARTY_LICENSES/doomgeneric-GPL-2.0.txt` |
| Freedoom 0.13.0 (niveaux) | BSD-3-Clause | `/freedoom1.wad` | `THIRD_PARTY_LICENSES/freedoom-BSD-3-Clause.txt` |
| VirtualGL 3.1.5 (`libvglfaker.so`, `libdlfaker.so`), non modifie | wxWindows Library Licence 3.1 (LGPL avec exception) | image LAB complete seulement | `THIRD_PARTY_LICENSES/virtualgl-wxWindows-3.1.txt` |
| glibc et bibliotheques Debian, non modifiees | selon le paquet (LGPL, GPL avec exception, MIT, BSD...) | image LAB complete seulement | `copyright` de chaque paquet, dans `/usr/share/licences/debian/` |

## Ce que la diffusion d'une image oblige a fournir

Lecture des licences par le projet, pas un avis juridique. Vaut des qu'une image
est remise a quelqu'un ; construire et utiliser la sienne n'oblige a rien.

1. **Les textes.** L'assemblage les met dans `/usr/share/licences/`.
2. **Les sources de frame-rust et de `/doom`** (GPL) : le commit d'amont, les
   modifications et les scripts de construction (`userland/apps/frame/`,
   `tools/doom/`), au meme endroit que l'image, ou par une offre ecrite valable
   trois ans. Pour frame-rust, aussi les sources de ses paquets Cargo, aux
   versions du `Cargo.lock` construit : **a archiver, pas encore fait**.
3. **Les sources des bibliotheques LGPL et MPL** (glibc, glib, VirtualGL, Symphonia, mpv, FFmpeg, libplacebo) :
   les paquets sources des versions livrees (`paquets.txt`). **Pas encore fait.**
4. **GPL-3.0, article 6** : si l'image est remise avec un appareil grand public,
   les informations pour y installer une version modifiee de `frame-fond`. Le
   fond se charge depuis une image signee : **a examiner** avant une telle vente.

Tant que les points 2 et 3 ne sont pas prets, ne pas publier d'image contenant ces
composants. Sans `BOUCHAUD_FRAME` ni `BO_LAB_COMPLET=1`, il reste `/doom`.

**Deja diffuse** : le depot est public et `userland.yml` y publie `userland.img`,
qui contient Qt 5.15.13 (LGPL-3.0) et FFmpeg 6.1.1 (LGPL-2.1+). Les points 1 et 3
s'y appliquent des maintenant et ne sont pas remplis.

## Pilotes adaptes

| Composant | Licence | Usage |
|---|---|---|
| OpenBSD `sys/dev/pci/if_iwx.c` (genua gmbh, Fixup Software, Stefan Sperling) et `if_iwxreg.h` (Intel Corporation, option BSD-3-Clause du fichier double BSD/GPLv2) | ISC (`if_iwx.c`) ; BSD-3-Clause (`if_iwxreg.h`) | demarrage du Wi-Fi Intel AX200 : analyse du firmware, reveil de la carte, context info, constantes (generees) ; reecrits en Rust (`src/drivers/network/iwx/`) ; firmwares Intel non versionnes |
| Haiku `hda` (`src/add-ons/kernel/drivers/audio/hda/`, Copyright 2007-2012 Haiku, Inc. ; Ithamar Adema, Axel Doerfler) | MIT | deroulement du pilote Intel HDA (CORB/RIRB, enumeration des widgets, chemin DAC -> broche, flux cyclique) reecrit en Rust dans `src/drivers/audio/hda.rs` ; aucun code copie tel quel |

## Assets du bureau Atelier (sur `main` depuis les PR #242 à #244)

| Composant | Licence | Usage |
|---|---|---|
| Lucide (icones) | ISC, texte dans [`assets/atelier/sources/lucide/LICENSE`](assets/atelier/sources/lucide/LICENSE) | glyphes des icones du bureau |
| « summer 1am », Risto Saukonpaa (KDE plasma-workspace-wallpapers) | LGPL-3.0, texte dans [`assets/atelier/sources/fond/LICENSE-LGPL-3.0.txt`](assets/atelier/sources/fond/LICENSE-LGPL-3.0.txt) (GPL-3.0 jointe) | fond d'ecran, recadre par la fabrique d'assets |

Provenance et manifeste : [`assets/atelier/ATTRIBUTIONS.md`](assets/atelier/ATTRIBUTIONS.md). Le logo Bouchaud OS est provisoire.

## Dans une PR ouverte, pas encore sur `main`

| Composant | Licence | Usage |
|---|---|---|
| Sous-ensemble de DejaVu Sans | Bitstream Vera / licence DejaVu | police du bureau prechargee (PR #247) |

## Dependances de Ladybird

| Composant | Licence | Statut |
|---|---|---|
| ICU 78.3 | Unicode-3.0 | requis par LibUnicode (donc par LibJS) |
| OpenSSL 3.6.3 | Apache-2.0 | requis par LibCrypto (liaison publique) |
| libtommath 1.3.0 | Unlicense / dual | BigInt |
| simdjson 4.6.4 | Apache-2.0 | `JSON.parse` |
| fast-float 8.2.10 | Apache-2.0 / MIT / BSL-1.0 | conversion numerique |
| fmt 12.2.0 | MIT | formatage |
| mimalloc 2.2.7 | MIT | allocateur (peut etre evite) |
| Skia 148 | BSD-3-Clause | LibGfx — a partir de M6 |
| HarfBuzz 10.2.0 | MIT (old) | mise en forme du texte |
| FreeType 2.13.3 | FTL ou GPL-2.0 | rasterisation des glyphes |
| curl 8.21.0 | curl (type MIT) | RequestServer, si voie 1 |

Cette liste suit `vcpkg.json` d'upstream au SHA `cdfe5f8`. Elle doit etre
reverifiee a chaque montee de SHA : c'est une etape du travail de
synchronisation, pas une formalite.

## Regles

1. **Les notices de copyright ne sont jamais retirees** d'un fichier repris de
   Ladybird ou d'ailleurs, meme modifie.
2. Un fichier repris puis modifie porte la notice d'origine **et** la mention de
   la modification.
3. Tout nouveau composant tiers arrive avec son texte de licence dans
   `THIRD_PARTY_LICENSES/` **dans la meme PR**. Une PR qui ajoute une dependance
   sans sa licence n'est pas acceptable.
4. LGPL (Qt, FFmpeg) impose de permettre le remplacement de la bibliotheque. La
   forme actuelle — bibliotheques statiques dans une image — demande un examen
   qui n'a pas encore ete fait. **Point ouvert, a traiter avant toute
   distribution binaire hors developpement.**

## Points ouverts

1. **LGPL et image statique.** La compatibilite LGPL de l'image userland
   statique (Qt, FFmpeg) n'est pas tranchee. Elle ne bloque pas le developpement
   mais doit l'etre avant toute distribution binaire.
2. **`LICENSE-APACHE`** est le texte officiel, copie tel quel depuis
   <https://www.apache.org/licenses/LICENSE-2.0.txt> (SHA-256
   `cfc7749b96f63bd31c3c42b5c471bf756814053e847c10f3eb003417bc523d30`).
