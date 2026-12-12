# Atlas des architectures de référence

Catalogue des projets externes étudiés pour Bouchaud OS. Il sert à décider vite ce qu'on
réutilise, adapte ou rejette. Ce n'est pas un rapport : une ligne par projet, une fiche
seulement quand une étude a eu lieu.

Les sources vivent **hors dépôt**, dans `~/projects/os-references/` (clones superficiels
ou partiels). Rien de ce répertoire n'entre dans Bouchaud OS sans une décision écrite ici.
Le registre des dépendances réellement incorporées reste
[DEPENDENCIES_AND_LICENSES.md](../current/DEPENDENCIES_AND_LICENSES.md) et
`THIRD_PARTY_NOTICES.md`.

## Règles de réutilisation

Bouchaud OS est sous `MIT OR Apache-2.0`. Pour chaque référence :

| Catégorie | Sens | Conditions |
|---|---|---|
| RÉUTILISER | copie de code ou d'en-têtes | licence permissive vérifiée **fichier par fichier**, notice conservée dans le fichier et dans `THIRD_PARTY_NOTICES.md`, SHA épinglé |
| ADAPTER | réécriture guidée par le code source | même vérification ; une traduction reste une œuvre dérivée |
| ÉTUDE | lecture des choix et des tests | aucun code repris ni traduit (cas de tout GPL/LGPL et des licences « source-available ») |
| INSPIRATION | visuel ou ergonomique | aucun code, aucun asset ; identité Bouchaud originale |

MPL-2.0 : copyleft **par fichier** ; un fichier repris reste MPL et doit être publié avec ses
modifications. Un dépôt public n'est pas open source par défaut.

## Catalogue

SHA = révision étudiée (clone local) ; « — » = pas encore cloné ni étudié.

| Projet | Dépôt | SHA étudié | Licence vérifiée | Statut | Fiche / décision |
|---|---|---|---|---|---|
| vibeOS | https://github.com/DimitriFourny/vibeOS | `95012b38d239` | MIT (racine, aucun en-tête contraire) ; polices OFL-1.1, vecteurs de test Apache-2.0 | ÉTUDIÉ, tests hôte joués | [vibeos.md](vibeos.md) — ADAPTER : tests d'invariants UI/WM, modèle de coupure FS, destruction itérative des canaux, retour des dalles vides |
| RedoxFS | https://gitlab.redox-os.org/redox-os/redoxfs | `581378a4d6f4` | MIT | ÉTUDIÉ (lecture) | [stockage.md](stockage.md) — REJETÉ comme FS principal (aucun flush ni barrière) ; ÉTUDE : sommes Merkle, XTS |
| vibeOS `libs/fs` (vibe-fs) | voir vibeOS | `95012b38d239` | MIT | ÉTUDIÉ | [stockage.md](stockage.md) — candidat retenu, ADAPTER en service ring 3 sous conditions |
| Impossible OS (IXFS, VFS, AHCI) | https://github.com/rizonesoft/impossible-os | `b7e7ea94d4cf` | GPL-3.0 | ÉTUDIÉ (lecture) | [stockage.md](stockage.md) — ÉTUDE uniquement |
| Linux AMDGPU / DC | https://github.com/torvalds/linux | `36727e33dc6a` | GPL-2.0 en général ; 1 437 / 1 441 fichiers de `drivers/gpu/drm/amd` sous MIT ou `GPL-2.0 OR MIT` | ÉTUDIÉ (lecture) | [amdgpu-cezanne.md](amdgpu-cezanne.md) — RÉUTILISER les en-têtes de registres MIT listés ; logique : ÉTUDE |
| Mesa RADV / `src/amd` | https://gitlab.freedesktop.org/mesa/mesa | `2fef7cf79188` | MIT (fichiers lus) | ÉTUDIÉ (lecture) | [amdgpu-cezanne.md](amdgpu-cezanne.md) — pilote Vulkan **espace utilisateur** ; cible à long terme de l'interface amdgpu |
| Redox kernel | https://gitlab.redox-os.org/redox-os/kernel | `85743b656f69` | MIT | cloné | schémas, pilotes ring 3 : à étudier quand l'IPC des pilotes deviendra le blocage |
| Asterinas | https://github.com/asterinas/asterinas | `05670033cf20` | MPL-2.0 | cloné | framekernel, confinement de l'unsafe (OSTD) : à étudier |
| Theseus | https://github.com/theseus-os/Theseus | `1fbfe567075a` | MIT (`LICENSE-MIT`) | cloné | à étudier (récupération, ressources par types) |
| Ladybird | https://github.com/LadybirdBrowser/ladybird | `cdfe5f858eb5` (épingle Bouchaud) | BSD-2-Clause | moteur intégré | défaut de royaume des événements de `window` : voir ci-dessous |
| Fuchsia (Zircon, Scenic, Starnix) | https://fuchsia.googlesource.com/fuchsia/ | — | BSD-3 / MIT / Apache selon les arbres | à cloner partiellement | handles, droits, channels |
| seL4 | https://github.com/seL4/seL4 | — | GPL-2.0 (noyau) ; bibliothèques utilisateur BSD-2-Clause | — | ÉTUDE seulement (modèle de capacités) |
| FreeBSD / OpenBSD / NetBSD | dépôts officiels | — | BSD-2 (FreeBSD `COPYRIGHT`) ; ISC (OpenBSD, majorité) ; vérifier fichier par fichier | — | voir la sélection : `snd_hda`, `amdtemp`, `iwx`/`net80211`, pledge/unveil |
| COSMIC comp | https://github.com/pop-os/cosmic-comp | — | GPL-3.0 | — | ÉTUDE seulement |
| Iced | https://github.com/iced-rs/iced | — | MIT | — | candidat ADAPTER pour Atelier |
| Zen / Floorp | github.com/zen-browser/desktop, github.com/Floorp-Projects/Floorp | — | MPL-2.0 | — | ergonomie du navigateur (onglets verticaux, espaces) |
| Aster (navigateur) | https://github.com/aryan-madan/Aster | — | « other » (code fermé) | — | INSPIRATION uniquement |
| BouchaudVisuels | https://gitlab.com/renzyx/BouchaudVisuels | — | « BouchaudVisuels Source-Available License », explicitement non open source | — | INSPIRATION visuelle uniquement ; aucun code, aucun asset |

| Haiku | https://github.com/haiku/haiku | — | MIT (très majoritaire) ; exceptions GPL par fichier (glibc…) | — | voir la sélection : HDA, paquets `hpkg`, Installer, Tracker |
| SerenityOS | https://github.com/SerenityOS/serenity | — | BSD-2-Clause | — | voir la sélection : gestionnaire de fichiers, éditeur |
| Redox installer / pkgar | https://gitlab.redox-os.org/redox-os/installer | — | MIT | — | voir la sélection : installation, paquets signés |
| smoltcp | https://github.com/smoltcp-rs/smoltcp | (Cargo.lock) | 0BSD | **déjà incorporé** | pile TCP/IP actuelle |
| fontdue, ttf-parser | crates.io | (Cargo.lock) | MIT / Apache-2.0 / Zlib | **déjà incorporés** | rastérisation des glyphes |
| rustybuzz | https://github.com/harfbuzz/rustybuzz | — | MIT | — | mise en forme du texte (portage Rust de HarfBuzz « Old MIT ») |
| tiny-skia | https://github.com/RazrFalcon/tiny-skia | — | BSD-3-Clause | — | rastériseur 2D de secours si vibe-gfx manque de tracés |
| Skia | https://github.com/google/skia | — | BSD-3-Clause | — | ÉTUDE (C++, trop lourd pour Atelier) |
| taffy | https://github.com/DioxusLabs/taffy | — | MIT | — | mise en page flexbox/grille si celle de vibe-ui ne suffit pas |
| ACPICA | https://github.com/acpica/acpica | — | double licence BSD-3 (Intel) / GPL-2.0 : on retient BSD-3 | — | interpréteur AML complet (veille, thermique) |
| rust-osdev `acpi` | https://github.com/rust-osdev/acpi | — | MIT / Apache-2.0 | — | tables ACPI en Rust `no_std`, candidat avant ACPICA |
| gVisor | https://github.com/google/gvisor | — | Apache-2.0 | — | suite de tests d'appels système Linux |
| FFmpeg | https://github.com/FFmpeg/FFmpeg | — | LGPL-2.1+ (sans `--enable-gpl`) | — | seulement en ring 3, livraison permettant la ré-édition des liens |
| dav1d, libvpx | code.videolan.org/videolan/dav1d, chromium.googlesource.com/webm/libvpx | — | BSD-2 / BSD-3 | — | décodeurs AV1 et VP9 permissifs |
| BlueZ | https://github.com/bluez/bluez | — | GPL-2.0 | — | ÉTUDE seulement |
| trouble | https://github.com/embassy-rs/trouble | — | Apache-2.0 / MIT | — | hôte Bluetooth LE `no_std` |
| FreeType | https://github.com/freetype/freetype | — | FTL ou GPL-2.0 (on retient FTL) | — | non retenu tant que fontdue suffit |
| Lucide | https://github.com/lucide-icons/lucide | — | ISC | — | jeu d'icônes principal |
| Tabler Icons | https://github.com/tabler/tabler-icons | — | MIT | — | icônes complémentaires, même grille 24 px |

## Sélection pour un ordinateur autonome (2026-12-08)

Nouvel objectif : le Trigkey démarre **sans clé USB** sur son SSD, arrive sur un bureau moderne,
enregistre des fichiers, navigue, installe des applications et se met à jour seul. Pour chaque
projet, on retient **la pièce qui comble un manque réel**. Les licences sont à revérifier **fichier
par fichier** avant toute copie (règles ci-dessus). « — » au catalogue signifie que rien n'a encore
été lu : le choix est une **sélection**, pas une étude faite.

| Domaine | Ce qu'on prend (projet → pièce) | Catégorie | Écarté | Premier livrable Bouchaud |
|---|---|---|---|---|
| Installation SSD | `installe_ssd.py` + `update-core` A/B (existant) ; Redox `installer` → config déclarative, simulation à blanc ; Haiku Installer → parcours « choisir le disque, copier, rendre amorçable » | ADAPTER / ÉTUDE | nouvel installateur à partir de zéro | profil d'installation SSD **indépendant du labo** (META conservée), qualifié sur disque virtuel NVMe QEMU, puis sauvegarde vérifiée et autorisation explicite |
| Système de fichiers | vibe-fs (copie sur écriture, fsck, horloge injectée) ; RedoxFS → chiffrement XTS, sommes Merkle | ADAPTER / ÉTUDE | RedoxFS comme FS principal (pas de barrières) | service ring 3 sur la partition STATE, coupures de courant rejouées (plan E0–E6 de [stockage.md](stockage.md)) |
| GPU AMD | Linux `amdgpu` → en-têtes de registres MIT ; Mesa RADV → cible Vulkan à long terme | RÉUTILISER / ÉTUDE | logique GPL de `amdgpu` | `gpud` en lecture seule (identité, IP discovery), rendu CPU de secours conservé |
| Graphisme 2D | **vibe-gfx** (`no_std`, sans dépendance : tracés anticrénelés, dégradés, ombres, régions) ; tiny-skia en secours | RÉUTILISER | Skia (C++), Vello (exige un GPU) | rastériseur d'Atelier sur vibe-gfx, fenêtres arrondies et ombres |
| Widgets | **vibe-ui** (mode retenu, repeint des seules régions modifiées, animations) ; taffy si besoin ; Iced → architecture « Elm » | RÉUTILISER / ÉTUDE | Iced complet (`std`, wgpu) | boîte à outils native des applications |
| Compositeur, bureau | **vibe-wm** (scène, focus, aimantation, décorations côté serveur, composition par dommages, claviers) ; Fuchsia Scenic → isolation des clients | ADAPTER / ÉTUDE | cosmic-comp (GPL-3.0) | Atelier 2 : Dock animé, barre supérieure, centre de contrôle, bureaux virtuels, recherche universelle ; identité **originale**, BouchaudVisuels et Aster en inspiration seulement |
| Terminal | **vibe-term** (parseur xterm, historique, sélection, rendu par dommages) | RÉUTILISER | portage du terminal SerenityOS | application Terminal |
| Éditeur de texte | vibe-ui `edit.rs`, vibe-text ; Haiku StyledEdit → ergonomie | RÉUTILISER / ÉTUDE | — | éditeur de documents enregistrés sur le SSD |
| Gestionnaire de fichiers | SerenityOS FileManager (BSD-2) → modèle et actions ; Haiku Tracker → requêtes par attributs | ADAPTER / ÉTUDE | — | copier, déplacer, rechercher sur vibe-fs |
| Navigateur | Navigateur (moteur, déjà intégré) ; Zen → onglets verticaux, espaces ; Aster → ergonomie | intégré / INSPIRATION | code Zen (moteur Firefox, MPL) | interface Navigateur modernisée |
| Audio | Haiku `hda` (MIT) → contrôleur et énumération des codecs ; FreeBSD `snd_hda` (BSD-2) → particularités des codecs | ADAPTER | pilote Linux (GPL) | sortie HDA sur le Trigkey (seul l'AC'97 de QEMU existe aujourd'hui) |
| Vidéo | dav1d (AV1), libvpx (VP9) en ring 3 ; FFmpeg en LGPL seulement si nécessaire | RÉUTILISER | FFmpeg compilé avec `--enable-gpl` | lecture YouTube décodée par le CPU, puis accélération VCN plus tard |
| Réseau | smoltcp (déjà intégré) ; Wi-Fi : OpenBSD `iwx`/`iwm` + `net80211` (ISC/BSD) si la puce est Intel | RÉUTILISER / ADAPTER | pilotes Wi-Fi Linux (GPL) | identifier la puce Wi-Fi du Trigkey en lecture seule, puis choisir le pilote |
| Bluetooth | trouble (hôte LE `no_std`) ; BlueZ → protocole | ADAPTER / ÉTUDE | code BlueZ (GPL) | souris et claviers BLE, après le Wi-Fi |
| Énergie | rust-osdev `acpi`, puis ACPICA (BSD-3) si l'AML du Trigkey l'exige ; FreeBSD `amdtemp` → température Zen 3 | RÉUTILISER / ADAPTER | code ACPI de Linux | veille S3/s2idle, zones thermiques, extinction (S5 existe déjà) |
| Sécurité | Fuchsia Zircon → droits des handles ; OpenBSD `pledge`/`unveil` → permissions des applications ; Asterinas OSTD → confinement de l'`unsafe` ; seL4 → modèle de capacités | ADAPTER / ÉTUDE | code du noyau seL4 (GPL) | permissions par application (fichiers, réseau) |
| Compatibilité Linux | gVisor → **suite de tests des appels système** (Apache-2.0) ; Starnix et Asterinas → structure | RÉUTILISER / ÉTUDE | — | mesure de conformité de `src/compat/linux` |
| Intelligence | **vibe-agent** (`no_std` : fournisseurs, outils, coffre à clés, sessions) | ADAPTER | — | assistant natif ; clés locales, aucune donnée envoyée sans consentement |
| Applications | Haiku `hpkg`/packagefs → activation atomique, paquets en lecture seule ; Redox `pkgar` → archive signée ed25519 | ADAPTER | — | installation et désinstallation dans STATE, signatures vérifiées comme l'OTA |
| Typographie | fontdue et ttf-parser (déjà intégrés) ; **rustybuzz** pour la mise en forme | RÉUTILISER | FreeType (inutile tant que fontdue suffit) | ligatures, crénage, texte bidirectionnel |
| Icônes | **Lucide** (ISC), Tabler en complément ; rastérisées à la construction, côté hôte | RÉUTILISER | icônes Apple, assets BouchaudVisuels | jeu d'icônes cohérent d'Atelier 2 |

Ordre imposé par l'objectif : **installation SSD autonome** → stockage persistant (vibe-fs) →
Atelier 2 (gfx/ui/wm/term) → audio HDA et vidéo → Wi-Fi → énergie → applications → assistant.

## Décisions prises (2026-12-08)

1. **Stockage généraliste** : pas d'adoption de RedoxFS. Candidat : vibe-fs, en service ring 3,
   derrière un handle `Volume` borné à une partition, montage en écriture refusé sans vidange
   réelle, essais sur images virtuelles seulement. Conditions et plan E0–E6 : [stockage.md](stockage.md).
2. **GPU AMD** : architecture « noyau minimal (BAR, MSI, DMA comptabilisé) + service `gpud` en
   ring 3 », rendu CPU conservé en secours. Premier jalon en lecture seule (identité, IP discovery).
   QEMU n'émule pas ce GPU : toute preuve sera PHYSICAL. Absence d'IOMMU : bancs GPU sur images
   qui ne montent jamais le NVMe. Détail : [amdgpu-cezanne.md](amdgpu-cezanne.md).
3. **vibeOS** : on reprend d'abord des **tests d'invariants** (zéro allocation en régime stable,
   repeint incrémental = repeint complet, coupure de courant avec réordonnancement), puis deux
   mécanismes ciblés (destruction itérative des canaux, retour des dalles vides). Rejeté : handles,
   VM, pile réseau, ABI, xtask (équivalent ou mieux déjà présent, ou spécifique arm64).

## Navigateur : événements reçus par les écouteurs de `window`

Symptôme : YouTube lève `TypeError: Cannot access property "indexOf" on undefined object "Q"`
(`_onCaptureFocus`, iron-overlay Polymer). Reproduit à l'identique sous Linux avec le même
Navigateur `cdfe5f858eb5` : défaut du **moteur**, pas de Bouchaud OS.

Cause : `invoke_event_listener` / `invoke_event_handler` (`Libraries/LibWeb/DOM/EventTarget.cpp`)
enveloppent l'événement dans le royaume de `this_value`. Pour une cible `Window`, `this_value` est
la WindowProxy, créée une fois par contexte de navigation dans le royaume du **document
about:blank initial**. Dès qu'un écouteur de `window` est appelé, l'événement natif devient un
objet d'un royaume périmé : `event instanceof Event` est faux dans la page. YouTube force ShadyDOM,
dont l'enveloppe `_.Hq(event)` choisit alors l'API « nœud » sans `path`.

Repro minimale : page HTTP, `window.addEventListener("blur", …, true)`, puis `blur()` sur un
bouton : `e instanceof Event === false`, royaume `about:blank`. Correctif essayé (prendre
`window->principal_realm()` quand la cible courante est une `Window`) : repro corrigée,
exception YouTube disparue sous Linux. Le chargement complet de YouTube n'est **pas** démontré
par ce seul correctif. Autre écart relevé : les événements `focus`/`blur` émis par `focus()` ont
`isTrusted === false` (Chrome : `true`).

Voie retenue, conforme à `tools/ladybird/patches/README.md` : défaut générique, donc proposition
en amont avec la repro ; le patch local n'est envisagé qu'en attendant, sur décision explicite.

## Méthode

Pour un chantier important : problème mesuré → deux ou trois références → lecture du vrai code et
de ses tests → décision → implémentation → invariants testés → mesure → une ligne ici. Pas
d'étude comparative pour une correction triviale.
