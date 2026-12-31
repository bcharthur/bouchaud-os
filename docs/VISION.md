# Vision : un ordinateur qui s'explique

> Un ordinateur qui fonctionne, qui s'explique et qui ne surprend jamais son utilisateur.

30 décembre 2026. Ce document dit où l'on va, et ce qui manque pour y être. Ce qui marche est dans [STATUS_CURRENT.md](current/STATUS_CURRENT.md), l'ordre du travail dans [ROADMAP_CURRENT.md](current/ROADMAP_CURRENT.md).

## L'idée que les autres ne peuvent pas reprendre facilement

Sous Windows, macOS ou Linux, une application ordinaire agit avec tous les droits de la personne. Le système ne sait donc pas dire **pourquoi** un fichier a changé, ni **à la demande de qui** une connexion est partie.

Une application native de Bouchaud OS ne peut rien faire sans passer par une poignée que le noyau lui a remise. Chaque action a donc déjà un auteur, un accord et une date. Deux boutons deviennent possibles partout :

- **« Pourquoi ? »** : qui a fait cela, avec quel accord, donné quand.
- **« Annuler »** : revenir à l'état d'avant, pour un réglage, un fichier, une application ou le système.

C'est cela, la révolution visée. Écrire son noyau en Rust, remplacer POSIX, chiffrer contre le quantique ou embarquer une IA sont des moyens.

## Ce qui est acquis

| Brique | Ce qu'elle apporte à l'idée |
|---|---|
| [ABI native](current/NATIVE_ABI.md) et bibliothèque `bo` | rien sans poignée : l'auteur de chaque action est connu |
| [Permissions](current/SECURITY_MODEL.md), journal, retrait immédiat | l'accord est explicite et se reprend, même en plein transfert |
| [Mise à jour A/B](current/UPDATE_RECOVERY.md), applications qui reviennent en arrière | « Annuler » existe pour le système et les applications |
| Assistant local, dont le texte ne déclenche rien | « Pourquoi ? » peut se dire en français, sans envoyer quoi que ce soit |
| Signatures classiques et post-quantiques | ce qui est installé vient bien de son éditeur |

## Ce qui manque, du plus grave au moins grave

1. **Un vrai stockage.** [En place](current/STOCKAGE_S1.md) pour 64 Gio : états d'avant, « Remettre à sa place », chiffrement par le mot de passe, éprouvés par des coupures dans l'émulateur. Il manque la preuve sur un vrai disque, les dossiers déjà remplis et les réglages, encore dans une zone de 64 Mio non chiffrée, et une sauvegarde hors de la machine.
2. **La démonstration de l'idée.** [Commencée](current/REGLAGES.md#historique--pourquoi--et-annuler-) : un historique unique dit ce qui a changé et pourquoi, et annule les réglages et les accès accordés ; il dit aussi quel programme a modifié un document et lesquels ont utilisé Internet, hier compris. Il manque ces deux boutons sur chaque élément du bureau.
3. **Un petit noyau.** Environ 228 000 lignes tournent avec tous les droits, dont 35 000 pour le bureau et 57 000 pour les pilotes. Le chiffrement du Web, la lecture des certificats et des pages, Git et un interpréteur en sont sortis : ce qui vient d'Internet se lit dans des programmes ordinaires. [Le bureau ou un pilote qui panique repart seul](current/FENETRES_RING3_PLAN.md#4-un-morceau-du-noyau-tombe-la-machine-reste), et le programme pour qui le noyau panique s'arrête seul ; une faute qui tient un verrou partagé, ou qui abîme la mémoire, emporte encore la machine. Le bureau d'abord, puis le Wi‑Fi et l'USB, doivent devenir des services que l'on relance.
4. **D'autres machines.** Une seule est qualifiée. La batterie, le capot et le pavé tactile des portables se lisent, prouvé sur les tables de 361 vrais modèles et dans l'émulateur ; aucun portable réel n'a encore démarré : [matériel](current/MATERIEL.md).
5. **D'autres personnes.** Un kit autonome, un Catalogue signé et une première application d'exemple existent. Aucune application n'est encore écrite par quelqu'un d'autre, personne d'extérieur n'a utilisé le système une semaine, et aucun spécialiste n'a audité la sécurité ; [de quoi commencer](../SECURITY.md) est prêt.
6. **Le quotidien.** Veille, sauvegarde sur clé, mot de passe à l'ouverture, loupe et contraste sont en place dans l'émulateur. Il manque l'impression, un lecteur d'écran, d'autres langues que le français. Puis vingt-quatre heures et cinquante démarrages sans faute, et une première version stable signée par une clé de production.

## Ce qu'on arrête de faire

- Ajouter une application ou une couche de compatibilité tant que les points 1 à 3 ne bougent pas.
- Annoncer une nouveauté avant de l'avoir jouée sur une vraie machine.

## Comment on saura que c'est gagné

Une personne qui ne connaît pas le projet installe Bouchaud OS sur son propre PC, y travaille une semaine, et répond seule à trois questions : quelle application a utilisé Internet hier, pourquoi ce fichier a changé, comment revenir à avant-hier. Elle n'a perdu aucune donnée, et un développeur extérieur lui a fourni une application qui survit à une mise à jour majeure du système.

Aucune date n'est promise. S'arrêter à n'importe quelle étape doit laisser un système cohérent.
