# Trois connexions depuis RustRover sur le Trigkey

Branche `codex/consolidation-runtimes`, suivi [#417](https://github.com/bcharthur/bouchaud-os/issues/417).
Suite de la [passation RustRover](2026-12-13-rustrover.md). Le 13 décembre 2026 à 13 h 23
à Paris, les trois formulaires sont affichés en même temps dans Ladybird.
Les comptes restent à connecter par leur titulaire.

## PHYSICAL

La tentative sur `f55f3cac42d0` échouait avant l'ouverture du navigateur
avec l'erreur 95 du serveur local de Codex. État Git propre avant l'OTA.
Candidat LAB signé `0dc48b1e97aa`, séquence 1797162167. Bascule B vers A,
démarrage 12730269203121758048, santé confirmée, neuf contrôles de la
qualification physique du laboratoire réussis. Relevé
`20261213-124247-0dc48b1e97aa/qualification.json`. Aucune qualification FULL.

Le clic sur le logo dans Logiciels a chargé les deux volumes de développement,
256 et 105 blocs, en environ 18 minutes. Après le contrat JetBrains,
le banc pty4j a cloné le dépôt public en HTTPS et atteint `PTYJ_FIN 0`.
Récupération de la branche de travail, ouverture de
`/home/atelier/bouchaud-os` sur `0dc48b1e97aa` et de `src/main.rs`.
Le terminal intégré a lancé Cargo, Git et les deux clients. Les limitations
de synchronisation Cargo signalées dans la passation précédente demeurent.

| Fenêtre de gauche à droite | Action dans RustRover | Résultat observé |
| --- | --- | --- |
| Codex | Terminal Local, `codex`, Sign in with ChatGPT | Ouverture automatique du formulaire Welcome back avec champ e-mail |
| Claude | Terminal Local (2), `claude auth login` | Formulaire Claude Log in avec e-mail, Google et Apple |
| GitHub | Settings → Version Control → GitHub → Add account → Log In via GitHub | Sign in to GitHub avec destination JetBrains IDE Integration |

Un troisième terminal est libre. Les fenêtres Ladybird ont été redimensionnées
par BRDP. RustRover est réduit. Les 14 dessins du dock sont issus des SVG de
`assets/atelier/sources/dock` via `tools/assets/dock.py` (45e0055d).
La géométrie et les animations sont inchangées.

Ne pas redémarrer pour reprendre la session en cours. Les volumes, le clone et
les profils de connexion sont en mémoire. Si une demande a expiré, fermer sa
fenêtre, arrêter l'attente correspondante et relancer l'action du tableau.
Ne pas recopier une ancienne URL. Aucun identifiant saisi, aucun retour OAuth
authentifié ni persistance de session vérifiés. Ne pas publier de journal
brut du terminal ou de capture avec les adresses de connexion.

### Git

Dans `/home/atelier/demonstration`, le programme modifié a été compilé et
exécuté par `cargo run --offline`. Commit local de Cargo.toml et src/main.rs
avec une identité de test. L'absence de git-receive-pack a fait échouer le
premier push vers le dépôt nu témoin. Sur l'image active, ces commandes
ont réussi dans le terminal intégré.

```sh
git push --receive-pack='git receive-pack' ../temoin.git HEAD:refs/heads/codex/test
git -C ../temoin.git rev-parse codex/test
```

Dans le clone Bouchaud OS propre, `GIT_TERMINAL_PROMPT=0 git push --dry-run origin HEAD:refs/heads/codex/test-trigkey`
a atteint la demande d'identification HTTPS sans créer de branche. Un compte
GitHub dans l'IDE et les identifiants de Git en ligne de commande peuvent
avoir des cycles de vie distincts. Vérifier le retour dans l'IDE et son
action Push une fois le compte connecté. Aucun push authentifié du Trigkey
vers GitHub démontré. Les publications de cette passation viennent du PC.

## HOST et QEMU/KVM

- `ad8593c6` fournit une écoute IPv4 locale sur 127.0.0.1. Le banc
  `tools/ci/rustrover/test_connexion.sh` vérifie l'échange dans les deux sens,
  la réutilisation du port, le refus de l'écoute générale et le filtrage
  des demandes d'ouverture. Résultat KVM `BOUCLE_ET_OUVERTURE_OK`.
- `ac5f4305` place les chaînes argv puis envp par adresses croissantes
  sans bourrage. Avant correction, l'écriture du titre par Node provoquait
  une faute en sommet de pile. Après correction, `TITRE_NODE_OK` et appel
  de xdg-open par Claude Code avec code 0. Node reste en mode --jitless.
- `0dc48b1e` ajoute xdg-open et des fenêtres de connexion éphémères.
  Le lanceur vérifie les hôtes HTTPS et n'imprime pas les liens. Les sorties
  standard et d'erreur de ces navigateurs sont redirigées pour éviter que
  leurs URL soient imprimées sur le port série. Pour reconstruire, appliquer
  `tools/ci/rustrover/prepare_connexion.sh` sur un stage Rust neuf après
  prepare_rust.sh avec le stage Claude du banc et la distribution exacte
  de l'IDE. Le module vcs-github provient de RustRover 2026.3.2.
- `a7cba69c` ajoute le point d'entrée git-receive-pack à la préparation du
  volume principal. Refaire prepare.sh sur un stage neuf avant de régénérer
  l'index. Le banc `tools/ci/rustrover/run.sh` crée deux dépôts isolés et
  compare leurs SHA après un push ordinaire. `GIT_PUSH_LOCAL_OK`,
  `PTYJ_CLONE_OK 45c8d2c6` et `PTYJ_FIN 0` sous KVM. Ce complément est
  postérieur au candidat actif. Aucun second redémarrage effectué.
- HOST, 10 tests de pile, 10 de volume et 116 d'interface réussis.

Preuves privées sous `target/physique/` dans le worktree du PC, notamment
`logiciels26.png`, `ide26.png`, `push26.png`, `dry26.png` et
`connexions-trigkey.png` (barres d'adresse masquées avant enregistrement,
SHA-256 `611f595fccf65f981761f9a3119226ff4abd21a7b542437b7fdf1a6a67195edd`).
