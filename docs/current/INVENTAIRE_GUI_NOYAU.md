# Ce que le noyau exécute encore et qui relève de l'espace utilisateur

Ce document est un inventaire mesuré au 18 novembre 2026, branche de la PR « bureau ring 3 utilisable ». Les tailles viennent de `wc -l` sur le code réel.

- **Périmètre :** l'interface graphique, les fenêtres, le bureau, les applications et les services non privilégiés.
- **Hors périmètre :** les pilotes, les interruptions, la mémoire, l'ordonnanceur et les primitives IPC, qui restent dans le noyau.
- **Volume en jeu :** `src/gui/` comptait 21 723 lignes, toutes exécutées en anneau 0. Depuis le 31 décembre 2026, le bureau est [un programme](FENETRES_RING3_PLAN.md#5-binbureau-bouchaud_bureau_ring3_v1) ; restent dans le noyau les panneaux de confirmation, le mot de passe et le début et la fin de session.

## Ce qui existe déjà hors du noyau (et sert de chemin de migration)

| Pièce ring 3 | Ce qu'elle prouve |
|---|---|
| `composited` (`userland/services/composited`) | Compose, présente, route souris et clavier, gère le foyer, déplace, redimensionne, ferme, rouvre ; dock ; il est relancé par le noyau s'il meurt (`banc_bureau_utilisable.py`, 23 contrôles). |
| Applications du protocole GUI (BOGU) : Navigateur, DOOM, `mire-gpu` | Une application = un processus, avec sa surface partagée et son canal. Elle tourne indifféremment sous le bureau noyau ou sous `composited`. |
| **`calculatrice-gui`** (nouvelle) | **Première application du bureau noyau sortie du noyau** : `src/gui/apps/calculator.rs` est supprimé. |

## Inventaire

Chaque composant est décrit dans un tableau de propriétés, puis par ses primitives manquantes et ses fichiers supprimables.

### `apps/calculator.rs` (138 lignes)

| Propriété | Valeur |
|---|---|
| Responsabilité | Calculatrice : dessin et évaluation |
| Dépendances | `framebuffer`, `lang::expr` |
| Pourquoi dans le noyau | Historique : le premier bureau dessinait tout lui-même |
| Cible | Ring 3, client BOGU |
| État | **Fait** (`calculatrice-gui`) |

- **Primitives nécessaires :** aucune.
- **Supprimable :** **supprimé**.

### `apps/notes.rs`, `apps/rustpad.rs`

| Propriété | Valeur |
|---|---|
| Responsabilité | Éditeurs de texte |
| Cible | Ring 3, client BOGU |
| État | **Fait**. Notes : `notes-gui`, aussi depuis la recherche et Fichiers. Rustpad : « Exécuter le programme » (F9) dans Notes pour un fichier `.rs`, par `/bin/essai-rust`, un processus séparé. `notes.rs` et `rustpad.rs` **supprimés**. |

### `apps/file_explorer.rs`, `atelier/fichiers.rs` (1 762 lignes)

| Propriété | Valeur |
|---|---|
| Responsabilité | Gestionnaire de fichiers |
| Cible | Ring 3, client BOGU |
| État | **Fait** (`fichiers-gui`, `userland/apps/fichiers`) : lit et écrit par les appels du système, avec les droits de la personne. Première application écrite avec `userland/libs/bo`. |

- **Primitive ajoutée :** `Genre::OuvreDocument` (ouvrir un document dans Notes), accepté du seul `/bin/fichiers-gui` au premier plan.
- **Supprimable :** **supprimé**, avec `FileSystem::deplace`, la copie en fond de `cle_usb` et les icônes de fichiers embarquées dans le noyau.

### `apps/terminal.rs`

| Propriété | Valeur |
|---|---|
| Responsabilité | Terminal et son agent |
| Cible | Ring 3, client BOGU |
| État | **Fait** (`commande-gui`, `userland/apps/commande`) : la mise en page, l'agent, l'historique, la palette et les programmes lancés (de vrais fils de la fenêtre) sont hors du noyau. |

- **Primitive ajoutée :** `Genre::Commande`, une ligne du shell exécutée par le noyau, acceptée du seul `/bin/commande-gui` au premier plan. Le **shell lui-même reste dans le noyau**, mais plus ses commandes de fichiers : `ls`, `cat`, `cp`, `grep` et quatorze autres sont `/bin/outils` (`userland/apps/outils`), construit avec le noyau pour exister même sans disque. Reste : l'administration, le réseau et les diagnostics.
- **Supprimable :** **supprimé**, avec `App::Terminal` et l'aiguillage du clavier et de la molette vers les vues du noyau.

### `apps/services.rs`, `apps/insights.rs`, `apps/journal.rs`, `apps/system_info.rs`

| Propriété | Valeur |
|---|---|
| Responsabilité | Vue des services, compteurs, journal, informations système |
| État | **Fait** : `insights-gui` (l'arbre des services et les compteurs, en une fenêtre), `journal-gui`, `moniteur-gui`. Les quatre fichiers sont **supprimés**. |

- **Primitives ajoutées :** `/proc/bouchaud/services` (instantané du registre en texte, `kernel::services::texte`, écrit et relu par le même fichier) et `Genre::Navigateur` (démarrer ou arrêter Nautile), accepté du seul `/bin/insights-gui` au premier plan.
- **Reste dans le noyau :** `gui/services.rs`, qui supervise le navigateur et publie ses mesures.
- **Le noyau ne dessine plus aucune application.** Il lui reste le bureau lui-même : fenêtres, barre, menus, centre de contrôle.

### `window_manager.rs`, `window.rs`, `windowing/*` (4 319 lignes)

| Propriété | Valeur |
|---|---|
| Responsabilité | Boucle du bureau : fenêtres, z-order, foyer, glisser, menus, dock, icônes |
| Dépendances | Tout `gui/` |
| Pourquoi dans le noyau | Le bureau par défaut des images livrées |
| Cible | `composited` (ring 3) |

- **Primitives nécessaires :** elles **existent** (tranches 1 à 3, plus le dock). Il manque :
  - le fond d'écran et les icônes ;
  - le menu Démarrer ;
  - l'horloge et la barre supérieure.
- **Supprimable :** à terme `window_manager.rs`, `windowing/*`, `window.rs`. On ne retire qu'après la bascule par défaut **et** un chemin de retour.

### `atelier/*` hors `fichiers.rs`, `widgets*`, `jauge`, `transition`, `degats`, `composition`, `scene` (≈ 5 300 lignes)

| Propriété | Valeur |
|---|---|
| Responsabilité | Rendu du bureau Atelier : fond, effets, animations, widgets |
| Dépendances | `framebuffer`, `font` |
| Pourquoi dans le noyau | Le compositeur était le noyau |
| Cible | Ring 3, dans `composited` ou une bibliothèque cliente |

- **Primitives nécessaires :** lecture des assets (fichiers) et rendu de texte côté client.
- **Supprimable :** tout, une fois le bureau noyau retiré.

### `font.rs`, `polices.rs`, `texte.rs`, `icones.rs` (1 281 lignes)

| Propriété | Valeur |
|---|---|
| Responsabilité | Polices TrueType, icônes (les PNG sont convertis hors du noyau) |
| Dépendances | Assets embarqués |
| Pourquoi dans le noyau | Le rendu se faisait en anneau 0 |
| Cible | Bibliothèque ring 3 |

- **Primitives nécessaires :** aucune nouvelle.
- **Supprimable :** tout. Exception : l'écran de faute garde son atlas statique (`platform/pc/ecran_faute.rs`).

### `protocole.rs`, `client.rs`, `surface*.rs` (3 059 lignes)

| Propriété | Valeur |
|---|---|
| Responsabilité | Côté noyau du protocole GUI : surfaces, validation des messages, contrat de tampons |
| Dépendances | `memfd`, `canal` |
| Pourquoi dans le noyau | **Légitime** : arbitre de surfaces partagées entre processus |
| Cible | Reste noyau, réduit à la médiation |

- **Primitives nécessaires :** —
- **Supprimable :** une partie du formatage d'entrées, une fois le bureau noyau retiré.

### `lang/*` (1 766 lignes)

| Propriété | Valeur |
|---|---|
| Responsabilité | Interpréteurs (`expr`, mini-Rust) ; Python, pip et WebAssembly en sont sortis |
| Dépendances | Shell noyau |
| Pourquoi dans le noyau | Le shell noyau les appelle |
| Cible | Ring 3 |

- **Primitives nécessaires :** shell ring 3.
- **Supprimable :** `lang/expr.rs` n'a plus que l'autotest du shell comme utilisateur. La calculatrice ne l'appelle plus.

## Ordre de migration retenu

Chaque étape doit retirer du code noyau, prouvée par un banc. Le chemin de retour est le bureau noyau, tant qu'il reste le défaut.

1. **Fait (cette PR) :**
   - Calculatrice → `calculatrice-gui` ;
   - `calculator.rs` supprimé (−163 lignes nettes) ;
   - le bureau noyau la lance comme DOOM (`banc_calculatrice_bureau_noyau.py`).
2. **Fait :** Notes et Rustpad → un éditeur ring 3.
3. **Fait :** Journal, Insights, Système, Services → applications ring 3.
4. **Fait :** Fichiers et Bouchaud Commande → ring 3.
5. **Le bureau par défaut devient `composited`.** Il faut fond, icônes, menu et barre. Le bureau noyau reste disponible par configuration (retour).
6. **Retrait de `window_manager.rs`, `windowing/*`, `atelier/*`, `font`/`icones` du noyau**, une fois l'étape 5 démontrée stable.

Limite visible de l'étape 1 : la calculatrice ring 3 dessine avec une police bitmap 5×7. L'ancienne utilisait le TrueType anticrénelé du noyau. La bibliothèque de texte de l'étape 2 rendra cette qualité aux applications ring 3.
