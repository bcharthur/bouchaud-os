# Auto-développement de Bouchaud OS · 12 décembre 2026

Suite du chantier dans la [passation du 13 décembre](2026-12-13-rustrover.md).

Branche `codex/consolidation-runtimes`, issue [#417](https://github.com/bcharthur/bouchaud-os/issues/417).
Base de Claude conservée à `4a567bc9`. La PR #429 reste en brouillon. Les
déploiements LAB se font par OTA signée, sans toucher à la géométrie du NVMe.

## Trigkey et RustRover

- **PHYSICAL** · Trigkey sur le slot A, `bba60080f950`, séquence
  1797100396. OTA depuis B, démarrage sain constaté dans
  `20261212-193316-bba60080f950/t0`. La commande de déploiement sur le PC
  s’est arrêtée avec le code 143 avant d’écrire le rapport de fin. La
  qualification indépendante `20261212-193845-qualif`, lancée avec
  `bplab.py qualifier --commit bba60080f950`, a rendu `QUALIFIE_PHYSIQUE`.
  Neuf PASS sur le même démarrage, 120 s de stabilité. Inspection du
  contrat produit et de la séquence du canal réussie séparément.
  La qualification indépendante ne change pas le pointeur `dernier_sain`
  du laboratoire, resté sur le slot B. Ne pas modifier ce pointeur à la main.
- **PHYSICAL** · la commande `rustrover` saisie via BRDP a déclenché
  les 253 requêtes entre 19 h 41 min 16 s et 19 h 51 min 17 s, heure
  de Paris. Le journal du Trigkey rapporte `VOLUME_RR monte fichiers=3621`
  puis `XBRIDGE_PRET largeur=1280 hauteur=896`. La capture
  `target/physique/rr-lancement.png` montre le démarrage de RustRover 2026.3
  (build RR-263.8311.220), empreinte SHA-256
  `545142de928abb103aa42015e8e23c2f9ac1459a33d25a96fbc0e9ae6c01a9f7`.
  La capture `rr-trigkey.png` montre le contrat JetBrains. La case est
  décochée, décision laissée à l’utilisateur. Aucun projet ouvert.
- **PHYSICAL** · sur ce même démarrage, `chatgpt-rr2.png` et
  `claude-plein.png` montrent séparément les deux formulaires de connexion
  avec RustRover derrière Ladybird. Les essais répétés et en deux onglets
  sont instables. Le processus Compositor a fauté deux fois sur la même
  instruction, retrouvée à l’offset 0x2a188 de la copie de musl du volume.
  Sur ce démarrage seulement, depuis le terminal du Trigkey, la commande
  `mv /lib/libc.musl-x86_64.so.1 /lib/rr-musl-off` a écarté la copie du
  volume sans modifier le chargeur `/lib/ld-musl-x86_64.so.1`. Claude a
  pu se réafficher. Le journal montre encore des assertions WebContent
  (`is_cell()`, `i < m_size`, `rust_executable` dans
  `LibJS/Runtime/ECMAScriptFunctionObject.cpp:150`). La session de travail
  interactive reste à qualifier. Aucune saisie d’identifiants. Le relevé
  après essais indique 19 sorties anormales de processus, zéro mort de
  service et la santé confirmée. Galerie hors ligne dans
  `target/physique/trigkey.html`. Voir le [jalon physique de #417](https://github.com/bcharthur/bouchaud-os/issues/417#issuecomment-7657925053).
- **PHYSICAL** · `389e9de12e0b`, séquence 1797099217, slot B. Le run
  `20261212-191336-389e9de12e0b` a confirmé un nouveau démarrage depuis
  `0fa25affc54f`, les neuf contrôles à 120 s et zéro cycle électrique.
  Verdict `QUALIFIE_PHYSIQUE`. Le noyau a gagné 5 104 120 octets grâce
  à l’allocation des 16 384 inodes au montage. La marge OTA est inchangée.
  En BRDP, le terminal répond et Ladybird affiche `https://claude.ai/login`
  et `https://chatgpt.com/auth/login`. L’accueil ChatGPT reste blanc.
  Pas de connexion à un compte. Captures locales sous `target/physique/`.
- **HOST et KVM** · `25db2ce7` rend le nom local AF_UNIX de DirectoryLock
  (sonde `tools/userland/unix-name-probe.c`). `f5248e1e` livre SIGILL
  avec le contexte utilisateur. Le banc `run_faute_multifil.sh` passe
  pour les reprises SIGSEGV et SIGILL et les fautes fatales sans gestionnaire.
  `ffa1eac6` adapte la géométrie initiale de Xvfb et retire le journal des
  touches. La capture `vm-5.png` montre le contrat JetBrains en entier.
- **KVM** · volume applicatif USTAR chargé en mémoire. Sur la première
  exécution réseau, 3 620 fichiers et écran de démarrage RustRover. Java
  demandait ensuite une exception de certificat. Aucune exception accordée.
  Le second volume contient les 118 autorités du magasin Alpine. Le banc
  `c62a6b0d` a reproduit la fenêtre de contrat avec les 3 621 fichiers
  et le chargeur musl extrait du slot signé `bba60080f950`. PNG inspecté
  dans `target/physique/preuve-193437/fenetre.png`. Un octet modifié sur
  le premier bloc produit `VOLUME_RR_ALTERATION_REFUSEE` en KVM. Quatre
  contrôles hôte passent dans `python3 tools/ci/test_volume_rustrover.py`.
  Un lancement ultérieur peut encore rencontrer une erreur JVM ou un
  blocage de retour au shell, observé ponctuellement en CLI sur 389e9de1.
- **FULL** · NOT_RUN. Aucun essai de panne volontaire du Trigkey.

### Reproduire le volume de développement

Le volume s’active uniquement si `BO_RR_INDEX` est fourni à la construction
du banc BIOS ou du LAB NVMe. Le noyau signé embarque l’adresse du miroir,
les tailles et les SHA-256 des blocs gzip de 8 Mio en clair. Il authentifie
chaque bloc avant de le décompresser dans la réserve RAM, puis ajoute
l’archive au système de fichiers après réception complète. Il refuse un
fichier déjà présent. Un conflit durant l’indexation peut laisser une partie
des fichiers en mémoire jusqu’au redémarrage. Le chargement ne modifie pas
la zone de données. Le PC miroir reste nécessaire après un redémarrage.

La source locale est `target/physique/graph/scen`. À partir de la sélection
CLI décrite plus bas, garder `opt/rustrover`, ajouter `platform-compose-plugin`
de la même archive, retirer les extensions de localisation, Mermaid, GitLab,
GitHub, JavaScript et `clouds-docker-gateway` (sans `clouds-docker-impl` elle
échoue sur DevcontainerHostService). Utiliser un root Alpine v3.23 x86_64
vérifié par apk, sans scripts de post-installation. Les paquets demandés sont
`openjdk25-jre xvfb xkbcomp xkeyboard-config font-misc-misc font-cursor-misc
font-dejavu fontconfig libxtst libxi libxrender busybox-binsh ca-certificates-bundle`.
Garder libgallium et libLLVM.so.21.1 pour Xvfb. Les caches *.jsa et pilotes
DRI ne font pas partie de cette sélection. Matérialiser les liens avec
`tools/paquets/materialise_liens.sh`. Le JRE et son AWT proviennent du même
build Alpine `25.0.5.1_p2-r0`. Dans le root Alpine isolé, exporter les ancres
via `trust extract --filter=ca-anchors --format=java-cacerts --purpose=server-auth`
vers le fichier `usr/lib/jvm/java-25-openjdk/lib/security/cacerts` du stage.
Générer le fichier d’arguments avec `tools/paquets/prepare_rustrover.py`.

```bash
d="$PWD/target/physique"
s="$d/graph/scen"
# Pour une nouvelle préparation, utiliser des sorties neuves et l’IPv4 du miroir LAB.
python3 tools/paquets/volume_rustrover.py "$s" "$d/rr-gz2" "$d/rr2.index" "$IP_MIROIR"
python3 tools/ci/run_rustrover_volume.py "$s" "$d/rr2.index" "$d/rr-gz2" "$d/refus" --alterer
python3 tools/ci/run_rustrover_volume.py "$s" "$d/rr2.index" "$d/rr-gz2" "$d/graphique"
```

Le banc reconstruit un noyau BIOS en pointant les mêmes empreintes vers
un serveur éphémère limité à localhost. Inspecter le PNG, puis reconstruire
le noyau ordinaire sans `BO_RR_INDEX` avant tout autre banc.
Le volume associé à `bba60080f950` fait 2 116 730 880 octets,
soit 744 444 250 octets compressés dans 253 blocs. Empreinte SHA-256 de
`target/physique/rr2.index`, vérifiée dans le noyau physique signé

```text
a5b3f54327aee80e513249ba5e68d270fa953efbbafaab470afef81783c1c26b
```

Le générateur exclut désormais la seconde copie de musl. Cette sélection
est validée uniquement en KVM. `target/physique/preuve-195855/fenetre.png`
montre le contrat avec le chargeur extrait du slot et le nouvel index
`target/physique/rr3.index` de 3 620 fichiers. Pour reproduire cette version,
choisir `rr-gz3` et `rr3.index` au lieu des deux chemins de la version physique. Ne pas remplacer les blocs de l’index déjà signé. La nouvelle
sélection nécessite une nouvelle image signée avant déploiement.

Le profil physique utilise `BOUCHAUD_LAB_JSON` et `BOUCHAUD_LAB_DONNEES`
du LAB NVMe, `BOUCHAUD_LIBZ_A` pour bopkg et un TMPDIR hors dépôt.
Les blocs se servent sous `/rr/` sur le miroir du LAB. L’index est un
artefact de confiance local, à conserver hors du miroir. Dans le terminal
du bureau, `rustrover` lance le chargement. La même commande indique
la progression et reprend après un incident réseau. Une fois monté,
elle demande une nouvelle fenêtre, donc éviter de la répéter si l’IDE
est déjà ouvert. HOME est temporaire. Aucun accord JetBrains accepté.

## Preuves CLI et projet Cargo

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

La sonde CLI utilise Temurin en mode headless. Pour la fenêtre, reprendre
le stage Alpine ci-dessus. Ne pas mélanger les bibliothèques des deux JDK.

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
de l’image dans l’invité et la reprise autonome après mise à jour. Node sans
`--jitless` a quitté avec le code 139. Conserver les protections W^X.
