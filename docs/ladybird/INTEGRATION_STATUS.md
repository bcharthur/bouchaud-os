# Etat d'integration de Ladybird

> Archive · intégration à l’époque de ce rapport. Pour le périmètre du 4 décembre 2026, consulter la [référence courante](../current/STATUS_CURRENT.md).

<!--
  CE FICHIER EST GENERE. Ne pas le modifier a la main entre les balises
  MESURE:DEBUT et MESURE:FIN : `tools/verifie-integration-ladybird.py` les
  compare a une mesure fraiche et echoue si elles different.

      python3 tools/ladybird/mesure-integration.py --ecris

  Le tableau et les items vivent dans `tools/ladybird/mesure-integration.py`.
-->

## Deux chiffres, et non un seul

Une premiere version melangeait deux questions tres differentes sous un seul
pourcentage, et le resultat etait faux dans le sens habituel : vers le haut.

Un garde-fou statique qui rend zero prouve qu'un **contrat** est respecte --
qu'une fonction existe, qu'elle est appelee au bon endroit. Il ne prouve rien
du tout sur le fait que Ladybird sache s'en servir. Les compter ensemble
donne un chiffre qui monte quand on ajoute des gardes, c'est-a-dire l'inverse
de ce qu'on veut mesurer.

| Indicateur | Ce qu'il compte |
|---|---|
| **couverture des contrats** | ce que les gardes et les bancs tiennent |
| **integration fonctionnelle** | ce que le NAVIGATEUR sait faire |

Pour le second, une garde statique ne donne **aucun** point.

## Les quatre niveaux de preuve

| Niveau | Ce qu'il prouve |
|---|---|
| `STATIC_CONTRACT` | le code respecte un contrat. Rien sur le comportement |
| `HOST_RUNTIME` | du code a tourne sur l'hote -- pas le navigateur |
| `QEMU_RUNTIME` | le comportement a ete observe dans une execution reelle |
| `PHYSICAL_RUNTIME` | observe sur la TRIGKEY |

Seuls les deux derniers comptent pour l'integration fonctionnelle.

## Les etats

| Etat | Ce qu'il veut dire |
|---|---|
| `OK` | la preuve a ete faite, au niveau indique |
| `CABLE` | le chemin existe dans la chaine de portage -- **pas** qu'il marche |
| `PHYSICAL_OLD` | vu sur la machine a la date indiquee. **A REVALIDER** : une |
| | build d'il y a une semaine ne dit rien de la branche courante |
| `NON MESURE` | aucune preuve. Pas « ca ne marche pas » : « on ne sait pas » |
| `ECHEC` | la preuve a ete rejouee et elle est rouge |

`NON MESURE` est la colonne la plus utile du tableau : c'est la liste de ce
qu'il reste a instrumenter.

## Mesure

<!-- MESURE:DEBUT -->

    couverture des contrats     22/22  (100 %)
    integration fonctionnelle   28/34  (82 %)

    dont a revalider physiquement   3
    dont en ECHEC                   1

    dernier run CI lu : 37526620689  (2026-10-06, claude/ladybird-observability-performance @ 75643fb0)

| Element | Etat | Niveau | Preuve | Ce qu'elle dit |
|---|---|---|---|---|
| Reseau physique (RTL8168) *(infra)* | **OK** | `STATIC_CONTRACT` | `garde:verifie-pilote-rtl8168` | garde verte |
| Verdict reseau *(infra)* | **OK** | `STATIC_CONTRACT` | `garde:verifie-verdict-reseau` | garde verte |
| Supervision des processus *(infra)* | **OK** | `HOST_RUNTIME` | `hote:test_supervision` | test result: ok. 12 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out |
| Roles des binaires livres *(infra)* | **OK** | `HOST_RUNTIME` | `hote:test_roles_livres` | test result: ok. 6 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out |
| Fautes de page par processus *(infra)* | **OK** | `HOST_RUNTIME` | `hote:test_fautes` | test result: ok. 13 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out |
| Fautes de page raccordees au noyau *(infra)* | **OK** | `QEMU_RUNTIME` | `qemu:tools/ci/run_fautes_demande.sh:FAUTES_DEMANDE_OK` | banc tools/ci/run_fautes_demande.sh (marqueur FAUTES_DEMANDE_OK) |
| Topologie CPU annoncee *(infra)* | **OK** | `HOST_RUNTIME` | `hote:test_cpu_topologie` | test result: ok. 11 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out |
| Topologie CPU raccordee *(infra)* | **OK** | `QEMU_RUNTIME` | `qemu:tools/ci/run_topologie_cpu.sh:TOPOLOGIE_CPU_OK` | banc tools/ci/run_topologie_cpu.sh (marqueur TOPOLOGIE_CPU_OK) |
| Ce que voit l'anneau 3 *(infra)* | **OK** | `QEMU_RUNTIME` | `qemu:tools/ci/run_topologie_cpu.sh:VOIR_CPU` | banc tools/ci/run_topologie_cpu.sh (marqueur VOIR_CPU) |
| Fenetre de pile initiale *(infra)* | **OK** | `HOST_RUNTIME` | `hote:test_pile_initiale` | test result: ok. 10 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out |
| Cout d'un exec *(infra)* | **OK** | `QEMU_RUNTIME` | `qemu:tools/ci/run_cout_exec.sh:COUT_EXEC_OK` | banc tools/ci/run_cout_exec.sh (marqueur COUT_EXEC_OK) |
| Profil de demarrage *(infra)* | **OK** | `HOST_RUNTIME` | `hote:test_demarrage` | test result: ok. 11 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out |
| Vue Services *(infra)* | **OK** | `STATIC_CONTRACT` | `garde:verifie-fenetre-services` | garde verte |
| Cycle de vie des onglets *(infra)* | **OK** | `STATIC_CONTRACT` | `garde:verifie-lifecycle-pages` | garde verte |
| Frontend UI/Bouchaud (chrome hors WebContent) *(infra)* | **OK** | `STATIC_CONTRACT` | `garde:verifie-ui-bouchaud` | garde verte |
| Chaine de preparation Ladybird *(infra)* | **OK** | `STATIC_CONTRACT` | `garde:verifie-chain-ladybird` | garde verte |
| Renommage POSIX (rename/renameat/renameat2) *(infra)* | **OK** | `HOST_RUNTIME` | `hote:test_renommage` | test result: ok. 7 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out |
| Cache jetable de la persistance (decision) *(infra)* | **OK** | `HOST_RUNTIME` | `hote:test_cache_jetable` | test result: ok. 10 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out |
| Cache jetable de la persistance (deux demarrages) *(infra)* | **OK** | `QEMU_RUNTIME` | `qemu:tools/ci/run_persist_cache.sh:PERSIST_CACHE_OK` | banc tools/ci/run_persist_cache.sh (marqueur PERSIST_CACHE_OK) |
| Horloge audio OSS (AC'97, ODELAY/SYNC) *(infra)* | **OK** | `QEMU_RUNTIME` | `qemu:tools/ci/run_oss_horloge.sh:OSS_HORLOGE_CHAINE_OK` | banc tools/ci/run_oss_horloge.sh (marqueur OSS_HORLOGE_CHAINE_OK) |
| Faute non canonique : programme tue, noyau vivant *(infra)* | **OK** | `QEMU_RUNTIME` | `qemu:tools/ci/verdict_os_primitives.sh:FAUTE_NONCANONIQUE_OK` | banc tools/ci/verdict_os_primitives.sh (marqueur FAUTE_NONCANONIQUE_OK) |
| Matrice de securite des roles (vrais appels systeme) *(infra)* | **OK** | `QEMU_RUNTIME` | `qemu:tools/ci/run_matrice_roles.sh:MATRICE_ROLES_OK` | banc tools/ci/run_matrice_roles.sh (marqueur MATRICE_ROLES_OK) |
| Ladybird construit | **OK** | `QEMU_RUNTIME` | `ci:ladybird-native-browser.yml:bouchaud-ladybird-native-browser` | artefact bouchaud-ladybird-native-browser produit au run 37526620689 |
| BrowserHost demarre | **OK** | `QEMU_RUNTIME` | `ci-jalon:BROWSER_HOST_START` | atteint au run 37526620689 |
| BrowserHost initialise | **OK** | `QEMU_RUNTIME` | `ci-jalon:BROWSER_HOST_INITIALIZED` | atteint au run 37526620689 |
| Frontend pret (UI/Bouchaud) | **OK** | `QEMU_RUNTIME` | `ci-jalon:BOUCHAUD_UI_V1_READY` | atteint au run 37526620689 |
| WebContent sans chrome | **OK** | `QEMU_RUNTIME` | `ci-jalon:BOUCHAUD_UI_WEBCONTENT_CHROME 0` | atteint au run 37526620689 |
| Pont GUI etabli (navigateur) | **OK** | `QEMU_RUNTIME` | `ci-jalon:[LB:UI] canal_gui=notifier` | atteint au run 37526620689 |
| Document charge | **OK** | `QEMU_RUNTIME` | `ci-jalon:[LB:NAV] onglet=1 document_charge` | atteint au run 37526620689 |
| Trame presentee par le Compositor | **OK** | `QEMU_RUNTIME` | `ci-jalon:BOUCHAUD_UI_FIRST_FRAME onglet=1` | atteint au run 37526620689 |
| Bac a sable verifie (WebContent) | **OK** | `QEMU_RUNTIME` | `ci-jalon:[LB:SANDBOX] service=WebContent role=rendu` | atteint au run 37526620689 |
| Canvas 2D | **OK** | `QEMU_RUNTIME` | `ci-jalon:HOST_CANVAS OK` | atteint au run 37526620689 |
| Image PNG decodee et affichee | **OK** | `QEMU_RUNTIME` | `ci-jalon:HOST_IMAGE OK` | atteint au run 37526620689 |
| iframe | **OK** | `QEMU_RUNTIME` | `ci-jalon:HOST_IFRAME OK` | atteint au run 37526620689 |
| JavaScript | **OK** | `QEMU_RUNTIME` | `ci-jalon:HOST_CANVAS OK` | atteint au run 37526620689 |
| WebWorker | **OK** | `QEMU_RUNTIME` | `ci-jalon:HOST_WORKER_FUNCTIONAL_GLOBAL OK pong` | atteint au run 37526620689 |
| JavaScript (17 comportements executes) | **OK** | `QEMU_RUNTIME` | `ci-jalon:HOST_JS_OK` | atteint au run 37526620689 |
| JPEG / GIF / WebP (pixels verifies) | **OK** | `QEMU_RUNTIME` | `ci-jalon:HOST_IMAGES_OK codecs=11/11 fond=1 echelle=1 reutilise=1` | atteint au run 37526620689 |
| background-image CSS | **OK** | `QEMU_RUNTIME` | `ci-jalon:HOST_IMAGES_OK codecs=11/11 fond=1 echelle=1 reutilise=1` | atteint au run 37526620689 |
| Image redimensionnee | **OK** | `QEMU_RUNTIME` | `ci-jalon:HOST_IMAGES_OK codecs=11/11 fond=1 echelle=1 reutilise=1` | atteint au run 37526620689 |
| Profil persistant (XDG sous /persist/ladybird) | **OK** | `QEMU_RUNTIME` | `ci-jalon:[LB:PROFILE] config=/persist/ladybird/config/Ladybird/Profiles/default` | atteint au run 37526620689 |
| Defilement asynchrone (molette reelle) | **OK** | `QEMU_RUNTIME` | `ci-jalon:HOST_SCROLL_CHAINE OK` | atteint au run 37526620689 |
| HTTPS / TLS | **PHYSICAL_OLD** | `PHYSICAL_RUNTIME` | `physique:2026-09-18:bb(8)` | bb(8) (2026-09-18, commit a36b3e4) |
| HTTP / RequestServer | **PHYSICAL_OLD** | `PHYSICAL_RUNTIME` | `physique:2026-09-18:bb(8)` | bb(8) (2026-09-18, commit a36b3e4) |
| Plusieurs onglets | **PHYSICAL_OLD** | `PHYSICAL_RUNTIME` | `physique:2026-09-19:photo` | photo (2026-09-19, commit 3c7e726) |
| Cookies et localStorage (SQLite) apres redemarrage | **OK** | `QEMU_RUNTIME` | `ci-jalon:LADYBIRD_CACHE_REDEMARRAGE_OK` | atteint au run 37526620689 |
| Cache disque | **OK** | `QEMU_RUNTIME` | `ci-jalon:[LB:CACHE] disque=oui` | atteint au run 37526620689 |
| Cache HTTP relu apres redemarrage du navigateur | **OK** | `QEMU_RUNTIME` | `ci-jalon:LADYBIRD_CACHE_REDEMARRAGE_OK` | atteint au run 37526620689 |
| Lien Compositor coupe : reprise sans crash | **OK** | `QEMU_RUNTIME` | `ci-jalon:HOST_LIEN_CHAINE OK` | atteint au run 37526620689 |
| Endurance 10 min sans crash Compositor | **OK** | `QEMU_RUNTIME` | `ci-jalon:LADYBIRD_ENDURANCE_OK` | atteint au run 37526620689 |
| WPT smoke (50 fichiers compares a Linux) | **ECHEC** | `QEMU_RUNTIME` | `ci-jalon:LADYBIRD_WPT_OK` | JAMAIS ATTEINT au run 37526620689 |
| Isolation de site (top-level) | **OK** | `QEMU_RUNTIME` | `ci-jalon:HOST_ISOLATION_CHAINE OK` | atteint au run 37526620689 |
| Audio (/dev/dsp depuis WebContent) | **OK** | `QEMU_RUNTIME` | `ci-jalon:HOST_AUDIO_CHAINE OK` | atteint au run 37526620689 |
| WebWorker : batterie de dix comportements | **OK** | `QEMU_RUNTIME` | `ci-jalon:HOST_WORKER_BATTERIE OK 10/10` | atteint au run 37526620689 |
| GPU | **NON MESURE** | `—` | `—` | --force-cpu-painting |
| Latence interactive sous charge | **NON MESURE** | `—` | `—` | non mesuree |

<!-- MESURE:FIN -->
