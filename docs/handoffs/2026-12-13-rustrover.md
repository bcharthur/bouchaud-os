# RustRover sur le Trigkey · 13 décembre 2026

Branche `codex/consolidation-runtimes`, suivi [#417](https://github.com/bcharthur/bouchaud-os/issues/417).
La [passation du 12 décembre](2026-12-12-auto-developpement.md) décrit le montage RAM, les signatures et le banc initial.
Ne pas confondre la santé du démarrage avec la qualification de l’IDE.

## Deux incidents distincts sur le slot A d’origine

- **PHYSICAL** · À 01 h 03 min 42, sur `bba60080f950`, Java 25 (PID 31, TID 130)
  a quitté avec le code 139. Le journal indique une faute de protection générale
  à `0x400040050db9` et les octets `f4ebcd0f1f4000f4e92dffffff662e0f`.
  La comparaison du chargeur du slot avec `objdump` situe le `hlt` à
  `0x50db9` dans la validation des métadonnées de musl. La pile contient
  le retour à `0x511d0`. Dans le chargeur du slot, les deux chemins qui
  aboutissent à ce même arrêt sont le dépassement de la borne supérieure
  du bloc à `0x50d87` et une classe de taille inattendue à `0x50db7`.
  La trace ne tranche pas entre les deux. La première écriture fautive reste
  inconnue.
  Xbridge a constaté le signal 11 puis Xvfb a quitté. Aucune preuve
  n’attribue ce plantage à un niveau de compilation JIT.
- **PHYSICAL** · À 01 h 09, la relance par BRDP a produit
  `java.net.BindException: Address in use` dans
  `DirectoryLock.lockOrActivate`. Journaux privés dans
  `target/physique/diag-1213-010559` et `diag-1213-011004`.
  Ne publier ni capture brute de la série ni configuration du laboratoire.
- **HOST et QEMU/KVM** · La sonde `unix-name-probe.c` échouait avant
  `0dec0181` avec le code 134 après la mort d’un processus bloqué dans
  `accept`. Le nouveau registre faible et la libération des références avant
  le sommeil permettent le second `bind`. La génération de l’écouteur protège
  contre le recyclage du descripteur. La nouvelle sonde passe aussi sur Linux.
  `1a1123ff` ajoute au diagnostic LAB les offsets de fichiers exécutables
  connus au-delà du premier Gio. Chercher `PROCESS_FAULT_LIBS` au prochain crash.

## Chemin de lancement

- **PHYSICAL** · `1a1123ff991c` déployé depuis A vers B par OTA signée,
  run `20261213-011957-1a1123ff991c`, séquence 1797121198,
  `CANDIDAT_SAIN`, puis `QUALIFIE_PHYSIQUE`, neuf contrôles, stabilisation 120 s.
  Ouverture de Logiciels par BRDP, vérification du logo et du bouton Ouvrir
  dans `target/physique/logiciels13.png`.
- **QEMU/KVM** · Le clic sur le logo de la distribution dans Logiciels lance
  le chargement, puis la fenêtre de contrat JetBrains. Voir
  `target/physique/preuve-011701/{logiciels,progression,fenetre}.png`.
  Le banc négatif `preuve-013104` rejette le premier bloc modifié au contrôle
  SHA-256. **HOST** · Les quatre tests de volume et les 36 tests du protocole
  GUI passent. Les 17 genres de messages concordent côté Rust et C++.
- `e0f25f66` réactive le pont par PID et limite le lancement au programme
  Logiciels, au volume LAB et au compte autorisé. Le bouton Afficher indique
  qu’une fenêtre de pont existe. Une boîte de dialogue de l’IDE peut y être
  ouverte. L’icône provient de `bin/rustrover.png` dans l’archive locale,
  sans dépôt de l’image dans Git.

## Terminal et clonage

`12c3b2bb` apporte un premier pseudo-terminal pour pty4j. Un processus peut
ouvrir l’esclave associé à un descripteur hérité. La connaissance du seul
numéro ne suffit pas. Les files sont bornées et les changements réveillent
les abonnés à poll. Prise en charge partielle de termios, du mode canonique,
du mode brut et des dimensions. Les signaux de contrôle de travaux, les
temporisations VMIN/VTIME et les changements de session restent incomplets.

`3293cefe` ajoute une sonde Java sans identifiant. Elle charge le JRE 25,
JNA et pty4j de la distribution, demande un shell interactif, vérifie un calcul,
clone le dépôt public en profondeur 1 par HTTPS, vérifie Cargo.toml et le SHA,
puis lance le vrai Codex. Les flèches bas et haut doivent changer le choix de
connexion affiché. Ctrl+C doit terminer le programme avec le code 0. La sonde
n’accepte aucun contrat, ne valide aucun mode de connexion et ne pousse rien.

**QEMU/KVM** · `target/physique/bancpty-013231/serie.log` contient
`UNIX_GETSOCKNAME_OK`, `UNIX_RELANCE_OK`, `PTY_INTERACTIF_OK`,
`PTYJ_SHELL_OK`, `PTYJ_CLONE_OK 45c8d2c6e6fb8a9bb51b43f8e984bb83cc1a5766`,
`PTYJ_CODEX_ACCUEIL`, `PTYJ_CODEX_BAS`, `PTYJ_CODEX_HAUT` et `PTYJ_FIN 0`.
Le banc exerce les bibliothèques du terminal hors de la fenêtre RustRover.
Un essai préliminaire a envoyé la flèche pendant le premier rendu et expiré.
Deux reprises avec attente du rendu ont abouti. Certaines commandes auxiliaires
de détection de l’environnement échouent encore (127). FULL non jouée.

## Reproduire sur le PC de secours

Les artefacts locaux restent hors du dépôt. Le stage `dev14` reprend
`graph/scen` sans les extensions DatabaseTools, chromeConnect, performanceTesting,
mcpserver-plugin, searchEverywhereMl, angular-plugin et javascript-debugger,
ni le cache `intellij-rust/caches/crates-local-index.zip`. La limite de 2 Gio
reste inchangée. Git 2.52.1-r0, son transport HTTPS, ses modèles et les
bibliothèques de leurs SONAME, dont libnghttp2.so.14, viennent du root Alpine
v3.23 vérifié avec apk.static sans scripts. Le binaire Codex est la version
static PIE x86_64 musl du paquet local. Le chargeur musl reste celui du slot.

Depuis la racine du worktree, avec un JDK 21 ou compatible sur l’hôte,
un répertoire de résultats neuf et le miroir LAB déjà préparé, utiliser
les commandes suivantes. Le banc PTY reconstruit sa propre image sans monter
le répertoire de travail dans l’invité.

```bash
d="$PWD/target/physique"
export JAVAC="$HOME/.local/share/bouchaud-lab/runtimes/jdk/bin/javac"
export BO_MUSL="$d/chargeur/lib/ld-musl-x86_64.so.1"
sha=$(git ls-remote origin refs/heads/main | cut -f1)
env -u BO_RR_INDEX cargo bootimage
tools/ci/rustrover/run.sh target/x86_64-bouchaud_os/debug/bootimage-bouchaud-os.bin \
  "$d/dev14" "$sha" "$d/rejeu-pty"
python3 tools/ci/run_rustrover_volume.py "$d/chargeur" "$d/rr6.index" "$d/rr-gz6" \
  "$d/rejeu-icone" --relancer --logiciels "$d/dev14/opt/rustrover/bin/rustrover.png"
```

Pour un nouveau stage, lancer `tools/ci/rustrover/prepare.sh STAGE SHA` une
fois avant `volume_rustrover.py`. Le banc physique se lance explicitement
avec `/bin/sh /usr/share/bouchaud/pty/test.sh` une fois le volume monté.
Il exige un dossier `/home/atelier` inexistant. Ne pas supprimer un projet
pour le rejouer. Les fichiers de ce volume et le clone vivent en RAM.
L’index `rr6.index` de 251 blocs couvre 2 100 695 040 octets et porte le SHA-256
`fe1253e90470b88ae21339e2318b0a7a7425821dc46172d84a4683e4599737af`.
Le build physique prend `BO_RR_INDEX` et `BO_RR_LOGO` absolus. Conserver les
blocs des versions antérieures pour le retour arrière.

## Deuxième OTA et essai de réouverture

**PHYSICAL** · OTA signée de B vers A, `3293cefe7fcf`, séquence 1797121840,
run `20261213-013039-3293cefe7fcf`. Le processus de déploiement sur le PC
s’est interrompu après le redémarrage (143). La vérification BRDP a retrouvé
le nouveau noyau sur A, démarrage `12730269134413830336`, santé confirmée,
hors récupération. La qualification indépendante `20261213-013644-qualif`
a rendu `QUALIFIE_PHYSIQUE` avec neuf contrôles réussis et 120 s de stabilité.
Le pointeur `dernier_sain` du laboratoire référence toujours `1a1123ff991c`
sur B. Aucun changement manuel des pointeurs. FULL non jouée.

**QEMU/KVM** · `187fdffc` rejoue la réduction, la restauration, la fermeture
et la réouverture avec `--relancer`. Dans `target/physique/preuve-014453`,
un seul montage de 3 031 fichiers, trois clics et deux JVM (23 puis 28).
Le banc vérifie les marqueurs série et laisse les images à contrôler.
Les captures montrent le bouton Afficher après réduction et le contrat
JetBrains après réouverture. Le contrat reste décoché. Le premier essai
automatisé a manqué la fermeture. Un appui PS/2 de 250 ms permet de
rejouer le parcours sur le bureau au repos sans changer les contrôles.

**PHYSICAL** · Sur A, BRDP 1920 × 1080. Applications → Logiciels → clic
sur le logo à (674, 128). Première demande à 01 h 39 min 53, dernière à
01 h 51 min 25. Le contrat JetBrains 2.0 s’affiche à 01 h 51 min 33.
Réduction, bouton Afficher, deuxième clic sur le logo, retour de la fenêtre.
Après fermeture par le bouton rouge du cadre, la carte indique que
l’environnement reste en mémoire. Un troisième clic à 01 h 57 min 35
relance la JVM (PID 37). Même contrat sans erreur de verrou au contrôle
à 01 h 58. Le fragment série `diag-1213-015801` contient ce dernier
lancement et une sortie non nulle de jspawnhelper. BRDP compte trois sorties
anormales depuis le démarrage et zéro mort de service. La fenêtre est restée
sur le contrat. Le plantage observé après cette étape reste à reproduire.

## Terminal graphique du LAB

Sur `3293cefe`, le Terminal du bureau refuse un `exec` synchrone avant
même le démarrage de Java. Le chemin texte décrit plus haut fonctionne dans
l’autorun du banc BIOS. Sur UEFI, quitter le bureau immobilise le système.

`da5cc71e` traite `exec /chemin arguments` dans le terminal graphique du
profil avec volume RR et session root. Le processus démarre via
`lance_detache` et les contrôles d’exécution existants. Entrée standard
sur /dev/null, sorties vers un tube drainé par le bureau. La fermeture
du Terminal termine l’arbre. Le journal de commande omet les arguments.
Ce chemin non interactif sert à lancer la sonde, qui ouvre son propre
pseudo-terminal interactif sous Java. Une fois le volume monté, agrandir le
Terminal et, si /home/atelier est absent, saisir la première commande. Une
fois le code 0 affiché, vérifier le dépôt avec la seconde.

```text
exec /bin/sh /usr/share/bouchaud/pty/test.sh
exec /usr/bin/git -C /home/atelier/projet rev-parse HEAD
```

**QEMU/KVM** · `target/physique/guipty-6ZyG/git.png` montre les cinq
marqueurs du scénario, `PTYJ_FIN 0` et le même SHA complet renvoyé par Git
depuis le bureau. Les deux commandes sortent avec le code 0. Le premier
essai `guipty-5tSk/erreurs.png` montre aussi la sortie d’erreur de Git,
le code 1, le refus d’un fichier absent et le retour à l’invite.
Les images BIOS avec et sans l’index RR compilent sur HOST.

Rejouer les frappes du Terminal avec le stage du banc `run.sh` ci-dessus et
une image LAB. Le script recopie le stage dans une nouvelle image. Il vérifie
trois codes successifs 0, 0, 1 et l’absence de faute. Le dernier est attendu
car le banc envoie une commande Git invalide. Inspecter le SHA et les marqueurs
dans les captures. Rejeu réussi dans `target/physique/rejeu-020300`.

```bash
BO_RR_INDEX="$d/rr6.index" cargo bootimage
python3 tools/ci/rustrover/terminal.py \
  target/x86_64-bouchaud_os/debug/bootimage-bouchaud-os.bin \
  "$d/rejeu-pty/scen" "$d/rejeu-terminal"
```

Pour la construction physique, vérifier aussi les deux points suivants.

- Fournir `BOUCHAUD_LIBZ_A` (ici `$PWD/target/bopkg-essais/lib/libz.a`)
  et contrôler `bin/bopkg` dans le ramdisk du slot. En l’absence de cette
  archive musl, le script d’assemblage peut omettre le gestionnaire.
- Utiliser un `TMPDIR` privé hors dépôt sur le disque du PC avec plusieurs
  Gio libres. Le tmpfs /tmp partagé ne dispose pas toujours de cette place.

## Trigkey sur le slot B et test du shell

**PHYSICAL** · Slot B sur `da5cc71ebd80`, séquence 1797123769, démarrage
`12730269117243991104`, santé confirmée, hors récupération. Le run
`20261213-020249-da5cc71ebd80` a rendu `CANDIDAT_SAIN` et
`QUALIFIE_PHYSIQUE` (9/9, 120 s). Le laboratoire a enregistré ce commit
comme dernier sain. Le slot A précédent reste disponible. Les deux premières
constructions de ce commit ont été abandonnées avant déploiement, l’une
sans libz.a pour bopkg et l’autre faute d’espace dans le tmpfs. Dans l’image
publiée, contrôle de l’index rr6 dans le noyau et de la présence de bopkg,
logiciels-gui, xbridge, musl et du certificat racine collectif dans le ramdisk
recherché octet pour octet dans system-slot.img.

**HOST et QEMU/KVM** · Pour isoler le crash, deux passes en huit fils sur
469 JAR du répertoire lib, 162 912 entrées vérifiées par CRC par passe.
Les quatre passes de lecture par projection mémoire et lecture directe ont
concordé. Aucun de ces essais ne reproduit le code 139 de Java. Les scripts
expérimentaux restent avec les mesures locales dans `target/physique`
(`archives15.sh`, `projection15.sh`, `rendu15.sh`).

**QEMU/KVM** · Le test Swing sous Xvfb (12 familles de polices, 2 000
rendus, dix dialogues, deux lectures des archives) a révélé une autre
panne. Java puis Xvfb se terminaient avec le code 0 mais le shell restait
bloqué sur `wait` jusqu’à expiration à 210 s. Avec le noyau initial,
`sigsuspend-shell-probe.c` passe sur HOST puis échoue en invité dès le
premier tour, zéro signal reçu. `sigsuspend` rendait le masque initial
avant de livrer SIGCHLD. Le shell rebloquait ainsi le signal attendu.

`66cb2b61` garde le masque temporaire jusqu’à la livraison et place le
masque initial dans la trame restaurée par sigreturn. Le choix et le retrait
du signal se font sous le même verrou. Avec le même disque de test, Java,
Xvfb et le shell terminent tous à 0 en 23,4 s (`rendu-olGPQX/apres.log`).
Les sondes SIGMASQUE_FIL, SIGCHLD_MULTIFIL, CONTEXTE_SIGNAL, CONTEXTE_SIGILL
et SIGSUSPEND_SHELL passent avec et sans l’index RR. Le banc
`bancpty-021837` valide aussi SHELL_JOB_OK et le parcours Git/Codex.
Ce correctif de signaux est postérieur au slot B et reste à qualifier sur
matériel. La faute de musl après le contrat reste distincte.

## Premier projet ouvert et premier Codex dans le terminal de RustRover

**PHYSICAL** · Le démarrage sur B a franchi le contrat JetBrains 2.0 avec
autorisation explicite. Statistiques facultatives refusées. Le premier clic
de ce démarrage à 02 h 11 dans Logiciels a entraîné le chargement de 251
blocs. À 02 h 23, la JVM de l’IDE était lancée. Dans le Terminal Bouchaud,
le banc pty4j a réellement cloné le dépôt par HTTPS et exercé Codex jusqu’à
`PTYJ_FIN 0`. Git a confirmé `45c8d2c6` et un état propre. Le clone
initialement nommé `projet` a été renommé `/home/atelier/bouchaud-os`
pour l’ouverture depuis le bouton Open. La confiance a été accordée
uniquement à ce dépôt vérifié.

- L’IDE échouait à créer `PerformancePluginInitProjectActivity`.
  La capture `erreur15.png` montre ClassNotFoundException. Le sous-ensemble
  de plugins omettait performanceTesting, pourtant déclaré dans les
  métadonnées de la distribution. Après fermeture, création de
  `/.config/JetBrains/RustRover2026.3/disabled_plugins.txt` contenant
  `com.jetbrains.performancePlugin` dans le profil neuf de cette session.
- La JVM a ensuite reproduit le code 139 à `0x400040050db9` à 02 h 31
  (PID 68, TID 609). Le relevé `diag-1213-023137` contient cette fois
  les offsets de fichier libjvm.so `5fe88f 686998 687bf5 60e6d1 1060051
  f83b1f ba5a0a c01d9b c01cb0`. Build ID
  `65c4ccb83fa40018f88badfa9647bd6e5cb9bebd`. Les symboles de débogage
  sont absents. Ne pas déduire le nom des méthodes du seul symbole
  dynamique le plus proche.
- Le Terminal de Bouchaud permet de lancer la session avec
  `export JAVA_TOOL_OPTIONS=-XX:TieredStopAtLevel=1` puis `rustrover`.
  Contournement temporaire de session. Le niveau fautif et la première
  écriture invalide ne sont pas démontrés.
- À 02 h 34, ouverture du clone et sélection du Cargo.toml racine.
  L’arbre Project reste sur Loading. Ctrl+Maj+N et le chemin absolu
  `/home/atelier/bouchaud-os/src/main.rs` permettent d’ouvrir le fichier
  Rust dans l’éditeur. Le terminal intégré a affiché le bon répertoire,
  confirmé le SHA avec Git et lancé `/usr/bin/codex`. Flèches bas et haut
  sur le vrai menu puis Ctrl+C et retour au shell. Aucune authentification
  ni requête au modèle. Utiliser `git --no-pager log -1 --oneline` car less
  manque. Les captures BRDP privées `ide-codex15.png`, `ide-codex-bas15.png`
  et `projet-ide15.png` montrent ces étapes.
- Avertissements de l’IDE concernant le serveur HTTP interne, le suivi
  des modifications externes et le JRE Alpine. Cargo et rustc ne sont
  pas disponibles dans ce volume. Clone et configuration vivent en RAM.

## Compiler Bouchaud OS dans Bouchaud OS

**QEMU/KVM** · Un premier programme Cargo a exécuté dans l'invité les
transitions A → candidat B → retour A du vrai module `system/update-core`.
Puis construction du noyau complet avec `cargo build --offline --locked -j2`.
Aucune dépendance précompilée du projet ni cache de build hôte dans l'image.

- `61198463` ajoute utimensat et futimens. L'extraction du premier fichier
  de la crate aead échouait avec ENOSYS. Le test utimens-probe couvre aussi
  les nanosecondes, une date invalide et UTIME_OMIT. La politique est celle du
  propriétaire et de l'administration des métadonnées. Le RAMFS ne met pas
  automatiquement atime à jour à chaque lecture. Le format persistant n'a
  pas changé.
- La nightly musl du 1er juin 2026 contient un rust-lld ET_EXEC lié à
  0x400000, hors de l'espace utilisateur. Le banc utilise GNU ld PIE Alpine.
  Les outils compilés pour l'hôte Cargo et le noyau ont des options de lien
  distinctes. Les macros procédurales paste et rustversion chargeaient une
  seconde libc statique dans rustc, avec la même instruction fautive de
  libc.a dans les deux processus. Le script de lien libc.so sélectionne
  musl dynamique pour ces objets partagés. La construction reprend sans
  désactiver les macros ni les optimisations de la cible.
- Premier essai abouti dans `target/physique/os16/test-u8MY`. ELF de SHA-256
  `9e3bcc3944ee30cd9dc8529bfcc5930ba23268547952e3ef94edf0bb89e2a327`
  retrouvé après extinction dans le disque virtuel. Assemblage du chargeur
  BIOS sur le PC, second démarrage sous KVM et UTIMENS_CARGO_OK. Cette
  première archive était sans tampon Git. Ne pas l'utiliser comme candidate.

### Rejouer depuis un commit

Le PC doit disposer de la nightly épinglée, de rust-src, des outils LLVM et
du cache public Cargo du build. Les quatre archives officielles musl `rustc`,
`cargo`, `rust-std` et `rust-src` sont nommées `<composant>.tar.xz` dans
`nightly`. Le script indique l'URL en cas d'absence et contrôle chaque
SHA-256 sur le manifeste de rustup installé. Le stage graphique fournit
BusyBox, libgcc_s, zlib et zstd. Le chargeur musl vient du système cible.
Utiliser deux répertoires de résultat neufs, hors de /tmp sur ce poste.

```bash
d=$PWD/target/physique
export TMPDIR="$d"
env -u BO_RR_INDEX cargo bootimage
boot=$PWD/target/x86_64-bouchaud_os/debug/bootimage-bouchaud-os.bin
python3 tools/ci/rustrover/noyau.py "$boot" "$d/dev16" "$d/chargeur" \
    "$HOME/.local/share/bouchaud-lab/runtimes/stage-tout2" "$d/nightly" "$d/compilation"
tools/ci/rustrover/demarre_noyau.sh "$d/compilation" "$d/redemarrage"
```

Le noyau compilé est la cible BIOS de développement, optimisation du
dépôt conservée, informations de débogage et compilation incrémentale
désactivées pour tenir dans le RAMFS. Le PC prépare les sources du commit
HEAD et l'image de données. Le premier invité compile et écrit l'ELF dans
/persist. Le PC recoupe l'empreinte invitée avec le contenu du disque et
assemble le chargeur vendored autour de cet ELF. Le second invité doit
annoncer le commit attendu et exécuter la sonde sur un disque vierge.
Aucune clé de signature et aucun disque physique ne sont exposés aux VM.

**QEMU/KVM, 02 h 59** · Rejeu depuis les sources Git `61198463dfab`.
Cargo termine en 3 min 09 s. ELF de 10 287 808 octets, même empreinte
dans l'invité et sur le PC. Les sorties privées sont `target/physique/natif17`
et `target/physique/demarrage17`. Le second démarrage identifie la révision
et termine la sonde avec le statut 0.

```text
NOYAU_NATIF_KVM_OK 4950c0534897ff961c90672d81f559e1afa9eb9072bba6c581e5da20fcb5a002
NOYAU_NATIF_BOOT_KVM_OK 61198463dfab 4950c0534897ff961c90672d81f559e1afa9eb9072bba6c581e5da20fcb5a002
```

**PHYSICAL** · Le Trigkey reste sur le slot B `da5cc71ebd80` avec le projet
ouvert. Ce test n'installe aucune mise à jour et ne qualifie ni l'UEFI ni
la publication GitHub depuis l'invité. La porte FULL reste inchangée.

## Arborescence et terminal de RustRover

**PHYSICAL** · Le journal du profil temporaire contient des
ClassNotFoundException pour les plugins de bases de données, JavaScript,
débogage et d'autres modules retirés. À 03 h 04, le shell et le fichier
Rust restent accessibles. Project indique encore Loading. Les fichiers de
diagnostic temporaires créés dans /tmp ont été retirés. La configuration
du profil n'a pas été modifiée pendant ce diagnostic.

**HOST** · Le générateur contrôle les JAR déclarés et les modules requis.
Quand le stage omet un plugin, le cache plugin-classpath.txt de la distribution
complète est exclu de l'archive. Les préférences du poste et l'original de
JetBrains restent inchangés. Le paramètre explicite `--jit-c1` limite le JIT
pour le processus de l'IDE uniquement et demeure un contournement de LAB.

**QEMU/KVM** · La première suppression du cache a révélé l'absence de
nativeDebug, requis par le plugin Rust. Après son ajout, la trace de
RustRover Customization remontait à WhatsNew puis à intellij.platform.ui.jcef.
L'assemblage suivant rétablit les JAR Java de JCEF, avec le navigateur
Chromium embarqué désactivé sur le JRE Alpine. Il ouvre le projet, déplie
src et détecte /usr/lib/rust/bin/cargo. Le profil KVM neuf n'a pas eu
besoin de disabled_plugins.txt. Le runtime Alpine, le serveur HTTP intégré,
le suivi de fichiers et le module facultatif Debugger MCP Toolset soulèvent
encore des avertissements. Le démarrage de l'IDE ne qualifie pas le débogueur.

### Reproduire le volume graphique du banc

Utiliser des chemins neufs dans un espace privé du PC. `dev14` est le
stage du volume physique. `rr` doit correspondre à la même distribution
Linux 2026.3.2. Conserver les anciens index et blocs signés.

```bash
d=$PWD/target/physique
export TMPDIR="$d"
rr=$HOME/.local/share/bouchaud-lab/runtimes/rustrover-dl/ex/RustRover-2026.3.2
s=$d/stage-atelier
cmp "$rr/product-info.json" "$d/dev14/opt/rustrover/product-info.json"
mkdir "$s"
cp -a "$d/dev14"/{usr,bin,opt,etc} "$s/"
cp -rL "$rr/plugins/nativeDebug-plugin" "$s/opt/rustrover/plugins/"
mkdir "$s/opt/rustrover/plugins/jcef-plugin"
cp -rL "$rr/plugins/jcef-plugin/lib" "$s/opt/rustrover/plugins/jcef-plugin/"
python3 tools/paquets/prepare_rustrover.py "$s" --jit-c1
python3 tools/paquets/volume_rustrover.py "$s" "$d/blocs-atelier" "$d/atelier.index" 127.0.0.1
python3 tools/ci/test_volume_rustrover.py
python3 tools/ci/run_rustrover_volume.py "$d/chargeur" "$d/atelier.index" "$d/blocs-atelier" \
    "$d/bureau-atelier" --logiciels "$s/opt/rustrover/bin/rustrover.png" \
    --atelier "$d/compilation" --interactif
```

Le volume d'essai rr19 fait 2 139 453 440 octets, en 256 blocs. Le banc
ajoute les outils, les sources et le cache Cargo au disque virtuel séparé.
L'option interactive laisse le moniteur local mon.sock disponible après la
capture. La navigation depuis Welcome et les confirmations restent manuelles.
Ouvrir /home/atelier/bouchaud-os et son terminal. Le dossier voisin
/home/atelier/projet exerce le module update-core avec `cargo run --offline`.

Le premier essai depuis le terminal a compilé le programme puis le contrôle
exec-world-writable a refusé le lancement du binaire en 0777. Le noyau
retournait toujours 022 à umask sans l'appliquer à la création. `0c629be7`
conserve le masque par processus, le copie au fork, l'applique à openat
et mkdirat et teste son héritage. La règle d'exécution reste en place.

**QEMU/KVM, 03 h 13** · Le noyau corrigé a chargé les 3 161 fichiers du
volume rr19. Avec le projet de test ouvert, le terminal intégré a lancé
`cargo run --offline`. La première exécution a affiché `ATELIER_AB_OK`.
Ouverture de src/main.rs dans l'arbre, édition du println, Ctrl+S puis
nouvelle exécution. Sortie `ATELIER_AB_OK depuis rustrover`. Les PID 49 et
61 ont terminé avec le code 0. Le script de test n'a pas modifié le mode du
binaire. La même session a démarré Codex et changé la sélection au clavier
puis quitté par Ctrl+C. Aucune connexion au service. Captures privées dans
`target/physique/gui20`, dont resultat.png, modifie.png et codex-bas.png.

**QEMU/KVM, banc indépendant** · La seconde compilation avec les sondes
utimens et umask a construit le noyau `0c629be742bf` en 3 min 09 s.
L'ELF de 10 288 496 octets a le SHA-256
`22fa9596aeaa54be9e8e222839c7cde4f55823ce16bcea72ba07d1b66834b7c5`.
Le redémarrage avec le chargeur assemblé sur le PC a confirmé ce commit
et les deux sondes. Voir natif20 et demarrage20 sous target/physique.
Les sources du premier noyau constructeur incluaient les modifications
locales ensuite commitées dans 0c629be7.

## IDE et compilateur dans la même image de laboratoire

`700c04ed71c6` ajoute un deuxième index facultatif BO_RR_RUST_INDEX,
lié comme BO_RR_INDEX à la construction du noyau. Aucun secret du HOME
du PC n'est nécessaire. Conserver les deux index, le logo et les blocs
hors Git. L'index de la chaîne Rust ne se substitue pas à celui de l'IDE.
Les deux archives sont vérifiées avant montage. Le volume est en RAM et
le cache Cargo est alimenté par les archives dont les sommes ont été
vérifiées pendant la préparation du banc. Le terminal reçoit CARGO_HOME,
CARGO_PROFILE_DEV_DEBUG=0 et CARGO_INCREMENTAL=0.

Reproduction avec le résultat de noyau.py dans natif20 et l'arborescence
RustRover préparée avec --jit-c1 dans dev19. Garder rr19.index et ses blocs
dans le même jeu de données. Le banc local utilise 127.0.0.1. Pour le LAB,
générer les deux index avec l'adresse du miroir du laboratoire.

```sh
d="$PWD/target/physique"
tools/ci/rustrover/prepare_rust.sh "$d/natif20" "$d/rust21"
python3 tools/paquets/volume_rustrover.py "$d/rust21" "$d/rr-gz16" "$d/rust21.index" 127.0.0.1 --rust
python3 tools/ci/run_rustrover_volume.py "$d/chargeur" "$d/rr19.index" "$d/rr-gz16" "$d/gui21" \
    --logiciels "$d/dev19/opt/rustrover/bin/rustrover.png" \
    --atelier "$d/natif20" --rust-index "$d/rust21.index" --interactif
```

**HOST** · Les neuf tests de test_volume_rustrover.py passent.

**QEMU/KVM** · 256 blocs pour l'IDE, 83 pour les outils (693 555 200
octets). La corruption du premier bloc Rust a déclenché le refus SHA
avant montage dans alter21b. En positif, 5 776 fichiers montés dans gui21.
Le terminal de RustRover a exécuté le programme de test avec
`cargo run --offline` en 2,76 s, sortie ATELIER_AB_OK, code 0.
La synchronisation automatique dans Build rencontre une erreur de format
d'exécutable sur intellij-rust-native-helper. Le terminal utilise Cargo
directement. Cette preuve ne qualifie ni la synchronisation ni FULL.

## Trigkey et commande commune de compilation

**PHYSICAL** · Le Physical Lab a déployé `700c04ed71c6` par OTA signée
(séquence 1797128595, slot B vers A). Le Trigkey a confirmé sa santé,
recovery=false, sans cycle d'alimentation. Rapport du run
`20261213-032315-700c04ed71c6` avec QUALIFIE_PHYSIQUE et 9 contrôles PASS.
Le slot B de retour contient da5cc71ebd80. Voir le
[jalon de déploiement](https://github.com/bcharthur/bouchaud-os/issues/417#issuecomment-7664447087).
Le clic BRDP sur le logo de Logiciels lance le chargement des deux volumes.
Le retour au bureau après l'OTA demande un nouveau chargement et un nouveau
clone. Ne jamais redémarrer sans avoir sauvegardé les modifications.

**QEMU/KVM** · `c6a12f45c22a` est le commit des sources compilées dans
natif22. Il ajoute une commande utilisable dans le terminal intégré,
depuis la racine du dépôt. Le banc noyau.py utilise cette même commande
dans une VM hors réseau. Les options tests et noyau exécutent une seule
des deux étapes. Sans option, un échec des tests arrête la construction.

```sh
/bin/sh tools/ci/rustrover/atelier.sh
```

Huit tests de tools/update/test_ab.rs passés et aucun ignoré, puis
`cargo build --offline --locked -j2` en 3 min 02 s. Empreinte SHA-256
du noyau produit et relu sur le disque virtuel par le PC
`7436544e0b0ee619d4ff3440eab3d9686edc2c60f066ed98c3f82745fbeb88ed`.
Après assemblage BIOS sur le PC, le deuxième invité (demarrage22) a
annoncé le bon commit, UTIMENS_CARGO_OK et UMASK_CARGO_OK, code 0.
Ces tests simulent les coupures en mémoire. La commande ne génère ni
n'installe de mise à jour UEFI et ne modifie aucun slot A/B.

## Saturation physique et correctif du RAMFS

**PHYSICAL · slot A, 700c04ed71c6** · Le Trigkey a cloné main en HTTPS
depuis le pseudo-terminal de la sonde, puis récupéré la branche de travail
au commit c6a12f45. Le projet ouvert dans RustRover a rempli les 16 384
entrées de la table. Le terminal intégré a signalé ENOSPC dès mkdir target.
Le retrait de la copie temporaire de la bibliothèque standard dans le cache
intellij-rust de cette session a libéré 1 900 entrées. Après cette intervention,
les 8 tests A/B ont été compilés et exécutés dans le terminal intégré. État
Git propre avant l'OTA suivante. Voir [le relevé de #417](https://github.com/bcharthur/bouchaud-os/issues/417#issuecomment-7664787123).

**Correctif 6302e6eb** · La table grandit par tranches de 512 inodes sans
déplacer les précédents. Le plafond de ressources est de 65 536, distinct
de la longueur allouée. Une liste libre permet la réutilisation. Les enfants
sont chaînés par dossier, dans l'ordre des indices utilisé par getdents64.
Une lecture de répertoire ou une recherche de nom ne parcourt plus tous les
inodes. Création, unlink, déplacement, échange et remplacement entretiennent
ces listes. La limite du stockage persistant reste indépendante.

**QEMU/KVM** · La sonde ramfs-atelier-probe du banc natif a créé 16 896
fichiers dans 132 sous-dossiers, échangé et remplacé des entrées entre
dossiers, supprimé les fichiers pendant readdir et retrouvé exactement
le compte libre initial. Le premier processus du banc a été interrompu sur
le PC. Le rejeu natif23b a construit l'ELF mais la console série a intercalé
des traces disque dans le bilan libtest. Le banc a refusé la preuve.
`f55f3cac42d0` réémet le bilan en une fois, contrôle aussi le code de sortie
du processus et conserve la vérification des résultats.

Rejeu natif23c avec noyau constructeur 6302e6eb et sources f55f3cac.
RAMFS_ATELIER_OK, 8 tests A/B réussis sans exclusion, construction en
2 min 56 s. SHA-256 de l'ELF vérifié dans l'invité et sur le PC
`3c0b77702d19b6713b555fffe6de2a7f1ae6d5181f10205573bc6b36badf0e3b`.
Démarrage KVM demarrage23c du noyau après assemblage BIOS sur le PC.
Commit f55f3cac42d0, UTIMENS_CARGO_OK, UMASK_CARGO_OK, sortie 0.

**PHYSICAL · slot B, f55f3cac42d0** · Première construction interrompue
avant publication. Déploiement signé réussi au rejeu du Physical Lab
`20261213-040741-f55f3cac42d0`, séquence 1797131261. Le Trigkey a
confirmé sa santé sans cycle d'alimentation, recovery=false, verdict
QUALIFIE_PHYSIQUE avec 9 contrôles PASS. Le slot A sain reste accessible
au mécanisme de retour. Cette image UEFI du LAB est construite sur le PC.

## Bouchaud OS ouvert dans RustRover sur le Trigkey

**PHYSICAL · session du 13 décembre, 04 h 49, f55f3cac42d0** · Laisser la
machine allumée. Le volume, les caches, les réglages, les sources et le
binaire produit restent en RAM. Ne pas redémarrer sans sauvegarde du travail.
La session est root, sans secrets de GitHub ni de fournisseur d'IA transférés.
Aucun abonnement souscrit. RustRover a affiché un essai de 30 jours.

Après un démarrage à froid du profil LAB, garder le miroir des blocs
accessible. Applications → Logiciels → logo RustRover. Environ quinze
minutes pour cette session, jusqu'à la fin des 339 blocs. Le contrat
JetBrains 2.0 a été accepté avec autorisation et les statistiques
facultatives refusées. Pour le clone initial, vérifier que /home/atelier
n'existe pas. Les commandes suivantes sont à saisir une par une dans le
Terminal du bureau, en vérifiant chaque sortie. La sonde attend le commit
45c8d2c6 sur main. Si main avance, vérifier la nouvelle référence sur
GitHub avant de reconstruire la sonde. Ne pas réexécuter sur un clone existant.

```text
exec /bin/sh /usr/share/bouchaud/pty/test.sh
exec /usr/bin/git -C /home/atelier/projet remote set-branches --add origin codex/consolidation-runtimes
exec /usr/bin/git -C /home/atelier/projet fetch --depth=1 origin codex/consolidation-runtimes
exec /usr/bin/git -C /home/atelier/projet switch --track origin/codex/consolidation-runtimes
exec /usr/bin/git -C /home/atelier/projet rev-parse HEAD
exec /bin/busybox mv /home/atelier/projet /home/atelier/bouchaud-os
```

La branche était à f55f3cac42d009257ade0833ab1f7b1a3c0177ba au moment
de l'essai. Le commit de passation suivant ne figure donc pas dans ce
clone de profondeur 1. Le clonage est passé par Git dans un pseudo-terminal
Java du Trigkey. Dans RustRover, Open → /home/atelier/bouchaud-os.
Confiance donnée à ce seul projet. Sélection du manifeste Cargo proposé.
Ctrl+Maj+N trouve ramfs.rs par nom ou src/main.rs par chemin. Le panneau
Structure donne accès aux modules et symboles. Après un changement de fenêtre,
laisser le temps au terminal de prendre le focus avant la saisie par BRDP.

Depuis le terminal intégré dans le dépôt, sans vider aucun cache de l'IDE,
`/bin/sh tools/ci/rustrover/atelier.sh tests` a compilé et exécuté les huit
tests A/B, aucun ignoré. Puis `/bin/sh tools/ci/rustrover/atelier.sh noyau`
a construit le noyau BIOS de développement hors ligne en environ trois
minutes avec avertissements. Le fichier est
`target/x86_64-bouchaud_os/debug/bouchaud-os`. SHA-256 physique
`3cd1d9b1bbffe4d1b559c5349cfdf8b3d226b719ced32c6a885d07291e2c467c`.
Le contrôle local sha256sum -c a signalé un caractère mal transcrit dans
la première lecture de la capture. Après comparaison par cmp et correction
du relevé, le contrôle du même fichier a réussi. Le résultat diffère de
l'ELF KVM construit dans une autre arborescence. La reproductibilité
binaire et le démarrage de cet ELF physique ne sont pas établis. Le système
UEFI actif est toujours le candidat signé. df -i a mesuré 19 043 entrées
occupées et 46 493 disponibles après la construction.

Le même terminal a lancé Codex et navigué entre les modes de connexion
avec les flèches. Sortie par Ctrl+C, sans authentification. Puis
`cargo new --vcs none demonstration` depuis /home/atelier, suivi de
`cargo run --offline` dans demonstration. Ouverture de son src/main.rs
dans l'éditeur par chemin absolu, autorisation d'édition de ce seul fichier,
modification du println, Ctrl+S et nouvelle exécution. Le programme affiche
« Hello, world! depuis Bouchaud OS sur le Trigkey ». Retour au dépôt,
état Git propre, relance de target/test_ab réussie, src/main.rs au premier
plan et src/fs/ramfs.rs dans le second onglet.

La vue Project reste sur Loading. Build → Sync signale Exec format error
sur intellij-rust-native-helper, binaire statique à adresse fixe hors du
créneau utilisateur. Le journal de l'IDE signale aussi des exceptions
JBCefApp. Leur lien avec Loading reste indéterminé. La démonstration porte
sur l'éditeur et le terminal intégré. Les boutons Run/Debug, le navigateur
intégré, les agents authentifiés, Claude Code dans l'IDE, le push depuis
le Trigkey, la persistance du clone et FULL restent non qualifiés.
Captures BRDP privées sous target/physique, dont final-hd23.png, tests23.png,
noyau23.png, verification23.png, modifie23.png et codex-bas23.png.
