---
name: bouchaud-style
description: Concevoir ou modifier une interface de Bouchaud OS (application ring 3, bureau, réglage, permission, message d'erreur). À lire avant d'écrire ou de changer un écran, un bouton, un texte affiché ou une navigation.
---

# Le style Bouchaud

Un ordinateur qui fonctionne, qui s'explique et qui ne surprend jamais.

## Avant de dessiner

Écrire en une phrase ce que la personne vient faire sur cet écran. Tout ce qui ne sert pas cette phrase passe derrière « Réglages avancés » ou disparaît.

## Règles

1. **Une action principale par écran.** Un seul `AT_PRINCIPAL`. Les autres sont `AT_NORMAL`. `AT_DESTRUCTIF` seulement pour ce qui supprime.
2. **La même navigation partout.** Barre d'outils en haut (`at_barre`), liste à gauche s'il y a plusieurs objets, contenu au centre, état en bas. Trois à cinq rubriques, jamais un menu dans un menu.
3. **Rien de décoratif qui a l'air utile.** Un bouton agit, ou n'existe pas. Une fonction absente se dit en texte. Un bouton grisé dit pourquoi à côté.
4. **Peu d'icônes.** Un mot d'abord ; une icône seule uniquement si elle est déjà connue (fermer, rechercher).
5. **Peu de chiffres.** La valeur qui répond à la question, en grand ; le détail au clic.
6. **Réponse immédiate.** Tout clic change quelque chose à l'écran à l'image suivante. Au-delà d'une seconde, dire ce qui se passe et ce qui reste ; au-delà de dix, permettre d'annuler.
7. **Aucune perte silencieuse.** Ce qui supprime ou écrase se défait, ou se confirme en nommant l'objet.
8. **Clair et sombre.** Les deux, à chaque fois.

## Les mots

- Phrases courtes, en français, avec les mots de la personne : « réseau », pas « interface eth0 ».
- Un bouton dit ce qu'il fait : « Installer », « Redémarrer maintenant ». Jamais « OK » ni « Valider ».
- Une erreur dit ce qui s'est passé, ce qui est resté intact, quoi faire. Le code technique vient en dernier, copiable.
- Une permission nomme l'application, la chose demandée et ce qui se passe en cas de refus.

## Où prendre les pièces

| Où | Couleurs et formes |
|---|---|
| Application en C | `userland/libs/police/composants.h` : `AT_ENCRE`, `at_barre`, `at_carte`, `at_bouton`, `at_champ`, `at_jauge` |
| Bureau (noyau) | `src/gui/atelier/theme.rs` (`palette()`), `composants.rs`, `jetons.rs` |

- Une application demande un **rôle** (`AT_ACCENT`, `AT_ALERTE`), jamais une teinte. Il manque un rôle ? L'ajouter dans `composants.h`, pour toutes.
- Ne pas recopier un composant : l'étendre là où il est.
- `at_debut()` au début de chaque dessin : il relit l'apparence du bureau.
- Animations : durées de `jetons.rs`, 320 ms au plus, et respect de `reglages::animations()`.

Pourquoi ces choix, et leur histoire : `docs/current/ATELIER_DESIGN_SYSTEM.md`.

## Avant de dire « fini »

1. `python3 tools/verifie-style-applications.py`
2. Capture réelle en clair **et** en sombre (`tools/ci/run_bureau_capture.sh`, ou `bplab.py ecran` sur la machine).
3. Regarder les captures à taille réelle : texte coupé, débordement, contraste, alignement.
4. Fenêtre à sa plus petite taille : tout reste atteignable.
5. Cliquer chaque bouton visible. Un bouton sans effet est un défaut, pas un détail.
6. Tout faire au clavier : Tab, Entrée, Échap.
