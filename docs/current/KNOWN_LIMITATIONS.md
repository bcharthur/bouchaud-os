# Limites connues au 30 décembre 2026

Une anomalie dont la cause n'est pas prouvée reste ici avec sa signature, même si elle ne s'est pas reproduite. Une nouvelle occurrence rouvre l'issue citée.

## Ce qui manque

| Domaine | Limite |
|---|---|
| Récupération | Retour arrière et coupure de courant jamais rejoués sur le SSD installé : `NOT_RUN`. |
| Endurance | 24 h avec bureau, navigateur et application 3D ; 50 démarrages de suite : `NOT_RUN` (série arrêtée à la main à 10 sur 10). |
| Permissions | Applications natives : six accès (Internet, réseau local, documents, clés USB, carte graphique, avis et son). Autres programmes : quatre, sans séparer Internet du réseau local. Tous les programmes Windows partagent une identité. Un programme installé par `apk` n'est pas concerné. Le nom, la taille et la date d'un document restent visibles. Un retrait coupe ce qui est déjà ouvert, sauf un descripteur en transit entre deux processus et ce que l'application a déjà lu. Seules les applications natives ont chacune leur dossier privé ; les autres partagent le même dossier personnel. |
| Assistant | Petit modèle de 2 milliards de paramètres : il peut se tromper avec assurance. Sur les sujets sensibles (harcèlement, arnaque, détresse, permissions), une fiche écrite et vérifiée répond à sa place. Ce qu'il écrit ne déclenche jamais rien. Une phrase de la personne peut, elle, demander un geste : son, luminosité, apparence, ouvrir ou fermer une application, verrouiller, éteindre, redémarrer ; le système pose la question avant d'agir. Ni fichier, ni compte, ni réseau : cela se fait dans Bouchaud Commande. Une formulation qu'il ne reconnaît pas va au modèle, qui répond sans agir. 1,3 Go à télécharger une fois. Son moteur n'est dans l'image que si elle est construite avec `BOUCHAUD_ASSISTANT` ([construction](CONSTRUIRE.md)). |
| Réseau | Pas de contrôle de congestion : un envoi suit la fenêtre de l'autre côté, pas l'encombrement du chemin. Des octets perdus au moment exact d'une fermeture ne sont pas renvoyés. Applications natives : TCP sur IPv4 seulement. Relais n'est pas chiffré. |
| Sauvegarde | À la demande, depuis Fichiers, vers une clé FAT32 : Documents et Images, 5 000 fichiers au plus, sans chiffrement sur la clé ni rappel automatique. Trigkey : `NOT_RUN`. |
| Périphériques USB | FAT32 seulement ; 12 000 éléments au plus par clé, lecture seule au-delà ; un fichier modifié est repris en mémoire en entier. Notification du clavier et de la souris : prouvée sous KVM, `NOT_RUN` sur le Trigkey. |
| 3D | OpenGL et Vulkan en fenêtre seulement. Suites publiques de tests, endurance et affichage sans relecture : `NOT_RUN`. Aucun quota de mémoire vidéo par application. |
| Son | Entendu sur la prise jack. Rien en HDMI (écran sans haut-parleurs probable). |
| Wi-Fi | Réglable à l'écran ; la connexion avec le bon mot de passe depuis cette page est `NOT_RUN` sur le Trigkey. |
| Bluetooth | Clavier et enceinte : appairage et usage prouvés avec des appareils simulés seulement ; sur machine réelle, la recherche. |
| Réglages | Plusieurs pages sont en lecture seule. |
| Bouchaud Commande | L'application est en anneau 3 ; le shell qui exécute les commandes du système est encore dans le noyau. Une commande qui attend une saisie se lance depuis le shell texte. |
| Navigateur | Pages lourdes : rendus de 60 à 90 ms sur YouTube, creux d'environ 3 s à l'entrée en plein écran. TF1 et SoundCloud ne lisent pas. |
| Matériel | Températures, fréquences et puissance lues sur AMD Cezanne seulement, jamais comparées à un autre outil sur la même machine. Pas de ventilateur, pas de gestion d'énergie. |
| Fond d'écran | Effets automatiques : les nuages s'arrêtent près des objets, un ciel très encombré reste donc presque fixe. Scènes du Workshop et GIF non éprouvés avec les effets. Endurance de plusieurs heures avec les effets : `NOT_RUN`. |
| Stockage | Documents, Images et Téléchargements vont sur 64 Gio, avec versions d'avant, **s'ils étaient vides, ou une fois déplacés depuis les Réglages** (éprouvé sous QEMU, pas encore sur le Trigkey) ; sinon ils restent dans `/persist` : 64 Mio, 2 048 éléments, réécrits d'un bloc, sans versions d'avant. |
| Chiffrement du disque | À activer dans les Réglages, et sur le grand volume seulement. Les clés du Wi‑Fi et des enceintes et le profil du navigateur y passent avec les fichiers : le Wi‑Fi rejoint donc son réseau après le mot de passe, et une version d'avant garde le profil d'alors. **Restent en clair** : `/persist` (réglages, dossiers non déplacés) et ce que Nautile y garde. Tailles et dates des états se voient. Un disque rendu a pu être modifié sans que cela se remarque. Un SSD garde hors d'atteinte des copies de ses cellules écrites avant le chiffrement. Mot de passe oublié et clé de secours perdue : les fichiers sont perdus. |
| Accessibilité | Loupe d'écran et contraste renforcé (Personnalisation → Accessibilité). Sans souris : Ctrl+Alt et les flèches, Entrée, Page haut et bas conduisent le pointeur. Pas de lecteur d'écran ; loupe sans effet sur un écran virtio-gpu. |
| Matériel qualifié | Une seule machine réelle, le Trigkey ([matrice](MATERIEL.md)). |
| Noyau | Les pilotes (USB, disque, carte graphique, Ethernet) et la pile réseau tournent avec tous les droits ; le bureau, les protocoles Wi‑Fi et Bluetooth sont des programmes. Une panique ne coupe plus la machine ([ce qui repart](FENETRES_RING3_PLAN.md#4-un-morceau-du-noyau-tombe-la-machine-reste)) ; une corruption mémoire, si. |
| Cryptographie | Écrite ici, vérifiée contre des vecteurs publics et OpenSSL ; aucun audit extérieur, fuites par le temps d'exécution non mesurées. |

## Anomalies ouvertes, cause non prouvée

| Anomalie | Signature | Dernière vue |
|---|---|---|
| Réveil interactif tardif | `n'aggrave pas le pire cas` : 6 187 µs contre 4 238, 1 passage sur 20 en KVM SMP8 ; rare aussi en SMP2. Il faut un Linux natif d'au moins 8 cœurs pour écarter l'hôte. | 24/12 |
| P13 SMP1 strict | `NON_QUALIFIANT` : le banc ne réunit pas assez de mesures admissibles. | `d1fee261` |
| Mémoire du Compositor (C22 6×6) | `image=Compositor … verdict=croissance`, +2,3 Mio entre les deux derniers repères ; WebContent reste borné. | #539, #543 |
| Mémoire de Ladybird en usage réel | 2,67 Go relevés sur le Trigkey après une longue session. | 23/12 |
| Souris absente au démarrage | non détectée, revient en la rebranchant. | décembre |
| Fil épinglé derrière un cœur muet (#293) | `REVEIL_COEUR_MUET_ECHEC`, écart de 1 413 ms, environ 1 sur 60 en KVM SMP2. 24 ms au pire à `d1fee261`. | 11/11 |
| Démarrage à froid du navigateur figé (#283) | `jalons manquants=7` après le fork des rendus. | 14/11 |
| Battements manqués pendant une mise à jour (#303) | `updated_battements_manques`. Journal du 25/12 : le bureau calculait son fond 2,3 s d'un seul tenant pendant le silence. Il cède maintenant le cœur ; à surveiller avant de clore. | 25/12 |
| Onglet resté ouvert | `PROCESS_SWAPS_PREUVE ECHEC`, `closed=79/80` : `on_close` n'atteint pas le navigateur. | 17/11 |
| Réseau utilisateur QEMU | l'invité n'arrive plus à joindre l'hôte (`partie_5_non_reprise`, `code=28`). | novembre |
| Banc NVMe, scénario `quarantaine` | quatre `NVME_IO_DELAI` ensemble au lieu d'un, puis `NVME_HORS_SERVICE delais_consecutifs=2`. Le banc ne retient qu'une lecture ; cause non prouvée (hôte ou serveur NBD). | #555, 24/12 |
| Banc de coupure (#288) | faux `INVENTION` possible, 1 sur environ 180 coupures. | novembre |
| `python3`, `pip` | Absents tant que le volume « outils » n'est pas installé : le noyau n'embarque plus d'interpréteur. | 29 décembre |

## Causes établies, correctif à décider

| Anomalie | Cause | Décision attendue |
|---|---|---|
| Mise à jour depuis une clé USB lente : commit refusé (`USB_AB_COMMIT_REFUSE_HOTE_LENT`) | deux échéances USB de 60 ms de suite quand l'hôte est chargé. Refus **sûr** : le démarrage suivant confirme. | allonger l'échéance ou changer la politique de confirmation |
| `terminated_without_peer_closed` | une tâche tuée pendant `waitset_wait` garde son canal 20 ms au plus. Service relancé en 0,1 s. | référence faible pendant le sommeil |
| Pile et slot d'une tâche tuée (#385) | rendus au recyclage du registre, pas tout de suite. Coût borné. | optimisation, non prioritaire |
| Couper le Trigkey dans la première minute | le démarrage suivant reste à 60 Hz : c'est le garde-fou de l'affichage. | voulu |

Les anomalies corrigées ne sont plus listées ; leur analyse est dans l'historique Git de ce fichier.
