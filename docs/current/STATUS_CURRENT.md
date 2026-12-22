# État au 22 décembre 2026

| Périmètre | Constat |
|---|---|
| Machine réelle | Trigkey, système installé sur le SSD interne. Dernière image qualifiée : `ab8cb476`, santé confirmée, pilotage à distance et mise à jour A/B fonctionnels. |
| Méthode | `main` = production, une branche `features/` ou `fix/` par changement ([CONTRIBUTING.md](../../CONTRIBUTING.md)). |

## Vérifié sur la machine réelle
- Installation sur le SSD, démarrage sans clé, mise à jour A/B (A→B et B→A).
- Bureau, widgets BouchaudVisuels, icônes du dock, ouverture du centre de contrôle, ouverture des Réglages (page Système).
- Ethernet, HTTPS ; Wi-Fi WPA2 avec navigation ; recherche Bluetooth ([détail](WIFI_BT_QUALIFICATION.md)).
- Écran à 100 Hz natifs, échange de page et copies du bureau par le GPU : [mesures](#affichage-mesuré-le-22-décembre).
- Capture d'écran à distance et souris synthétique du laboratoire.

## Affichage, mesuré le 22 décembre

Bureau au repos, fond animé, 1920×1080, mesuré sur le Trigkey. La fréquence vient du compteur de trames de l'écran.

| Mesure | Avant (`e6b83eae`, 60 Hz) | Processeur, 100 Hz (`92e57032`) | GPU, 100 Hz (`ab8cb476`) |
|---|---|---|---|
| Fréquence de l'écran | 60,00 Hz | 100,005 Hz pendant 610 s | 100,004 Hz pendant 610 s |
| Rendu p95 | 8,2 à 8,7 ms | 4,61 ms | 3,42 ms |
| Rendu p99 / pire | non relevé | 4,75 / 5,99 ms | 3,53 / 12,87 ms |
| Présentation, coût processeur | ~1,0 ms | 1,02 ms | 0,012 ms |
| Créneaux manqués | non relevé | 0 sur 61 008 trames | 0 sur 61 007 trames |

Le flux distant ne change pas ces chiffres (p95 4,57 ms avec, 4,64 ms sans, à 100 Hz). Huit images affichées par le GPU, relues de sa mémoire, sont identiques au bureau composé. Arthur a confirmé devant l'écran, moteur GPU en service : image présente, stable, sans clignotement.

La charge du bureau a changé pendant les 610 s de la dernière colonne (médiane tombée à 0,8 ms) : 12 images y ont été remplacées par une plus récente avant affichage, et le pire rendu vient de cette fenêtre. Ce n'est pas une comparaison à charge égale ; sur 15 s à charge égale, le p95 passe de 4,56 à 3,42 ms.

## Vérifié dans l'émulateur seulement
- Réglages : pages Services, Matériel, Écran, Wi-Fi ; volume affiché, luminosité et mode sombre actionnés ; recherche Wi-Fi et Bluetooth lancée sans radio.
- Centre de contrôle : curseurs et mode sombre.

## Pas joué
- Retour arrière automatique et coupure de courant sur le système installé.
- Effet du dernier correctif de cadence sur la vidéo.
- Appairage Bluetooth.

## Travail écarté, à reprendre
Fermés sans fusion parce que leurs contrôles échouaient ou entraient en conflit ; les branches sont conservées.

| Ancienne PR | Sujet | Branche |
|---|---|---|
| #412 | Rendre au système la mémoire libérée par le tas | `claude/dalles-retour` |
| #415 | IPC : vider la file à la fermeture d'un canal | `claude/canal-cimetiere` |
| #414 | Diagnostic des trous d'horloge du banc SMP8 | `claude/smp8-temoin-hote` |
| #409 | Banc de qualification de la purge mémoire à 10 ms | `claude/perf-purge-10ms` |

`status.json` est un instantané arrêté au 4 décembre.

## Archive de diagnostic · SIGCHLD multi-fils (run 41648148378, `main@992e67e1`)

`p13-primitives-noyau / primitives / probes` : `SIGCHLD_MULTIFIL_ECHEC n=1` dans la passe TCG ; les trois passes KVM du même job sont 8/8.

- **Signature temporelle** : environ 14 s entre la sonde précédente et l'échec, contre environ 4 s pour une passe saine. Un cas a donc atteint sa borne de 10 s : un réveil SIGCHLD sans fils récoltable, ou aucun zombie publié.
- **Artefact** du run : illisible depuis la session (proxy 403 sur l'hôte de blobs).
- **Reproductions ciblées** sur le noyau exact `21fca026` : `tools/ci/run_sigchld_repetition.sh`. 30 exécutions isolées en SMP4, 30 sous `strace echecs` à chacun de SMP1, SMP2 et SMP4, et 5 rejeux du banc `run_os_primitives.sh` complet, soit **125 exécutions, 0 échec**.
- **Code relu** : zombie posé avant SIGCHLD sur les deux chemins (`exit_current`, `tue_processus`), récolte unique sous `PROCESS_TABLE`.
- **Hypothèse réfutée par l'occurrence 2** : un fil condamné qui mourrait sans décrémenter `threads`, et le processus ne deviendrait jamais zombie.
- **Occurrence 2** (`main@b3d4077`, job 131536326101, passe TCG ; les trois passes KVM sont vertes ; suivi dans **#311**) :
  - le cas fautif est `boucle` ;
  - le fil qui attend n'est réveillé qu'à 10 s, par la borne du test (`EINTR`), avec `sigchld_ms=-1` ;
  - l'enfant était pourtant **zombie et récoltable** (`waitpid=60`).
  - Ce qui manque est donc la **livraison de SIGCHLD au parent** quand l'un de ses fils tourne en boucle, sous TCG.
  - Même arbre vert au SHA 85cd1af. **Non résolu.**
- **Diagnostic ajouté** : `run_os_primitives.sh` publie désormais dans le journal du job le cas fautif, son réveil, et les sorties et morts des fils de la racine en échec. Une prochaine occurrence sera attribuable sans l'artefact.

Si ce même échec réapparaît sur la PR : **non prêt à fusionner** tant qu'il n'est pas classé.
