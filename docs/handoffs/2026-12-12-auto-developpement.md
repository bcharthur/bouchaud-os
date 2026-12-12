# Auto-développement de Bouchaud OS · 12 décembre 2026

Branche `codex/consolidation-runtimes`, issue [#417](https://github.com/bcharthur/bouchaud-os/issues/417).
Base de Claude conservée à `4a567bc9`. La PR #429 reste en brouillon. Aucun
déploiement, aucune modification de `main`, de BRDP ou de l’OTA A/B.

## Dernière preuve reproductible

Noyau BIOS `3056d9a6601c`, SHA-256 de l’image
`225724dadcf15e6e1aaadfb15bed3288bc30e510fd8b8a30c76c095666b41e51`.

- **QEMU/KVM** · `PROJET_CARGO_REPRISE_OK`. Sans réseau, trois démarrages, deux
  remplacements hors ligne de l’archive hdb. Cargo compile dans Bouchaud OS
  le composant de production `system/update-core`. Après modification du
  programme par le shell, la somme passe de 5050 à 20100. Les deux commits
  Git locaux `a9765521` et `8df7e36e` survivent, `git fsck --full` réussit.
  Les huit tests de `tools/update/test_ab.rs` passent dans l’invité.
  Traces locales dans `target/consolidation/projet6/*.serial`.
- **QEMU/KVM** · `RUNTIMES_OK`, Java 21 avec plafond de compilation 2 puis
  sans option JVM, Rust 1.100.1, Node avec `--jitless`, Claude Code 2.1.100
  limité à `--version`. Traces dans `target/consolidation/kvm5/`.
- **QEMU/KVM** · `RUSTROVER_CLI_OK`. RustRover 2026.3.2 exécute
  `--help` et `--list-commands` avec Temurin 25.0.5.1 musl, sans affichage.
  Le lanceur développe 249 JAR dans un classpath de 13 333 octets puis
  appelle `execve`. Le nouveau lecteur accepte 16 Kio et refuse 128 Kio
  hors octet nul avec E2BIG, vérifié sur l’hôte et dans l’invité.
  Traces dans `target/consolidation/rr-repro/serie.log`.
- **HOST** · contrôles du banc, vérification des trames vectorielles,
  sept tests de conservation du disque et refus des APK altérés.
  `bopkg` vérifie les signatures Alpine v2 et le condensat des données.
  Le transport HTTP autorise encore le rejeu de contenus signés.
- **Régressions ciblées** · avant le correctif `cd3875db`, perte de RCX,
  R11 et XMM0 après SIGSEGV. Après correction, reprise exacte et 24 fautes
  multifils réussies en KVM. `21174338` corrige le nettoyage du cache Rust,
  72/128 fichiers avant et 128/128 après en KVM. Banc VFS passé en TCG.
- **PHYSICAL et FULL** · NOT_RUN. Trigkey joignable par BRDP sur
  `0fa25affc54f` à la reprise. Ne pas confondre les tests de la politique
  A/B avec une bascule physique ou une qualification FULL.

## Rejouer depuis la racine

Le stage de référence est celui du banc runtimes, préparé par
`tools/paquets/prepare_tout.sh`. Utiliser des dossiers de sortie neufs.
Les versions téléchargées par cette préparation peuvent évoluer.

```bash
set -euo pipefail
stage="$HOME/.local/share/bouchaud-lab/runtimes/stage-tout2"
mkdir -p target
out=$(mktemp -d "$PWD/target/reprise.XXXXXXXX")
cargo bootimage
boot=target/x86_64-bouchaud_os/debug/bootimage-bouchaud-os.bin
userland/apps/bopkg/build.sh "$out/bopkg" "${BOUCHAUD_LIBZ_A:?libz.a musl}"
tools/paquets/prepare_git.sh "$out/bopkg" "$out/git"
python3 -B tools/ci/stockage/test_projet_cargo.py "$boot" "$stage" "$out/git" "$out/projet" --accel kvm
BO_QEMU_KVM=1 tools/ci/run_runtimes.sh "$boot" "$stage" "$out/runtimes"
```

## Reprendre RustRover

Le stage local de test se trouve dans `target/consolidation/rr/scen`.
Il contient les bibliothèques musl, une extraction neuve du JDK 25 sous
`usr/lib/jvm/java25` et RustRover sous `opt/rustrover`. Le sous-ensemble
CLI reprend la sélection locale des plugins du précédent essai, complétée
par `DatabaseTools` de la même distribution. Sans ce module, l’inventaire
échoue sur `messages.DatabaseBundle`. Ne pas recopier le JDK modifié de
l’ancien essai. Les archives restent hors dépôt dans
`~/.local/share/bouchaud-lab/runtimes/rustrover-dl`.

```bash
BO_QEMU_KVM=1 tools/ci/run_rustrover_cli.sh "$boot" target/consolidation/rr/scen "$out/rr"
```

Pour la fenêtre, obtenir un JDK 25 musl complet avec `libawt_xawt.so`
provenant du même build que la JVM. Le JDK de cette sonde ne la fournit pas.
Rétablir les modules graphiques dont `platform-compose-plugin`, puis tester
Xvfb et la commande courte `/usr/lib/jvm/java25/bin/java @/rustrover.args`
dans xbridge. Le fichier d’arguments évite la troncature à 31 arguments.
Le démarrage du serveur X avait échoué dans l’ancienne trace `rr-run`.
Contrôler le contenu de la fenêtre et l’ouverture du projet avant de
revendiquer un résultat graphique.

## Frontière actuelle

Le banc utilise un extrait du dépôt et un programme de test. L’hôte prépare
l’image et publie sur GitHub. Les sources et le dépôt Git résident sous
`/persist`, les produits de compilation sous `/tmp`. Un exécutable de
`/tmp` ne peut pas modifier le projet. Conserver cette isolation.
Le hdb virtuel contient une archive de 2 Gio au plus et une zone inscriptible
de 128 Mio en deux générations. Cette preuve ne couvre ni le dépôt complet,
ni le stockage physique des projets, ni la compilation du noyau dans l’OS.

Restent à qualifier le terminal interactif avec pseudo-terminal, les sessions
Claude Code et Codex, la publication GitHub depuis l’invité, la construction
de l’image, la mise à jour et la reprise autonome sur le Trigkey. Node sans
`--jitless` a quitté avec le code 139. Conserver les protections W^X.
