# Développer Bouchaud OS depuis Bouchaud OS

RustRover, Rust, Cargo, Git, Node.js, Claude Code et Codex tournent sur le Trigkey, et le noyau s'y modifie, s'y compile et s'y teste. Build LAB installé (profil `lab-nvme`) uniquement : le produit ne contient rien de tout cela.

## Ce qui est en place

| Élément | Rôle | Sources |
|---|---|---|
| Volumes signés | RustRover d'un côté, Rust / Node / Claude Code / outils de l'autre, en blocs de 8 Mio, lus sur le disque à la demande (768 Mio de RAM au plus). L'index SHA-256 est compilé dans le noyau signé : un bloc non conforme n'est jamais servi. | `src/fs/volume_rr.rs`, `tools/paquets/` |
| Atelier durable | `/home/atelier` (dépôts, réglages de l'IDE, sessions) en copie sur écriture sur la partition STATE. Une coupure laisse l'ancien état entier ou le nouveau. | `src/fs/atelier.rs`, `src/fs/atelier_format.rs` |
| Cache de blocs | Les blocs des volumes restent sur STATE : RustRover s'ouvre après un redémarrage sans PC ni réseau. | `src/fs/atelier.rs` |
| Pont X11 | Fenêtre de RustRover, clavier, souris, molette, presse-papiers partagé avec le bureau. | `userland/apps/xbridge/xbridge.c` |
| Fermeture | Fermer la fenêtre ou redémarrer laisse jusqu'à 12 s à l'application pour enregistrer, puis l'arrête. Une coupure de courant perd les réglages de l'IDE modifiés depuis le dernier enregistrement (Ctrl+S), jamais le dépôt. | `src/kernel/fermeture.rs` |
| Connexions | `xdg-open` n'ouvre que les fournisseurs connus, dans un onglet du navigateur déjà connecté s'il sait le faire, sinon dans une fenêtre séparée. | `src/gui/connexion.rs` |
| Bureau en direct | Voir et piloter le Trigkey depuis le PC. | [PHYSICAL_LAB.md](PHYSICAL_LAB.md#bureau-en-direct) |

Hors du disque, donc perdus au redémarrage : les arbres `CACHEDIR.TAG` (le `target` de Cargo), `.cache` et la session du navigateur du bureau.

## Utiliser

Applications → Logiciels → RustRover, ou l'icône du dock. Dans le terminal de l'IDE, depuis `/home/atelier/bouchaud-os` :

```sh
sh tools/ci/rustrover/atelier.sh tout   # tests A/B puis noyau
claude                                  # ou codex
git push origin HEAD                    # branche de travail, jamais main
```

Connexions, une fois par machine : `claude auth login`, `gh auth login`. Les jetons sont rangés en clair dans `/home/atelier`, sur le disque interne : quiconque a la machine y a accès.

## Reconstruire les volumes

`tools/paquets/prepare_atelier_ide.sh`, puis `tools/ci/rustrover/prepare_connexion.sh`, assemblent le stage depuis les archives officielles vérifiées, `tools/paquets/volume_rustrover.py` produit les blocs et l'index. Le build lit `BO_RR_INDEX` et `BO_RR_RUST_INDEX`. Bancs : `tools/ci/run_rustrover_volume.py`, `tools/ci/run_atelier_durable.py`, `tools/ci/essai_xbridge.py`.

## État au 15 décembre 2026

Mesuré sur le Trigkey, build LAB, sauf mention contraire.

| Capacité | Niveau | Preuve |
|---|---|---|
| RustRover, dépôt, réglages et connexions après redémarrage | PHYSICAL `bd69cd05` | projet rouvert seul sans nouvelle approbation après trois redémarrages ; IDE fermé proprement en 0,7 s avant le dernier |
| Le même redémarrage sans miroir ni PC joignable | PHYSICAL `89bca9a6` | miroir arrêté, IDE ouvert depuis STATE |
| Claude Code et `gh` connectés dans le terminal de l'IDE | PHYSICAL `ddbf3353` | réponse de Claude et `gh auth status` après redémarrage |
| Tests A/B et noyau compilés sur le Trigkey | PHYSICAL `89bca9a6` | `atelier.sh tout` |
| Commit et push GitHub depuis le Trigkey | PHYSICAL | commit `90353fd4` |
| Bureau en direct | PHYSICAL `c82607a5` | 1920×1080, 16 ms en médiane, 41 ms au pire |
| Volumes à la demande | PHYSICAL `e6475b42` | 1,4 Gio occupés projet ouvert, 1 Gio rendu au système |
| Arbre du projet dans l'IDE | PHYSICAL `39ac2874` | fichiers affichés ; avant, « loading… » sans fin |
| Copier dans l'IDE, coller dans le navigateur | PHYSICAL `bd69cd05` | même en changeant aussitôt de fenêtre |
| Collage du bureau vers l'IDE, molette, accents | HOST (vrai Xvfb) | `essai_xbridge.py` ; `NOT_RUN` sur le Trigkey |
| Page de connexion dans un onglet | compilé | attend le Ladybird correspondant ; d'ici là, fenêtre séparée |
| Retour arrière A/B provoqué | `NOT_RUN` dans cette campagne | |
| Cycle complet sans PC (construction signée, OTA depuis GitHub) | `NOT_RUN` | aujourd'hui, le PC construit, signe et sert l'OTA |

Limites connues : `ps` n'affiche aucun processus dans le terminal de l'IDE ; l'IDE ne reçoit pas les notifications de changement de fichiers (`fsnotifier` ne s'exécute pas) et relit donc le disque ; les aperçus web intégrés (JCEF) sont absents ; Node tourne sans JIT (`--jitless`) pour ne pas affaiblir W^X.
