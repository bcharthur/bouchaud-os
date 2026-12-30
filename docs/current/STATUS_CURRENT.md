# État au 30 décembre 2026

Le résultat physique le plus récent porte sur `7fd20ec8ab18` : mise à jour depuis `352d014a1017`, santé confirmée, Relais et Permissions. Avant lui, `352d014a1017` : démarrage, bureau, Assistant, Permissions, Météo, Minuteur, Relais ouvert, Nautile ; santé confirmée. Un résultat vaut pour le SHA cité, pas pour les suivants.

## Prouvé sur la machine réelle

| Fonction | SHA |
|---|---|
| L'Assistant passe le bureau en clair, puis en sombre : la question montre la phrase et la commande, rien ne change avant le clic | `352d014a1017` |
| Son natif : Minuteur joue sa sonnerie jusqu'au bout (`sonne=Ok(())` au journal ; personne n'écoutait) | `352d014a1017` |
| Météo lit ses prévisions en HTTPS par `bo::Site`, permission gardée après la mise à jour | `352d014a1017` |
| Le noyau tient les deux moitiés de la clé du laboratoire, Ed25519 et ML‑DSA‑65 (`post_quantique=1`) | `352d014a1017` |
| Mise à jour acceptée par ce noyau, qui refuse un manifeste sans les deux signatures ; démarrage sain sur l'autre emplacement | `352d014a1017` → `7fd20ec8ab18` |
| Relais, un PC jouant le téléphone : huit envois à la fois reçus, un envoi coupé n'est pas gardé | `7fd20ec8ab18` |
| « Réseau local » retiré à Relais pendant un envoi : connexion coupée à 0,7 Mo sur 20, plus rien n'écoute, rien de gardé | `7fd20ec8ab18` |
| Échange de clés post-quantique avec un vrai site : `tls_kx x25519mlkem768`, certificat vérifié, page complète (preuve Internet du noyau) | `352d014a1017` |
| Relais : 20 Mo dans chaque sens, avec un PC | `f4b3506b5d34` |
| Vulkan par la carte AMD, en fenêtre (`vkcube`, RADV) | 29 décembre |
| Installation sur SSD, démarrage sans clé, mise à jour A/B dans les deux sens | jusqu'à `e9cb63cf2f4f` |
| Clé USB démarrable branchée : la machine démarre quand même du SSD | `aa236616918e` |
| Clé USB reconnue, nommée, annoncée, formatée, écrite, éjectée, relue | `aa236616918e`, `245a37e72f7c` |
| Bureau, Fichiers, Terminal, Nautile, Périphériques USB, Logiciels, RustRover, DOOM, Réglages ouverts un par un | `deebd1937f71` |
| Permission demandée par une application téléchargée (carte graphique), accordée, montrée dans Permissions | `d932c1eeaca5` |
| Réception TCP en réseau local : 127 Mo en 2 s, fichiers identiques, contre 0,82 Mo/s à `deebd1937f71` | `d932c1eeaca5` |
| Assistant : modèle téléchargé et vérifié en 2 min 30, réponses en quelques secondes | `d932c1eeaca5` |
| Coût du modèle pour le bureau à 100 images/s : 75 au plus bas avec six fils de calcul, 92 avec trois, 92 avec deux | `6621a9b97df2` ; deux fils : `75f186bae9ab` |
| Après un vrai redémarrage : permission et modèle retrouvés ; Internet refusé à un programme Windows, qui s'ouvre quand même | `90fdb6b8a064` |
| Une question sensible reçoit la fiche vérifiée, sans le modèle ; Wikipédia dans Nautile | `6621a9b97df2` |
| Bouchaud Commande : `ip`, `diagnostic`, palette `/`, ouvrir et fermer la Calculatrice, deux questions enchaînées à l'Assistant (9 s puis 3 s) ; bureau entre 97 et 102 images/s pendant une réponse | `370addf9e894` (#563) |
| Fond animé dès la première image visible | #554 |
| Effets automatiques du fond : 100 images/s, 2,1 ms par image en moyenne | `80964ef25808` |
| Mesures de la carte graphique et de la puce : Activité, Tableau OSI, `metrics.json` | `deebd1937f71` ; JSON : `7d00be524630` |
| OpenGL par la carte AMD, en fenêtre | `91e10055be53` (#534) |
| Isolement GPU entre applications, 8 abus sur 8 refusés | `5bef0a19` |
| Endurance de 4 h au repos | `017bd4f2b11d` |
| Applications Linux et Windows téléchargées, PuTTY avec session SSH | 23 décembre |
| Page Réglages : recherche Wi-Fi et Bluetooth, mot de passe faux signalé | `78f9136c` (#501) |
| YouTube 60 images/s, écran à 100 Hz | `eccda5a2`, `ab8cb476` |

## Pas joué

Relais avec un vrai téléphone, mise à jour automatique d'une application : `NOT_RUN`.

Connexion Wi-Fi depuis les Réglages avec le bon mot de passe, 24 h avec une application 3D, 50 démarrages de suite, retour arrière et coupure de courant sur le SSD, appairage Bluetooth, permissions des documents et des clés sur le Trigkey, Internet accordé à un programme Windows depuis la question, notification du clavier et de la souris USB sur le Trigkey : `NOT_RUN`.

## Où en est la stabilisation

| Critère | État | Preuve |
|---|---|---|
| Quatre contrôles verts sur un même SHA | voir [`main`](https://github.com/bcharthur/bouchaud-os/commits/main) | la fusion groupée #550 a été faite hors contrôles, sur décision d'Arthur |
| P13 strict complet | FAIL | `d1fee261` : SMP1 `NON_QUALIFIANT` ; SMP8 local 19/20 |
| Anomalies classées | PASS | [limites connues](KNOWN_LIMITATIONS.md) |
| 50 démarrages, 24 h avec 3D | NOT_RUN | série arrêtée à 10 sur 10 (PHYSICAL, `e9cb63cf2f4f`, 40 s au plus) |
| A/B, retour arrière, coupure sur SSD | partiel | A/B joué ; retour arrière et coupure `NOT_RUN` |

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

## Fluidité sous charge, mesurée le 22 décembre

`/bin/graphismed` (ring 3, `userland/services/graphismed/`) allume l'écran à 100 Hz, l'échange de surfaces et les copies GPU au démarrage, puis répartit le processeur : toutes les 250 ms, il sépare les rendus des fenêtres ouvertes (ils dorment entre deux images) des calculs (ils ne dorment jamais) et fait servir les premiers d'abord. Trigkey, page animée de 20 calculs JavaScript sur 16 cœurs, processeur à 99 %.

| Mesure | Sans répartiteur (`eccda5a2`) | Avec (`d1c0eefc`) |
|---|---|---|
| Ladybird : images/s, pire intervalle | 34 ; 41 ms | 100 ; 13,5 ms |
| Ladybird, DOOM ouvert à côté | non mesuré | 100 ; 11,8 ms |
| Bureau : créneaux manqués | 0 sur 1 001 | 0 sur 1 201, puis 0 sur 1 202 avec DOOM |
| DOOM, images différentes/s (sur PC) | 35 | 100 |

Démarrage : mode confirmé 21 s après l'allumage. Service tué : relancé en 0,1 s, écran inchangé.

**Garde-fou.** Avant de toucher au matériel, le service écrit une marque durable (`/persist/graphismed.etat`), effacée après 30 s d'affichage tenu. Un démarrage qui la retrouve reste à 60 Hz, copies par le processeur ; le suivant réessaie, trois échecs au plus par version. Le noyau revient seul à 60 Hz si le service ne confirme pas sous 60 s de bureau. Changer de mode éteint l’écran : le mode est donc pris avant la première image du bureau, qui attend ce choix 1,5 s au plus. Chaque extinction laisse une ligne `BOUCHAUD_ECRAN_COUPE` ; `images_avant=0` = personne n’a vu le bureau disparaître. Journal : lignes `[GRAPHISMED]`.

## Ladybird sur YouTube, mesuré le 22 décembre

Trigkey, même vidéo à 60 images/s, fenêtre agrandie, écran à 100 Hz. Compteur `[LB:CADENCE]` de la console.

| Mesure | Avant (`ab8cb476`) | Après (`eccda5a2`) |
|---|---|---|
| Lecture : images/s, pire intervalle | 10,1 ; 149 ms | 60 à 78 (vidéo 60/60) ; 24 ms |
| Molette continue : images/s, pire intervalle | non mesuré ainsi | 98 à 100 pendant 8 s ; 22 ms |
| Peinture d'une image | 11 à 15 ms | 3 à 7 ms en moyenne |

Le banc de molette a changé en cours de route : le premier (5 crans par seconde) donnait 19,6 images/s avant, 59 juste avant le dernier correctif. Avec 25 crans par seconde, cette même version tombait à environ 56 : quand vidéo et défilement demandaient chacun un battement, une peinture de plus de 5 ms faisait sauter un créneau (`chrome/CadenceGrille.h`, testé sur PC).

Reste lent : les rendus de la page elle-même (60 à 90 ms sur YouTube, surtout le parcours de peinture de LibWeb). Ils retardent les nouveaux contenus et les vignettes, pas le mouvement. En bout de page, l'absence d'image est normale.

**Gel de la molette, corrigé (`8a60e2f7`).** Quand une page ajoutait un écouteur de molette, le Compositor refusait tout défilement jusqu'à son prochain rendu. Page témoin (un écouteur puis 1,5 s de script, toutes les 3 s) : gel de 1,52 s avant ; 100 images/s, pire intervalle 12,3 ms après. Relevé à `364da3a3` : témoin 100 images/s, pire 12,1 ms ; YouTube, descente continue à 25 crans par seconde, 99 à 100 images/s, pire intervalle 20,8 ms (une image manquée en 5 s). Le défilement s'arrête ensuite en bas de page (`butee`), une à deux secondes, le temps que la page affiche la suite.

Lire la console : `battements` proche de la fréquence d'écran et `bloques` proche de 0 signifient que Ladybird tient la cadence ; `[LB:PAGE] occupe_pct` donne la charge du fil principal. Molette sans effet : `butee` = bout de page, `molette_page` et `zone` = la page la traite elle-même, `attente` = servie malgré un écouteur pas encore enregistré. `[LB:FRAME]` n'écrit plus qu'une image sur 64 après un moment : ne pas mesurer la cadence avec.
