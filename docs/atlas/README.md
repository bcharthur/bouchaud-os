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
| seL4 | https://github.com/seL4/seL4 | — | GPL-2.0 (noyau) | — | ÉTUDE seulement |
| FreeBSD / OpenBSD / NetBSD | dépôts officiels | — | BSD | — | réseau, pilotes, pledge/unveil |
| COSMIC comp | https://github.com/pop-os/cosmic-comp | — | GPL-3.0 | — | ÉTUDE seulement |
| Iced | https://github.com/iced-rs/iced | — | MIT | — | candidat ADAPTER pour Atelier |
| Zen / Floorp | github.com/zen-browser/desktop, github.com/Floorp-Projects/Floorp | — | MPL-2.0 | — | ergonomie du navigateur (onglets verticaux, espaces) |
| Aster (navigateur) | https://github.com/aryan-madan/Aster | — | « other » (code fermé) | — | INSPIRATION uniquement |
| WacOS | https://gitlab.com/renzyx/WacOS | — | « WacOS Source-Available License », explicitement non open source | — | INSPIRATION visuelle uniquement ; aucun code, aucun asset |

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

## Ladybird : événements reçus par les écouteurs de `window`

Symptôme : YouTube lève `TypeError: Cannot access property "indexOf" on undefined object "Q"`
(`_onCaptureFocus`, iron-overlay Polymer). Reproduit à l'identique sous Linux avec le même
Ladybird `cdfe5f858eb5` : défaut du **moteur**, pas de Bouchaud OS.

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
