# Collecteur de métriques en espace utilisateur

Construire le collecteur et placer le binaire dans le répertoire `bin` de
l’image userland.

```sh
gcc -O2 -Wall -Wextra -static-pie userland/apps/moniteur/collecte.c -o collecte-metriques
```

Dans Bouchaud OS, `exec /bin/collecte-metriques 3` exporte trois instantanés
système à une seconde d’intervalle sur la sortie standard. Un second argument
sélectionne le PID suivi. Sans PID, le relevé porte sur le collecteur lui-même.

Le processus définit la cadence, lit de nouveaux descripteurs à chaque relevé
et publie le résultat. Le noyau fournit les instantanés bruts via
`/proc/bouchaud/metrics` et `/proc/<pid>/stat`. La ligne `PROCESS_METRICS`
indique les cumuls CPU en ticks et la mémoire résidente en pages. Les E/S
par processus sont indiquées comme indisponibles. Le collecteur quitte avec
un code non nul si le processus suivi disparaît ou devient illisible.

Ce binaire s’utilise à la demande. Le bureau conserve son Moniteur intégré.

## Moniteur système et Gestionnaire de tâches (ring 3)

Deux applications distinctes, clientes du protocole GUI, qui partagent
`userland/libs/mesures` (analyse de `/proc`, calculs, historique ; testés par
`tools/native/test_mesures.cpp`) et `client_gui.h` (surface, trame, entrées).

```sh
gcc -O2 -Wall -Wextra -static-pie -I userland/libs/police -I userland/libs/mesures \
    userland/apps/moniteur/moniteur-gui.c -o moniteur-gui
gcc -O2 -Wall -Wextra -static-pie -I userland/libs/police -I userland/libs/mesures \
    userland/apps/taches/taches-gui.c -o taches-gui
```

`tools/release/assemble_systeme.sh` les place dans `/bin`. Le bureau les
ouvre depuis **Démarrer → Moniteur** et **Démarrer → Taches** ; sans le
binaire, **Moniteur** retombe sur le Moniteur intégré.

**Moniteur système** : charge globale et par cœur logique (`/proc/stat`,
lignes `cpuN`), mémoire utilisée et disponible, stockage (ATA, NVMe,
persistance), réseau (`NET_METRICS`) et carte graphique (`GPU_DEVICE` : nom,
occupation, fréquences, mémoire, température, puissance de la puce, bridage,
images par seconde), avec deux minutes d'historique. Ce que la machine ne
mesure pas s'affiche `N/A`.

**Gestionnaire de tâches** : onglet Applications (fenêtres de
`/proc/bouchaud/fenetres`, avec CPU et mémoire du processus qui les porte) et
onglet Processus (PID, état, CPU, mémoire résidente, fils, tri par colonne).
« Fermer » envoie SIGTERM ; « Arrêt forcé » envoie SIGKILL après
confirmation. Une fenêtre intégrée au bureau n'a pas de processus : elle se
ferme par sa barre de titre.
