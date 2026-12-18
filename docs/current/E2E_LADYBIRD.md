# Parcours E2E du Navigateur (`BOUCHAUD_E2E_LADYBIRD_V1`)

Un seul jeu de parcours décrit ce que fait un utilisateur : `tools/e2e/ladybird/scenarios.json`. Il est joué tel quel par chaque environnement.

## Ce qui est commun et ce qui ne l'est pas

| Élément | Commun à tous les environnements |
|---|---|
| Définition des parcours, critères de succès, métriques | oui (`scenarios.json`) |
| Orchestrateur, analyse, structure des rapports | oui (`e2e.py`, Python seul, Linux et Windows) |
| Site de référence (recherche, résultats, articles, onglets) | oui (`fixture.py`, servi par l'hôte, joint en `10.0.2.2`) |
| Préparation du disque | oui (`prepare_disque.py`) : depuis l'artefact CI, ou depuis le `ladybird-browser.img` de `run.ps1` |
| Options QEMU (accélérateur, modèle CPU) | **non** : `arguments_qemu`, le seul point qui dépend de l'environnement |
| Valeurs de performance | **jamais mélangées** entre TCG, KVM, WHPX et matériel |

## Les gestes empruntent le chemin réel

Souris PS/2 et clavier passent par le moniteur QEMU, en TCP local, aussi portable sous Windows. Ils traversent :

- les pilotes du noyau ;
- le gestionnaire de fenêtres ;
- Atelier ;
- Navigateur.

Le navigateur est ouvert **par le menu Démarrer**, à partir de la géométrie que l'Atelier publie. Les raccourcis sont ceux du chrome (Ctrl+L, Ctrl+T, Ctrl+W, Ctrl+Tab, Alt+←/→), traduits en touches physiques AZERTY : Ctrl+W se tape sur la touche Z.

Ce que chaque preuve établit, et ce qu'elle n'établit pas :

- un document chargé ne prouve pas des pixels visibles : chaque page de référence porte un **bloc de couleur unique**, cherché dans la capture d'écran ;
- une capture ne prouve pas que le clavier fonctionne : chaque geste est suivi d'un marqueur du navigateur ;
- un processus vivant ne prouve pas qu'il progresse : on attend des événements datés.

## Parcours

| Id | Parcours | État de cette version |
|---|---|---|
| E2E-01 | Démarrage : CPU, ordonnanceur, battement, bureau | implémenté |
| E2E-02 | Ouverture par le menu, première trame, page d'accueil **visible** | implémenté |
| E2E-03 | Refus d'un certificat **expiré** signé par une autorité de confiance (`RS_ECHEC code=60` et page jamais servie) | implémenté, **déterministe** ; `NON_MESURABLE` sans matériel TLS de banc |
| E2E-03W | HTTPS réel (example.com) | implémenté ; `BLOCKED_EXTERNAL` si example.com manque |
| E2E-03X | Refus du certificat expiré d'un site externe réel (expired.badssl.com) | implémenté, **jamais bloquant** |
| E2E-04 | Recherche sur le site de référence : formulaire, résultats, lien, retour, avance | implémenté, bloquant |
| E2E-04G | Recherche Google réelle | implémenté, **jamais bloquant** ; consentement, CAPTCHA ou indisponibilité donnent `BLOCKED_EXTERNAL`, jamais un succès |
| E2E-05 | Onglets : ouverture, navigation par onglet, bascule **sans rechargement**, fermeture | implémenté |
| E2E-06 | Interactions de fenêtre | `NOT_RUN` : la zone utile du navigateur est publiée (`BOUCHAUD_ATELIER_FENETRE_CLIENT`), il reste le scénario de déplacement et de redimensionnement |
| E2E-07 | DOOM et Navigateur simultanés | `NOT_RUN` : non écrit |
| E2E-08 | Endurance | `NOT_RUN` : non écrit (les endurances existantes restent en CI) |
| E2E-09 | Persistance | `NOT_RUN` : non écrit |
| E2E-10 | Résilience à l'arrêt d'un WebContent | `NOT_RUN` : non écrit (couvert par `crash-rendu`) |

Statuts possibles : `PASS`, `FAIL`, `NOT_RUN`, `BLOCKED_EXTERNAL`, `NON_MESURABLE`. Une mesure absente reste `null`, jamais zéro.

## Commandes

- **Linux, CI** : job `ladybird / e2e parcours`, en matrice TCG et KVM SMP4, en **diagnostic** tant qu'il n'a pas été vu vert.

  ```
  python3 -I tools/e2e/ladybird/prepare_disque.py --artefact native-browser --certs /etc/ssl/certs/ca-certificates.crt --url http://10.0.2.2:18300/accueil.html --sortie disque-e2e.img
  python3 tools/e2e/ladybird/e2e.py --boot target/x86_64-bouchaud_os/debug/bootimage-bouchaud-os.bin --disque disque-e2e.img --accel kvm --smp 4 --sortie e2e
  ```

- **Windows (WHPX)** :

  ```
  .\tools\windows\Verifier-Ladybird.ps1 -Profil complet -Accel whpx -CpuCount 4
  ```

  Le script :
  - reconstruit le noyau et relève son SHA-256 ;
  - prépare le disque sans toucher `ladybird-browser.img` ;
  - joue les parcours ;
  - archive les rapports dans `target\e2e\<date>.zip`.

Rapports produits :

- `manifest.json` : commit, SHA du bootimage et du disque, version de QEMU, hôte, accélérateur demandé et **observé** (signature CPUID) ;
- `summary.json` ;
- `results.json` ;
- `performance.json` ;
- `failures.json` ;
- `serial.log` ;
- `qemu.stderr.log` ;
- `captures/*.png` ;
- `rapport.html`.

## Matrice

| Environnement | Exécution | Statut |
|---|---|---|
| QEMU TCG SMP4 | CI (`ladybird-native-browser.yml`) | diagnostic |
| QEMU KVM SMP4 | CI (`ladybird-native-browser.yml`) | diagnostic |
| QEMU WHPX SMP1, SMP2, SMP4 | `Verifier-Ladybird.ps1` sur la machine de l'utilisateur | `NOT_RUN` tant qu'aucun runner WHPX n'est connecté (les runners Windows hébergés n'ont pas WHPX) |
| Trigkey physique | adaptateur matériel à écrire | `NOT_RUN` |

## Première mesure

Sous TCG SMP2, en local, sur un disque sans navigateur :

- 11,1 s de temps mural hôte entre le lancement de QEMU et la première ligne du noyau (BIOS, puis chargement d'un noyau de 29 Mo) ;
- 5,5 s entre le noyau et le bureau, selon l'horloge de l'invité.

Le temps d'**avant** le noyau domine donc déjà sous TCG.

## Premier passage réel sous KVM (CI, 14/11, `a403de4`, SMP4, vrai Navigateur)

| Parcours | Verdict |
|---|---|
| E2E-01 démarrage | PASS |
| E2E-02 ouverture par le menu, page d'accueil **visible** | PASS |
| E2E-03 HTTPS réel et refus d'un certificat expiré | PASS |
| E2E-04 recherche | FAIL, voir ci-dessous |
| E2E-04G Google | FAIL, non bloquant |
| E2E-05 onglets, bascule sans rechargement | PASS |

Deux défauts du **banc**, corrigés :

1. **Zone persistante absente.** Le disque n'avait pas la zone de 128 Mio que `mkdisk.sh` ajoute. Sans `/persist`, le BrowserHost sortait avec le code 1, quatre fois de suite.
2. **E2E-04 : Entrée sur le lien qui avait le foyer.** La page de résultats est chargée et visible, mais Entrée ne navigue pas. Le banc **clique** désormais au milieu de la page, comme un humain, grâce à la zone utile que publie le gestionnaire de fenêtres. Il reste à établir si l'activation d'un lien au clavier manque dans Navigateur.

### E2E-03 rendu déterministe (14/11)

À 75fc27b et 3453bfe, `expired.badssl.com` a coupé la poignée TLS (`RS_ECHEC code=35`, *Broken pipe*) avant toute vérification. Le refus du certificat n'était alors **pas prouvé**. Élargir le motif « externe » à ce code aurait pu masquer un défaut de notre propre pile TLS.

Le refus est désormais prouvé sur le site de référence.

- **Le matériel** est généré **au moment du test**, jamais commité (`tools/verifie-cle-dev.py` refuse toute clé privée dans le dépôt). `python3 tools/e2e/ladybird/tls/genere_tls.py DOSSIER` produit :
  - une autorité de test ;
  - un certificat pour l'IP 10.0.2.2, expiré depuis le 02/01/2025, signé par cette autorité.

  Il passe par la bibliothèque `cryptography`, sinon par la CLI `openssl ca`.
- **L'autorité** n'est ajoutée qu'au magasin du disque E2E (`prepare_disque.py --ca-test`), jamais à une image livrée.
- **Le site de référence** sert la page en HTTPS avec ce certificat (`e2e.py --tls-dir`). On attend un `code=60` et **aucune** requête servie pour la page.
- **Sans matériel**, E2E-03 est `NON_MESURABLE`, jamais PASS.
  - La CI le génère et l'exige.
  - `Verifier-Ladybird.ps1` ne l'exige que s'il a pu être généré, et supprime les clés avant de produire l'archive à transmettre.
- **Le test hôte `RefusTls`** vérifie que le refus porte sur l'**expiration**, et non sur une autorité inconnue ou une extension manquante. Il a attrapé l'absence d'AKI/SKI dans la première version du certificat.

`expired.badssl.com` reste joué dans E2E-03X, en parcours non bloquant.

## Faux négatif E2E-02 et limites de couverture

Sur le candidat historique `ee311e02`, le document `accueil.html` est chargé à la ligne 510 et la première trame est émise ligne 514. Le collecteur parcourait le journal à partir de la trame et a manqué la ligne antérieure. Après le lancement du navigateur et de BrowserHost, le collecteur rapproche désormais les jalons du démarrage sans dépendre de leur ordre. Il exige le PID de fenêtre, l’onglet 1, la première trame et l’URL complète de la fixture. Un autre lancement invalide le groupe. Une capture de 20 000 pixels de la couleur attendue reste nécessaire. [Archive rouge](https://github.com/bcharthur/bouchaud-os/actions/runs/46140302365/artifacts/15263078403)

La reprise officielle et le parcours de diagnostic avec le collecteur corrigé donnent huit PASS, un FAIL optionnel et cinq NOT_RUN. E2E-04G reçoit HTTP 200 et termine le transfert du document principal. Le marqueur de fin reste absent. Les cinq scénarios non implémentés sont E2E-06 (fenêtre), E2E-07 (DOOM simultané), E2E-08 (endurance intégrée), E2E-09 (favoris persistants) et E2E-10 (arrêt de WebContent dans le parcours). Les succès dédiés de bureau ring 3, d’endurance et de crash de rendu restent des preuves distinctes. [Reprise officielle](https://github.com/bcharthur/bouchaud-os/actions/runs/46140302365/artifacts/15274117573) · [Parcours corrigé sur le BIOS vérifié](https://github.com/bcharthur/bouchaud-os/actions/runs/46172522153/artifacts/15274501495)

## E2E-04G et E2E-05 sous TCG (18/12, tête `ed0a8e78`, train #455)

Niveau de preuve : **TCG** (journal série de l'artefact `ladybird-e2e-tcg`). Rien n'est établi en KVM ni en PHYSICAL par cette analyse.

- **Pas de course cookie.** 115 `M9_RS_COOKIE_DEMANDE` pour 115 `M9_RS_COOKIE_RECU`, aucune requête restée en `RetrieveCookie` ; la correction `aec9107` tient. Aucune retransmission TCP côté invité (`[NET-TCP] retransmissions=0`).
- **E2E-04G** : la page de résultats Google est commitée et affichée (titre « Google Search ») mais le marqueur `document_charge` n'arrive pas en 180 s. Sur `ed0a8e78`, le WebContent de l'onglet fait ~900 000 `madvise` en 4,5 min (`[SYSCALL-TOP]`, `[PERF-APPELS]` : 4 000/s, le décommit des blocs du GC) puis retombe au repos ; sur `cba13262` il est au repos et c'est la réponse `async/folsrch` qui met 95 s à finir (`STORE` à 12:32:45) ; sur `399e7366` la même page charge en 143 s. Cause de la tempête non établie : Google réel et coût TCG ne sont ni prouvés ni écartés.
- **E2E-05** échouait par ricochet : tant que le WebContent de l'onglet 1 était pris, la navigation vers `article-1` n'a jamais démarré (`nav=10 evt=commit` sans `evt=start`, aucune requête). Un 04G lent privait donc un parcours bloquant de son onglet.
- **Décision de banc** (aucun seuil modifié) : E2E-04G est désormais joué **en dernier**, dans l'onglet actif dont le numéro est relevé. Son verdict reste non bloquant et inchangé. Reste à comprendre côté produit pourquoi une navigation inter-sites ne démarre pas tant que l'ancien WebContent est occupé.
