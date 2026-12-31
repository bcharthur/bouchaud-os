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

[Vision](docs/VISION.md) · [État détaillé](docs/current/STATUS_CURRENT.md) · [Ce qui manque](docs/current/KNOWN_LIMITATIONS.md) · [Feuille de route](docs/current/ROADMAP_CURRENT.md)

<div align="center">
<img src="docs/current/captures/2026-12-30/bureau.webp" alt="Le bureau de Bouchaud OS : fond animé, widgets et barre en verre">
</div>

## L'idée

> Un ordinateur qui fonctionne, qui s'explique et qui ne surprend jamais son utilisateur.

Sur un système ordinaire, une application agit avec tous vos droits : personne ne peut dire après coup pourquoi un fichier a changé. Ici, une application native ne peut rien faire sans une poignée que le noyau lui a remise, avec votre accord. Chaque action a donc un auteur. [Où va le projet, et ce qui lui manque](docs/VISION.md)

## L'IA observe, explique et propose. La personne décide.

<table>
<tr>
<td width="50%"><img src="docs/current/captures/2026-12-30/chauffe.webp" alt="Elle mesure avant de répondre"><br><sub><b>Elle mesure avant de répondre</b> : « Pourquoi mon ordinateur chauffe ? » reçoit les vrais chiffres de la machine, relevés à l’instant.</sub></td>
<td width="50%"><img src="docs/current/captures/2026-12-30/assistant.webp" alt="Elle demande avant d’agir"><br><sub><b>Elle demande avant d’agir</b> : la phrase que vous avez écrite, la commande exacte, et rien ne change avant votre clic.</sub></td>
</tr>
</table>

L'Assistant tourne entièrement sur la machine : rien de ce qu'on lui écrit n'en sort. **Ce que le modèle écrit ne déclenche jamais rien.** Seule la phrase que vous tapez compte, et le système montre la commande puis attend votre clic (ouvrir une application, qui n'accorde rien, se fait sans question). Une page piégée qu'il résumerait ne peut donc pas agir à votre place. C'est un petit modèle : il peut se tromper. [Comment](docs/current/SECURITY_MODEL.md#quand-lassistant-agit)

## Une sécurité qui se voit

<table>
<tr>
<td width="50%"><img src="docs/current/captures/2026-12-30/permissions.webp" alt="Permissions"><br><sub><b>Permissions</b> : ce que chaque application a le droit de faire, ce qu’elle a utilisé, et un bouton pour effacer ses données.</sub></td>
<td width="50%"><img src="docs/current/captures/2026-12-30/relais.webp" alt="Relais"><br><sub><b>Relais</b> : un fichier entre le téléphone et l’ordinateur, par un code à scanner. L’écran dit aussi ce qui n’est pas protégé.</sub></td>
</tr>
</table>

- **Rien par défaut** : une application téléchargée n'a ni Internet, ni vos documents, ni vos clés, avant votre réponse. Un accès retiré est coupé aussitôt, même en plein transfert.
- **Chaque application native chez elle** : un dossier privé que ses voisines ne lisent pas.
- **Tout est signé** : le système et les applications. Une version modifiée ne s'ouvre pas ; une version qui tombe laisse revenir la précédente ; une clé d'éditeur volée se retire de toutes les machines.

## Prêt pour l'ordinateur quantique

Une conversation chiffrée peut être enregistrée aujourd'hui et ouverte dans quinze ans. Bouchaud OS échange donc ses clés avec **X25519 et ML‑KEM‑768**, et signe avec **Ed25519 et ML‑DSA‑65**, les algorithmes normalisés par le NIST : il faudrait casser les deux.

| | Classique | Post-quantique |
|---|---|---|
| Connexions du système et des applications natives | X25519 | ML‑KEM‑768 |
| Mises à jour du système | Ed25519 | ML‑DSA‑65 |
| Applications | Ed25519 | ML‑DSA‑65, si leur éditeur le choisit |
| Nautile | oui | non mesuré |
| Catalogue de paquets | Ed25519 | pas encore |

Écrits ici, vérifiés contre les vecteurs du NIST et contre OpenSSL. Aucun audit extérieur. [Ce qui est couvert](docs/current/SECURITY_MODEL.md#face-à-un-ordinateur-quantique-bouchaud_post_quantique_v1)

## Écrire une application, sans POSIX

```rust
let mut site = bo::Site::vers("api.exemple.org:443")?;     // la personne est interrogée la première fois
let page = site.lis("/previsions")?;                       // chiffré, certificat vérifié
bo::Folder::prive()?.remplace("previsions", &page.corps)?; // dossier que les autres ne voient pas
```

Fichiers, réseau, fenêtres, tâches, canaux, son et permissions passent par la bibliothèque `bo`. L'application est un seul fichier signé, qui se met à jour seul. Carnet, Météo, Minuteur et Relais sont écrits ainsi. [Le guide](docs/current/ECRIRE_UNE_APPLICATION.md)

## À quoi ça ressemble

<table>
<tr>
<td width="50%"><img src="docs/current/captures/2026-12-30/clair.webp" alt="Apparence claire"><br><sub><b>Apparence claire</b> : le même bureau ; la couleur suit le fond d’écran, ou se choisit.</sub></td>
<td width="50%"><img src="docs/current/captures/2026-12-30/lanceur.webp" alt="Lanceur"><br><sub><b>Lanceur</b> : toutes les applications, et une recherche.</sub></td>
</tr>
<tr>
<td width="50%"><img src="docs/current/captures/2026-12-30/activite.webp" alt="Activité"><br><sub><b>Activité</b> : processeur, carte graphique, puissance, températures.</sub></td>
<td width="50%"><img src="docs/current/captures/2026-12-30/osi.webp" alt="Tableau OSI"><br><sub><b>Tableau OSI</b> : le système couche par couche, en direct.</sub></td>
</tr>
<tr>
<td width="50%"><img src="docs/current/captures/2026-12-30/nautile.webp" alt="Nautile"><br><sub><b>Nautile</b> : le navigateur, sur le moteur Ladybird.</sub></td>
<td width="50%"><img src="docs/current/captures/2026-12-30/fichiers.webp" alt="Fichiers"><br><sub><b>Fichiers</b> : copier, coller, renommer, corbeille.</sub></td>
</tr>
<tr>
<td width="50%"><img src="docs/current/captures/2026-12-30/meteo.webp" alt="Météo"><br><sub><b>Météo</b> : application native ; n’envoie que la ville choisie.</sub></td>
<td width="50%"><img src="docs/current/captures/2026-12-30/minuteur.webp" alt="Minuteur"><br><sub><b>Minuteur</b> : application native, avec sa sonnerie.</sub></td>
</tr>
<tr>
<td width="50%"><img src="docs/current/captures/2026-12-30/personnalisation.webp" alt="Personnalisation"><br><sub><b>Personnalisation</b> : verre, mouvement, couleur, barre.</sub></td>
<td width="50%"><img src="docs/current/captures/2026-12-30/fonds.webp" alt="Fonds d’écran"><br><sub><b>Fonds d’écran</b> : images, vidéos et effets réglables.</sub></td>
</tr>
<tr>
<td width="50%"><img src="docs/current/captures/2026-12-30/commande.webp" alt="Bouchaud Commande"><br><sub><b>Bouchaud Commande</b> : le terminal, en français ou avec une commande.</sub></td>
<td width="50%"><img src="docs/current/captures/2026-12-30/logiciels.webp" alt="Logiciels"><br><sub><b>Logiciels</b> : installer et ouvrir des programmes Linux et Windows.</sub></td>
</tr>
<tr>
<td width="50%"><img src="docs/current/captures/2026-12-30/reglages.webp" alt="Réglages"><br><sub><b>Réglages</b> : version, santé, écran, son, réseau.</sub></td>
<td width="50%"><img src="docs/current/captures/2026-12-30/usb.webp" alt="Périphériques USB"><br><sub><b>Périphériques USB</b> : les ports, ce qui est branché, les clés.</sub></td>
</tr>
</table>

<sub>Captures du Trigkey, 30 décembre 2026, image `352d014a1017`, recadrées ; le nom du réseau Wi‑Fi est masqué. Fond d'écran importé par la personne, non fourni avec Bouchaud OS.</sub>

<table>
<tr>
<td width="50%"><img src="docs/current/captures/2026-12-24/rustrover.webp" alt="RustRover"><br><sub><b>RustRover</b> : le projet Bouchaud OS, ouvert sur la machine (24 décembre).</sub></td>
<td width="50%"><img src="docs/current/captures/2026-12-24/doom.webp" alt="DOOM"><br><sub><b>DOOM</b> : avec les niveaux libres Freedoom (24 décembre).</sub></td>
</tr>
</table>

### Un fond d'écran vivant

<div align="center">
<img src="docs/current/captures/2026-12-24/fond-vivant.webp" alt="L'eau ondule et les nuages glissent sur une photo fixe">
</div>

Ceci est une **photo fixe**, animée automatiquement : un petit réseau de neurones, calculé sur la machine, y trouve l'eau, le ciel, le feuillage et le soleil, et la carte graphique les anime à 100 images par seconde. Les vidéos passent aussi, à la cadence de l'écran.

<sub>Extrait de six secondes, calculé sur PC par le même programme et ralenti à 25 images/s pour le web. Photo : NASA/Troy Cryder. La NASA n'est pas associée à ce projet.</sub>

## Ce qui marche

| Fonction | État | Vérifié sur |
|---|---|---|
| Démarrage sur SSD, mise à jour A/B à distance | ✅ | Machine réelle |
| Installation depuis une clé USB | ✅ | Machine réelle ; rejouée sous émulateur |
| Retour arrière après une mise à jour cassée | ⚠️ pas rejoué sur SSD | Émulateur |
| Bureau, fenêtres, dock, clavier, souris | ✅ | Machine réelle |
| Fond d'écran animé dès la première image, effets automatiques | ✅ 100 images/s | Machine réelle |
| Mesures : températures, fréquences, puissance, carte graphique | ✅ AMD Cezanne seulement | Machine réelle |
| Les mêmes mesures en JSON (`/proc/bouchaud/metrics.json`), pour un outil ou une IA | ✅ | Machine réelle |
| Clés USB : branchement annoncé, ouvrir, écrire, éjecter, formater | ✅ FAT32 | Machine réelle |
| Sauvegarder Documents et Images sur une clé USB, en gardant les anciennes versions | ✅ à la demande | Émulateur |
| Notes, Fichiers | ✅ | Machine réelle |
| Bouchaud Commande : demander en français, chercher une commande avec `/`, ouvrir ou fermer une application, interroger l'Assistant | ✅ | Machine réelle |
| Assistant en français, sans Internet une fois son modèle téléchargé (1,3 Go) | ✅ petit modèle, peut se tromper | Machine réelle |
| L'Assistant agit : « passe le bureau en mode sombre », « baisse le son », « ouvre la calculatrice » ; le système demande l'accord | ✅ | Machine réelle pour l'apparence, émulateur pour le reste |
| Loupe d'écran de 125 à 400 % et contraste renforcé, dans toutes les applications | ✅ | Émulateur |
| Permissions par application : réseau, documents, clés USB, carte graphique | ✅ [limites](docs/current/KNOWN_LIMITATIONS.md) | Machine réelle pour la carte graphique ; les quatre sous émulateur |
| `diagnostic` : dire en français ce qui ralentit ou chauffe | ✅ | Machine réelle |
| Applications Linux et Windows téléchargées | ⚠️ selon l'application | Machine réelle |
| RustRover, terminal, `cargo check` sur 16 cœurs | ✅ image de laboratoire | Machine réelle |
| Ethernet (environ 60 Mo/s en réseau local), HTTPS, navigateur Nautile (moteur Ladybird) | ✅ | Machine réelle |
| Vidéo YouTube | ✅ 60 à 78 images/s | Machine réelle |
| Wi-Fi WPA2 | ⚠️ connexion prouvée depuis le laboratoire, pas encore depuis les Réglages | Machine réelle |
| Bluetooth, hors du noyau | ⚠️ recherche sur machine réelle ; clavier et enceinte avec des appareils simulés | Machine réelle / QEMU |
| Son | ⚠️ entendu sur la prise jack, pas en HDMI | Machine réelle |
| Son des applications natives, mélangé, coupé application par application | ✅ pas de micro | Machine réelle pour la lecture, émulateur pour le mélange |
| Applications natives (`bo`) : fichiers, réseau, fenêtres, tâches, canaux, permissions, sans POSIX | ✅ [les écrire](docs/current/ECRIRE_UNE_APPLICATION.md) | Machine réelle |
| Une application tombe : le bureau reste, elle se rouvre d'un clic | ✅ | Émulateur |
| Le bureau tombe : il revient dans la seconde, les applications restent ouvertes | ✅ | Machine réelle |
| Bureau, Wi-Fi et Bluetooth hors du noyau | ✅ La pile réseau y est encore | Machine réelle |
| Lecture des appareils USB hors du noyau | ✅ Le contrôleur et les disques restent au noyau | QEMU |
| Relais : un fichier entre un téléphone et l'ordinateur, par un code à scanner | ⚠️ non chiffré, chez soi seulement ; jamais essayé avec un vrai téléphone | Machine réelle depuis un PC |
| Les applications se mettent à jour seules, et reviennent en arrière si la nouvelle version tombe | ✅ | Émulateur |
| Versions d'avant de vos fichiers, et « Remettre à sa place » | ✅ [comment](docs/current/STOCKAGE_S1.md#5-les-versions-davant-bouchaud_avant_v1) | Émulateur |
| Mot de passe à l'ouverture, fichiers illisibles sans lui | ⚠️ à activer dans les Réglages ; réglages et mots de passe Wi‑Fi restent en clair | Émulateur |
| Une clé d'éditeur volée se retire de toutes les machines | ✅ | Émulateur |
| Échange de clés et signatures qui résistent à un ordinateur quantique | ✅ [ce qui est couvert](docs/current/SECURITY_MODEL.md#face-à-un-ordinateur-quantique-bouchaud_post_quantique_v1) | Machine réelle pour les connexions, émulateur pour les signatures |
| Écran en 1080p à 100 Hz natifs | ✅ automatique au démarrage | Machine réelle |
| Copies du bureau par le GPU AMD | ✅ automatiques si l'image contient le microcode AMD, sinon par le processeur | Machine réelle |
| 3D par le GPU AMD, en fenêtre : OpenGL et Vulkan | ⚠️ endurance et suites publiques de tests non jouées | Machine réelle |
| Ordinateur portable : batterie, autonomie, chargeur, capot, bouton de marche, pavé tactile | ✅ [ce qui est lu](docs/current/MATERIEL.md) | Émulateur ; aucun vrai portable essayé |
| Mise en veille : applications gelées, écran éteint, réveil au clavier ou à la souris | ✅ à la demande ou après un délai. Le processeur ralentit mais la mémoire reste alimentée | Émulateur |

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

## Ce qui manque encore

Le plus important, sans détour : le nouveau stockage n'est prouvé que dans l'émulateur, le bureau et les pilotes tournent encore dans le noyau, et une seule machine réelle est qualifiée. [La liste complète](docs/VISION.md#ce-qui-manque-du-plus-grave-au-moins-grave)

Aucune version stable n'est publiée à ce jour : [ce qui reste à prouver](docs/current/STATUS_CURRENT.md#où-en-est-la-stabilisation). Un résultat vaut pour un commit et un niveau précis. [Politique CI](docs/current/CI_AND_PROOFS.md)

## En savoir plus

[Architecture](docs/current/ARCHITECTURE_CURRENT.md) · [ABI native](docs/current/NATIVE_ABI.md) · [Écrire une application](docs/current/ECRIRE_UNE_APPLICATION.md) · [Mises à jour](docs/current/UPDATE_RECOVERY.md) · [Développer sur le Trigkey](docs/current/AUTO_DEVELOPPEMENT.md) · [Index de la documentation](docs/current/README.md) · [Contribuer](CONTRIBUTING.md) · [Méthode de travail, pour une IA](BOUCHAUD_AI_CONTEXT.md)

## Licences et attributions

Le code de Bouchaud OS est publié sous **double licence MIT ou Apache-2.0**, au choix ([`LICENSE`](LICENSE), [`LICENSE-MIT`](LICENSE-MIT), [`LICENSE-APACHE`](LICENSE-APACHE)). Cette licence ne s'applique pas aux composants tiers, qui gardent la leur :

- **Ladybird** (BSD 2-Clause), épinglé et patché, ainsi que ses dépendances (ICU, OpenSSL, Skia, HarfBuzz, FreeType…) : voir [`THIRD_PARTY_NOTICES.md`](THIRD_PARTY_NOTICES.md) et [`THIRD_PARTY_LICENSES/`](THIRD_PARTY_LICENSES/).
- **DOOM**, **frame-rust** (GPL-3.0, fond du bureau) et **VirtualGL** (wxWindows, image de laboratoire) : programmes séparés du noyau. Ce que la diffusion d'une image oblige à fournir est listé dans [`THIRD_PARTY_NOTICES.md`](THIRD_PARTY_NOTICES.md).
- **Crates Rust** du noyau (fontdue, smoltcp, hashbrown, x86_64…) : licences permissives, recensées dans les notices.
- **Modèle de vision des fonds d'écran** : EfficientViT-Seg B1 (Apache-2.0).
- **Photo du fond vivant** : « Turn Basin and VAB at sunset », KSC-2010-5144, NASA/Troy Cryder.
- **Polices DejaVu** : licence Bitstream Vera / DejaVu.
- **Atelier** :
  - icônes [Lucide](https://lucide.dev) (ISC) ;
  - photographie de fond « summer 1am » de Risto Saukonpää (LGPL-3.0, KDE plasma-workspace-wallpapers) ;
  - sous-ensemble de DejaVu Sans.

  Leurs attributions et le manifeste des assets sont dans [`assets/atelier/ATTRIBUTIONS.md`](assets/atelier/ATTRIBUTIONS.md). Le logo provisoire (croissant) n'est plus affiché ; le fichier reste dans les assets.
- **BouchaudVisuels** : code repris avec l'autorisation écrite de son auteur, voir [`third_party/visuels/PROVENANCE.md`](third_party/visuels/PROVENANCE.md). **plutovg** (MIT), polices **Lato** (OFL) et **Material Icons** (Apache-2.0).
