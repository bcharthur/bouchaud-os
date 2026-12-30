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

<div align="center">
<img src="docs/current/captures/2026-12-24/bureau.webp" alt="Le bureau de Bouchaud OS">
</div>

## Un fond d'écran vivant

<div align="center">
<img src="docs/current/captures/2026-12-24/fond-vivant.webp" alt="L'eau ondule et les nuages glissent sur une photo fixe">
</div>

Ceci est une **photo fixe**, animée automatiquement : un petit réseau de neurones, calculé sur la machine, y trouve l'eau, le ciel, le feuillage et le soleil, et la carte graphique les anime à 100 images par seconde.

<sub>Extrait de six secondes, calculé sur PC par le même programme et ralenti à 25 images/s pour le web. Photo : NASA/Troy Cryder. La NASA n'est pas associée à ce projet.</sub>

## Un assistant qui reste chez vous, des applications qui demandent

<table>
<tr>
<td width="50%"><img src="docs/current/captures/2026-12-25/assistant.webp" alt="L'Assistant explique pourquoi l'ordinateur chauffe"><br><sub><b>Assistant</b> : un modèle de langage libre, calculé sur la machine. Il lit ses vraies mesures ; rien de ce qu'on lui écrit ne sort.</sub></td>
<td width="50%"><img src="docs/current/captures/2026-12-25/permission-question.webp" alt="Une application demande l'accès à la carte graphique"><br><sub><b>Permissions</b> : une application téléchargée n'a accès à rien avant votre réponse.</sub></td>
</tr>
</table>

<sub>Captures du Trigkey, 25 décembre 2026, image `d932c1eeaca5`, recadrées sur la fenêtre. L'Assistant est un petit modèle : il peut se tromper.</sub>

### L'IA observe, explique et propose. La personne décide.

L'Assistant tourne entièrement sur la machine. Il lit de vraies mesures, et peut faire ce qu'on lui demande : le son, l'écran, les applications. **Ce que le modèle écrit ne déclenche jamais rien** : seule la phrase que vous tapez compte, et le système montre la commande exacte puis attend votre clic (ouvrir une application, qui n'accorde rien, se fait sans question). Une page piégée qu'il résumerait ne peut donc pas agir à votre place. [Comment](docs/current/SECURITY_MODEL.md#quand-lassistant-agit)

### Une sécurité qui se vérifie

- **Rien par défaut** : une application téléchargée n'a ni Internet, ni vos documents, ni vos clés, avant votre réponse. Un accès retiré est coupé aussitôt, même en plein transfert.
- **Chaque application chez elle** : un dossier privé que ses voisines ne lisent pas ; Permissions montre ce qui a été utilisé ou refusé.
- **Tout est signé** : le système et les applications. Une version modifiée ne s'ouvre pas ; une version cassée laisse revenir la précédente.

### Prêt pour l'ordinateur quantique

Une conversation chiffrée peut être enregistrée aujourd'hui et ouverte dans quinze ans. Bouchaud OS échange donc ses clés avec **X25519 et ML‑KEM‑768**, et signe avec **Ed25519 et ML‑DSA‑65**, les algorithmes normalisés par le NIST : il faudrait casser les deux. Écrits ici, vérifiés contre les vecteurs du NIST et contre OpenSSL. Pas encore couverts : Nautile, le catalogue de paquets ; aucun audit extérieur.

## À quoi ça ressemble

Captures du 24 décembre 2026, prises sur le Trigkey en 1920×1080, sans retouche (images `80964ef25808` et `deebd1937f71`).

<table>
<tr>
<td width="50%"><img src="docs/current/captures/2026-12-24/activite.webp" alt="Activité"><br><sub><b>Activité</b> : processeur, carte graphique, puissance, températures.</sub></td>
<td width="50%"><img src="docs/current/captures/2026-12-24/osi.webp" alt="Tableau OSI"><br><sub><b>Tableau OSI</b> : le système couche par couche, en direct.</sub></td>
</tr>
<tr>
<td width="50%"><img src="docs/current/captures/2026-12-24/fonds.webp" alt="Fonds d'écran"><br><sub><b>Fonds d'écran</b> : images, vidéos et effets réglables.</sub></td>
<td width="50%"><img src="docs/current/captures/2026-12-24/lanceur.webp" alt="Lanceur"><br><sub><b>Lanceur</b> : toutes les applications.</sub></td>
</tr>
<tr>
<td width="50%"><img src="docs/current/captures/2026-12-24/nautile.webp" alt="Nautile"><br><sub><b>Nautile</b> : le navigateur, ici sur Wikipédia.</sub></td>
<td width="50%"><img src="docs/current/captures/2026-12-24/fichiers.webp" alt="Fichiers"><br><sub><b>Fichiers</b> : copier, coller, renommer, corbeille.</sub></td>
</tr>
<tr>
<td width="50%"><img src="docs/current/captures/2026-12-25/commande.webp" alt="Bouchaud Commande"><br><sub><b>Bouchaud Commande</b> : le terminal, en français ou avec une commande.</sub></td>
<td width="50%"><img src="docs/current/captures/2026-12-24/logiciels.webp" alt="Logiciels"><br><sub><b>Logiciels</b> : installer et ouvrir des programmes Linux et Windows.</sub></td>
</tr>
<tr>
<td width="50%"><img src="docs/current/captures/2026-12-24/usb.webp" alt="Périphériques USB"><br><sub><b>Périphériques USB</b> : les ports, ce qui est branché, les clés.</sub></td>
<td width="50%"><img src="docs/current/captures/2026-12-24/reglages.webp" alt="Réglages"><br><sub><b>Réglages</b> : version, santé, écran, son, réseau.</sub></td>
</tr>
<tr>
<td width="50%"><img src="docs/current/captures/2026-12-24/rustrover.webp" alt="RustRover"><br><sub><b>RustRover</b> : le projet Bouchaud OS, ouvert sur la machine.</sub></td>
<td width="50%"><img src="docs/current/captures/2026-12-24/doom.webp" alt="DOOM"><br><sub><b>DOOM</b> : avec les niveaux libres Freedoom.</sub></td>
</tr>
</table>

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
| Notes, Fichiers | ✅ | Machine réelle |
| Bouchaud Commande : demander en français, chercher une commande avec `/`, ouvrir ou fermer une application, interroger l'Assistant | ✅ | Machine réelle |
| Assistant en français, sans Internet une fois son modèle téléchargé (1,3 Go) | ✅ petit modèle, peut se tromper | Machine réelle |
| L'Assistant agit : « passe le bureau en mode sombre », « baisse le son », « ouvre la calculatrice » ; le système demande l'accord | ✅ | Émulateur |
| Permissions par application : réseau, documents, clés USB, carte graphique | ✅ [limites](docs/current/KNOWN_LIMITATIONS.md) | Machine réelle pour la carte graphique ; les quatre sous émulateur |
| `diagnostic` : dire en français ce qui ralentit ou chauffe | ✅ | Machine réelle |
| Applications Linux et Windows téléchargées | ⚠️ selon l'application | Machine réelle |
| RustRover, terminal, `cargo check` sur 16 cœurs | ✅ image de laboratoire | Machine réelle |
| Ethernet (environ 60 Mo/s en réseau local), HTTPS, navigateur Nautile (moteur Ladybird) | ✅ | Machine réelle |
| Vidéo YouTube | ✅ 60 à 78 images/s | Machine réelle |
| Wi-Fi WPA2 | ⚠️ connexion prouvée depuis le laboratoire, pas encore depuis les Réglages | Machine réelle |
| Bluetooth | ⚠️ recherche seule, pas d'appairage | Machine réelle |
| Son | ⚠️ entendu sur la prise jack, pas en HDMI | Machine réelle |
| Son des applications natives, mélangé, coupé application par application | ✅ pas de micro | Émulateur |
| Applications natives (`bo`) : fichiers, réseau, fenêtres, tâches, canaux, permissions, sans POSIX | ✅ [les écrire](docs/current/ECRIRE_UNE_APPLICATION.md) | Machine réelle |
| Une application tombe : le bureau reste, elle se rouvre d'un clic | ✅ | Émulateur |
| Relais : un fichier entre un téléphone et l'ordinateur, par un code à scanner | ⚠️ non chiffré, chez soi seulement ; jamais essayé avec un vrai téléphone | Machine réelle depuis un PC |
| Les applications se mettent à jour seules, et reviennent en arrière si la nouvelle version tombe | ✅ | Émulateur |
| Une clé d'éditeur volée se retire de toutes les machines | ✅ | Émulateur |
| Échange de clés et signatures qui résistent à un ordinateur quantique | ✅ [ce qui est couvert](docs/current/SECURITY_MODEL.md#face-à-un-ordinateur-quantique-bouchaud_post_quantique_v1) | Émulateur ; vrais sites depuis un PC |
| Écran en 1080p à 100 Hz natifs | ✅ automatique au démarrage | Machine réelle |
| Copies du bureau par le GPU AMD | ✅ automatiques si l'image contient le microcode AMD, sinon par le processeur | Machine réelle |
| 3D par le GPU AMD, en fenêtre : OpenGL et Vulkan | ⚠️ endurance et suites publiques de tests non jouées | Machine réelle |
| Gestion d'énergie, veille | ❌ | — |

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

[Architecture](docs/current/ARCHITECTURE_CURRENT.md) · [ABI native](docs/current/NATIVE_ABI.md) · [Écrire une application](docs/current/ECRIRE_UNE_APPLICATION.md) · [Mises à jour](docs/current/UPDATE_RECOVERY.md) · [Développer sur le Trigkey](docs/current/AUTO_DEVELOPPEMENT.md) · [Index de la documentation](docs/current/README.md) · [Contribuer](CONTRIBUTING.md) · [Méthode de travail, pour une IA](BOUCHAUD_AI_CONTEXT.md)

## Licences et attributions

Le code de Bouchaud OS est publié sous **double licence MIT ou Apache-2.0**, au choix ([`LICENSE`](LICENSE), [`LICENSE-MIT`](LICENSE-MIT), [`LICENSE-APACHE`](LICENSE-APACHE)). Cette licence ne s'applique pas aux composants tiers, qui gardent la leur :

- **Ladybird** (BSD 2-Clause), épinglé et patché, ainsi que ses dépendances (ICU, OpenSSL, Skia, HarfBuzz, FreeType…) : voir [`THIRD_PARTY_NOTICES.md`](THIRD_PARTY_NOTICES.md) et [`THIRD_PARTY_LICENSES/`](THIRD_PARTY_LICENSES/).
- **DOOM**, **frame-rust** (GPL-3.0, fond du bureau) et **VirtualGL** (wxWindows, image de laboratoire) : programmes séparés du noyau. Ce que la diffusion d'une image oblige à fournir est listé dans [`THIRD_PARTY_NOTICES.md`](THIRD_PARTY_NOTICES.md).
- **Crates Rust** du noyau (fontdue, smoltcp, hashbrown, x86_64…) : licences permissives, recensées dans les notices.
- **Modèle de vision des fonds d'écran** : EfficientViT-Seg B1 (Apache-2.0).
- **Photo des captures** : « Turn Basin and VAB at sunset », KSC-2010-5144, NASA/Troy Cryder.
- **Polices DejaVu** : licence Bitstream Vera / DejaVu.
- **Atelier** :
  - icônes [Lucide](https://lucide.dev) (ISC) ;
  - photographie de fond « summer 1am » de Risto Saukonpää (LGPL-3.0, KDE plasma-workspace-wallpapers) ;
  - sous-ensemble de DejaVu Sans.

  Leurs attributions et le manifeste des assets sont dans [`assets/atelier/ATTRIBUTIONS.md`](assets/atelier/ATTRIBUTIONS.md). Le logo provisoire (croissant) n'est plus affiché ; le fichier reste dans les assets.
- **BouchaudVisuels** : code repris avec l'autorisation écrite de son auteur, voir [`third_party/visuels/PROVENANCE.md`](third_party/visuels/PROVENANCE.md). **plutovg** (MIT), polices **Lato** (OFL) et **Material Icons** (Apache-2.0).
