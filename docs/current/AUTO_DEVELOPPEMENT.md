# Développer Bouchaud OS depuis Bouchaud OS

RustRover, Rust, Cargo, Git, Node.js, Claude Code et Codex tournent sur le Trigkey, et le noyau s'y modifie, s'y compile et s'y teste. Build LAB installé (profil `lab-nvme`) uniquement : le produit ne contient rien de tout cela.

## Ce qui est en place

| Élément | Rôle | Sources |
|---|---|---|
| Volumes signés | RustRover, puis Rust / Node / outils du terminal, puis Claude Code, en blocs de 8 Mio, lus sur le disque à la demande (768 Mio de RAM au plus). L'index SHA-256 est compilé dans le noyau signé : un bloc non conforme n'est jamais servi. | `src/fs/volume_rr.rs`, `tools/paquets/` |
| Volume « outils » | Claude Code et ses outils de terminal (Python, pip, curl, cc, make, patch, ssh : `tools/paquets/prepare_outils_terminal.sh`, banc `tools/ci/run_outils_terminal.sh`), seul volume qui se met à jour sans refaire l'image : son index est signé (Ed25519, clé que le système reconnaît déjà). | `src/fs/outils_index.rs`, `src/fs/volume_rr.rs` |
| Atelier durable | `/home/atelier` (dépôts, réglages de l'IDE, sessions) en copie sur écriture sur la partition STATE. Une coupure laisse l'ancien état entier ou le nouveau. | `src/fs/atelier.rs`, `src/fs/atelier_format.rs` |
| Cache de blocs | Les blocs des volumes restent sur STATE : RustRover s'ouvre après un redémarrage sans PC ni réseau. | `src/fs/atelier.rs` |
| Pont X11 | Fenêtre de RustRover, clavier, souris, molette, presse-papiers partagé avec le bureau. | `userland/apps/xbridge/xbridge.c` |
| Fermeture | Fermer la fenêtre ou redémarrer laisse jusqu'à 12 s à l'application pour enregistrer, puis l'arrête. Une coupure de courant perd les réglages de l'IDE modifiés depuis le dernier enregistrement (Ctrl+S), jamais le dépôt. | `src/kernel/fermeture.rs` |
| Connexions | `xdg-open` n'ouvre que les fournisseurs connus, dans un onglet du navigateur déjà connecté s'il sait le faire, sinon dans une fenêtre séparée. | `src/gui/connexion.rs` |
| Bureau en direct | Voir et piloter le Trigkey depuis le PC. | [PHYSICAL_LAB.md](PHYSICAL_LAB.md#bureau-en-direct) |

Le `target` de Cargo (arbre `CACHEDIR.TAG`) est gardé sur STATE dans la limite d'un huitième de la RAM (1 Gio au plus) pour l'ensemble des arbres étiquetés, car tout l'atelier est relu en mémoire au montage ; au-delà, l'arbre entier reste hors du disque. Hors du disque, donc perdus au redémarrage : `.cache` et la session du navigateur du bureau.

## Utiliser

Applications → Logiciels → RustRover, ou l'icône du dock. Dans le terminal de l'IDE, depuis `/home/atelier/bouchaud-os` :

```sh
sh tools/ci/rustrover/atelier.sh tout   # tests A/B puis noyau
claude                                  # ou codex
git push origin HEAD                    # branche de travail, jamais main
```

Connexions, une fois par machine : `claude auth login`, `gh auth login`. Les jetons sont rangés en clair dans `/home/atelier`, sur le disque interne (non chiffré) : quiconque a la machine y a accès. La persistance écrit ces fichiers en 0600 (dossiers 0700) quel que soit leur mode, et n'écrit jamais `.git-credentials` ni `.netrc`. Avant de confier la machine : `sh tools/ci/rustrover/oublie_connexions.sh`.

## Mettre à jour Claude Code

Sur le PC, sans nouvelle image ni redémarrage imposé :

```sh
python3 tools/lab/bplab.py outils --base STAGE            # la version stable d'Anthropic
python3 tools/lab/bplab.py outils --base STAGE --version 2.1.352
```

La commande vérifie la signature du manifeste publié par Anthropic et l'empreinte du binaire (`tools/paquets/claude_officiel.py`), l'essaie dans une machine virtuelle (`tools/ci/run_claude_natif.sh`), signe l'index et le publie sur le miroir. Le Trigkey le consulte au démarrage puis toutes les heures, garde les blocs sur STATE, et sert la nouvelle version **au démarrage suivant**. PC éteint, il garde la sienne. Une signature inconnue, un octet changé ou une séquence plus ancienne sont refusés et la version en service reste. Revenir à une version précédente : la publier de nouveau (elle reçoit une séquence plus récente).

Le binaire est celui d'Anthropic, non modifié : depuis la 2.1.113, Claude Code n'est plus un `cli.js` pour Node mais un exécutable à adresse fixe, que le noyau accepte sous UEFI (`src/kernel/memory/fenetre_basse.rs`). Son moteur JavaScript tourne sans JIT et W^X n'est pas assoupli. Les connexions, réglages et sessions sont dans `/home/atelier`, jamais dans le volume. Sa mise à jour intégrée est désactivée : le volume est en lecture seule.

## Reconstruire les volumes

`tools/paquets/prepare_atelier_ide.sh`, puis `tools/ci/rustrover/prepare_connexion.sh`, assemblent le stage depuis les archives officielles vérifiées, `tools/paquets/volume_rustrover.py` produit les blocs et l'index. Le build lit `BO_RR_INDEX`, `BO_RR_RUST_INDEX` et `BO_OUTILS_INDEX` (`bplab.py outils --sans-publier` : la version de repli, compilée dans le noyau). Bancs : `tools/ci/run_rustrover_volume.py`, `tools/ci/run_volume_outils.py`, `tools/ci/run_claude_natif.sh`, `tools/ci/run_atelier_durable.py`, `tools/ci/essai_xbridge.py`.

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

Corrigé depuis, niveau **compilé + HOST + CI**, `NOT_RUN` sur le Trigkey : groupes de processus et sessions réels (`kill(-pgid)` signalait l'appelant : cause probable des blocages de Claude Code après Ctrl+C), `^C` d'un pty qui signale le premier plan (`groupes-probe`, CI `integration`), `inotify` natif (`src/fs/inotify*.rs` : `inotify_init`/`init1`/`add_watch`/`rm_watch`, lecture bloquante, `poll`, `FIONREAD` ; sonde `inotify-probe`), cache `target` persistant.

`fsnotifier` reste **désactivé** (`-Didea.filewatcher.disabled=true`) : le binaire de JetBrains est lié à glibc et le volume est musl. Le réactiver demande un `fsnotifier` statique musl dans le prochain volume signé (reconstruction sur le PC) ; le noyau est prêt pour lui.

Limites connues : `ps` n'affiche aucun processus dans le terminal de l'IDE ; l'IDE relit le disque au lieu de recevoir les notifications de fichiers (pas d'`inotify`) ; les aperçus web intégrés (JCEF) sont absents ; Node et Claude Code tournent sans JIT pour ne pas affaiblir W^X.

## OTA sans le PC

Chaîne existante, inchangée : `release-trigkey.yml` (manuel, environnement protégé, clé Ed25519 jamais hors du job de signature) produit `manifest`, `manifest.sig`, les parties et `SHA256SUMS`. L'agent `bo-ota` vérifie la signature contre les clés de confiance du noyau, l'anti-retour et chaque partie ; le transport n'est pas de confiance.

Pour récupérer une release **privée** sans PC (l'artefact `release-trigkey-signee` du workflow, conservé 7 jours, ou une étiquette) : `tools/lab/relais_ota_github.sh release <étiquette>` (ou `run <n°> <artefact>`) télécharge avec le `gh` déjà connecté, contrôle `SHA256SUMS`, et sert en lecture seule `127.0.0.1:8099/rel/`. Il faut une image construite avec `BO_OTA_SOURCE="http://<miroir PC> http://127.0.0.1:8099/rel"` (le PC reste servi en premier). Puis `bo-update verifier`. **`NOT_RUN`** : aucune image avec cette source n'existe encore, aucune release signée non plus ; le dépôt n'engage aucune clé de production.

### Canal atelier : le système de développement, construit et signé par GitHub

`.github/workflows/trigkey-atelier.yml` (manuel, depuis `main` qualifié) construit l'image `lab-nvme`, la démarre sous QEMU, la signe dans l'environnement protégé `trigkey-testing` et la publie sous l'étiquette `trigkey-atelier`. `bo-ota` la prend en HTTPS, sans relais. Sa clé n'est ni celle de production ni celle du PC de labo ; seule une image `lab-nvme` la reconnaît (`src/kernel/update/cle_atelier.rs`).

Le dépôt est public, donc l'image aussi : ni jeton BRDP (pilotage à distance fermé), ni firmware radio (Ethernet seulement), ni numéro de série en clair (son SHA-256). La clé du PC reste reconnue : un déploiement depuis le PC rétablit BRDP.

Ouverture, une fois, par Arthur :

1. `openssl genpkey -algorithm ed25519 -out atelier.pem`, puis `python3 tools/release/cle_publique.py atelier.pem --nom atelier` ;
2. par une PR, `CLE_ATELIER: Option<&str> = Some("<64 hex>")` dans `src/kernel/update/cle_atelier.rs` ;
3. GitHub → Settings → Environments → `trigkey-testing` → secret `BOUCHAUD_ATELIER_ED25519_PEM` = contenu de `atelier.pem` ;
4. Settings → Secrets and variables → Actions : secret `BOUCHAUD_NVME_SERIE` (champ `nvme_serie` de `lab.json`) et variable `BOUCHAUD_CLE_LAB_PUBLIQUE` (contenu de `lab.pub`) ;
5. un dernier déploiement depuis le PC (`bplab.py deployer`) : le système installé reconnaît alors la nouvelle clé ;
6. Actions → « Trigkey atelier » → Run workflow, puis approuver la signature.

Les index des volumes (`tools/paquets/index/`) doivent suivre ceux du Trigkey. Leurs blocs sont déjà sur STATE ; les reconstruire ou les rétablir après une perte de STATE demande encore le PC.

## Stockage des identifiants : état et conception

Fait : modes 0600/0700 persistés, copies `.netrc` et `.git-credentials` refusées, `oublie_connexions.sh`. Le disque n'est pas chiffré.

Un coffre ne protège que si sa clé n'est pas sur le disque. Conception retenue, **non branchée** (décision d'Arthur, risque de perdre les connexions) : clé d'enveloppe dérivée du mot de passe de session par le PBKDF2 existant (`users::motdepasse::derive`), scellement par le ChaCha20-Poly1305 existant (`net::security::tls::chacha`, vecteur RFC 8439), nonce aléatoire par fichier, nom de fichier en données authentifiées ; ouverture au déverrouillage de la session. Sans mot de passe (PIN ou schéma seuls, 4 chiffres : cassable hors ligne), le comportement actuel est conservé, jamais un faux coffre. Aucune primitive nouvelle.
