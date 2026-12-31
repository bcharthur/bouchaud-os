# Réglages de Bouchaud OS — audit et feuille de route

Demande (2026-12-11) : tout voir et tout configurer, dans la direction artistique de BouchaudVisuels.

Méthode : l'interface est celle de `third_party/visuels/src/ajustes` (barre latérale, lignes, interrupteurs, curseurs), exécutée hors du noyau ; les pages et leurs données sont celles de Bouchaud.

## Ce qui existe dans le système

« Lisible » : le noyau sait déjà le dire (souvent seulement par BRDP, `src/net/diag_distant/reponses.rs`).

| Page | Lisible aujourd'hui | Réglable aujourd'hui | À écrire |
|---|---|---|---|
| Wi‑Fi | état, trafic, rapport de recherche (`radio_status`, `radio_pilotage`) | actions radio, identifiants fournis par le labo | liste de réseaux structurée, saisie du mot de passe à l'écran, oublier un réseau |
| Bluetooth | état du pilote, rapport de recherche | recherche | liste structurée ; appairage jamais qualifié |
| Ethernet / Internet | lien, bail DHCP, adresses, compteurs | — | DNS et IP manuels |
| Son | carte, sortie choisie, volume, muet, codec | volume, muet, son d'essai | choix de la sortie ; détection d'une fiche jack (ne répond pas sur le Trigkey) ; entrée micro (pas de pilote) |
| Écran et apparence | résolution, trames | clair/sombre, luminosité logicielle, animations | résolution et fréquence (EDID non lu) |
| Clavier et souris | périphériques vus, écarts entre rapports | — | disposition, vitesse du pointeur, répétition |
| USB | contrôleurs, stockages, incidents (`usb_status`) | — | liste des ports avec le nom de chaque appareil |
| Matériel | fonctions PCI, cœurs (`pci_liste`) | — | noms lisibles des composants |
| Capteurs | charge CPU, mémoire, débits disque (`system_metrics`) | — | **température et fréquences : aucun pilote** |
| Stockage | disque interne, octets lus et écrits | — | espace occupé |
| Navigateur | processus, version | démarrer, arrêter, relancer | page d'accueil, effacer les données |
| Services et processus | registre complet, mémoire, fils | tuer un processus | relancer un service |
| Mises à jour | version, emplacement A/B, santé, historique | vérifier maintenant | revenir à la version précédente à la demande |
| Alimentation | — | éteindre, redémarrer, mettre en veille (délai dans Personnalisation, « jamais » d'origine) | — |
| Date et langue | heure | — | fuseau et langue (figés : Paris, français) |
| Journal et diagnostic | journal, boîte noire | mode diagnostic | — |

## Ordre

1. Fenêtre Réglages avec les pages en lecture seule (un seul fichier d'état, `/proc/bouchaud/systeme`, construit avec les fonctions ci-dessus).
2. Réglages déjà possibles : son, apparence, luminosité, navigateur, mises à jour, alimentation.
3. Wi‑Fi et Bluetooth complets.
4. Ce qui demande un pilote : capteurs, ports USB nommés, jack, clavier/souris.

## Historique : « Pourquoi ? » et « Annuler »

`BOUCHAUD_HISTORIQUE_V1`. Un seul registre dit ce que la machine a changé : quoi, quand, d'où vient le geste, et ce qui le défait. Il vit dans `/persist/.bouchaud/historique` (300 faits, lisible par le système seul), ne sort jamais de la machine, et disparaît avec « Supprimer toutes mes données ». La page Historique des Réglages et la commande `historique [mot]` lisent le même.

| Fait noté | Annulable d'ici |
|---|---|
| Volume, muet, luminosité, Wi‑Fi et Bluetooth allumés ou éteints, toute la Personnalisation | oui : la valeur d'avant ce geste |
| Accès accordé à une application | oui : il est repris, transfert en cours compris |
| Accès refusé ou repris | non : accorder se fait dans Permissions, en lisant ce qu'on accorde |
| Application installée, mise à jour, désinstallée, revenue à la version d'avant, arrêtée toute seule | non |
| Mot de passe posé ou retiré, chiffrement commencé et fini | non |
| Autre version du système au démarrage | non |

Annuler est un geste comme un autre : il s'inscrit et s'annule. Un curseur tiré compte pour un geste.

`BOUCHAUD_POURQUOI_V1`. La même page répond à « qui a utilisé Internet, aujourd'hui et hier » et « quel programme a modifié mes derniers documents ». Fichiers y répond pour un document (clic droit, « Pourquoi ce fichier a changé »), le Terminal avec `pourquoi FICHIER` et `pourquoi internet [hier]`, l'Assistant en français.

- Un document est un fichier de votre dossier personnel, hors fichiers cachés et applications. On retient le dernier programme qui l'a écrit, quand, et combien de fois (1 000 fichiers).
- Pour Internet on retient, trente jours, le volume par programme et par destination. Du navigateur, seulement le volume : jamais les sites.
- Le tout vit dans `/home/atelier/.pourquoi`, lisible par le système seul, chiffré avec vos documents s'ils le sont. « Effacer ses données » dans Permissions oublie aussi l'application ici.
- Une écriture faite pendant les vingt secondes qui précèdent une coupure de courant peut manquer.

Preuves : règles pures dans `system/agent-core/src/historique.rs` (hôte) ; `tools/ci/banc_historique.py` (QEMU) : deux réglages notés, annulés d'un clic, rétablis, et retrouvés après un arrêt brutal ; `system/agent-core/src/pourquoi.rs` (hôte) et `tools/ci/banc_pourquoi.py` (QEMU) : deux programmes, l'un écrit, l'autre parle au réseau, chacun est nommé, avant et après un arrêt brutal. PHYSICAL : `NOT_RUN`.

## Etat

- Etape 1 faite (TCG) : `/bin/visuels-reglages` (`userland/apps/visuels/reglages_app.cpp`)
  reprend la fenetre de BouchaudVisuels et lit `/proc/bouchaud/systeme`
  (`src/kernel/etat_systeme.rs`, reserve a `DEBUG`). Pages : Wi-Fi, Bluetooth,
  Reseau, Systeme, Services, Ecran, Son, USB, Materiel. Volume, luminosite
  et mode sombre se reglent (TCG), les pages Wi-Fi et Bluetooth allument la
  radio et cherchent (TCG sans radio) ; la connexion avec mot de passe et la
  recherche n'est pas branchee. L'icone du dock l'ouvre ; la vue Services reste
  le repli sans le binaire.
