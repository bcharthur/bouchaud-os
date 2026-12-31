# Sécurité

Pour signaler un défaut ou auditer le système : [SECURITY.md](../../SECURITY.md).

Rôles principaux : UI/Broker, Renderer/Content, Worker, Network, ImageDecoder,
Compositor et Media selon le chemin.

`no_new_privs`, profils et tests négatifs empêchent les escalades implicites par
exec.

La sécurité inclut le recovery : une panne doit rester confinée, classée et
bornée.

## Frontières et limites

Le noyau, ses pilotes et la pile réseau ne constituent pas des compartiments ring 3 indépendants. Le bureau, les protocoles Wi‑Fi et Bluetooth, eux, sont des [programmes confinés](FENETRES_RING3_PLAN.md#5-binbureau-bouchaud_bureau_ring3_v1). Les processus Navigateur et services natifs utilisent des espaces d’adressage séparés ; la seule présence d’un processus ne démontre pas son confinement complet. Les droits des handles natifs et les transferts atténués sont décrits dans [NATIVE_ABI.md](NATIVE_ABI.md). Les refus de copie utilisateur, la gestion des références, W^X et les tests négatifs font partie du contrat à vérifier sur le SHA exact.

Une seule exception à W^X existe (`BOUCHAUD_JIT_RWX_V1`) : un lanceur Java installé par `root`. Elle ne s’étend à aucun autre programme. La signature des images A/B et leur relecture ne sont pas un Secure Boot de production ; les clés de production ont un circuit distinct du laboratoire ([UPDATE_RECOVERY.md](UPDATE_RECOVERY.md)).

## Permissions par application

Une application téléchargée (`Applications/NOM`, un paquet, un programme Windows) n'a au départ aucun de ces quatre accès : réseau, documents personnels, clés USB, carte graphique. Au premier besoin, le bureau pose la question ; sans réponse, c'est non. La réponse se change dans l'application Permissions, dont le journal garde chaque refus et chaque retrait.

- L'identité vient du chemin de l'exécutable, suivie par le noyau à travers `fork` et `exec` ; un interpréteur du système lancé par l'application la garde.
- Seul un clic sur le panneau du bureau répond : aucune application ne peut le dessiner ni le valider.
- Un retrait coupe aussi ce qui est déjà ouvert, dans tous les processus de l'application : document ouvert ou projeté, connexion, prise, carte graphique ([`retrait.rs`](../../src/kernel/security/retrait.rs)). Une connexion rendue ensuite est à rouvrir.
- Les secrets (`.ssh`, jetons) restent refusés même avec l'accès aux documents.
- Le système et ce qu'il livre ne passent pas par ici : leur frontière est le profil ci-dessous.

Règles : [`permissions.rs`](../../src/kernel/security/permissions.rs), pures et testées sur l'hôte ; application : `autorisations.rs`. Banc : `tools/ci/banc_permissions.py`, 43 contrôles. Limites : [liste](KNOWN_LIMITATIONS.md).

## Applications natives

Un programme qui porte un manifeste Bouchaud est confiné par le noyau dès son lancement, avant sa première instruction : aucun chemin, aucune prise, aucun autre processus. Fichiers et réseau passent par des poignées, pour ce que le manifeste annonce **et** que la personne accorde, ou pour le seul fichier qu'elle choisit dans le panneau du bureau (noté au journal des permissions). Son dossier privé (`/home/atelier/.donnees/NOM`) est fermé aux autres applications. Règles pures : [`natif.rs`](../../src/kernel/security/natif.rs) ; contrat, preuves et limites : [NATIVE_ABI.md §9](NATIVE_ABI.md).

## Quand l'Assistant agit

Un modèle de langage se laisse convaincre par ce qu'il lit : une page ou un document piégé peut lui faire écrire n'importe quoi. Il n'a donc aucun moyen d'agir (`BOUCHAUD_ASSISTANT_AGIT_V1`).

- Seule la phrase **tapée par la personne** est transmise au système, avant que le modèle ne la voie. Ce que le modèle répond n'est jamais transmis.
- `system/agent-core` (`geste`) la traduit en une commande d'une liste de huit : `volume`, `apparence`, `luminosite`, `ouvre`, `ferme`, `session`, `poweroff`, `reboot`. Ni fichier, ni compte, ni réseau, ni permission.
- Le noyau montre la phrase, la commande exacte et deux boutons, au-dessus des fenêtres ; la souris seule y répond. Ouvrir une application se fait sans question : cela n'accorde rien.
- Limite : si le programme de l'Assistant lui-même était compromis, il pourrait transmettre une autre phrase ; la question la montrerait telle quelle.

Preuve : `tools/ci/banc_assistant_agit.py`, où un faux modèle répond « Éteins l'ordinateur » à tout ; `system/agent-core/tests/gestes.rs`.

## Tout supprimer

Réglages > Données > « Supprimer toutes mes données », puis confirmer. Une marque remplace l'en-tête de `/persist` et la machine redémarre ; avant tout montage, `src/fs/persistance/effacement.rs` remet à zéro `/persist`, l'atelier et ses blocs gardés, la marque en dernier : une coupure ne laisse jamais l'effacement à moitié fait. Banc : `tools/ci/banc_effacement.py`, 14 contrôles sous KVM, dont la recherche des documents dans l'image du disque et une coupure en plein effacement. PHYSICAL : `NOT_RUN`. Ne partent pas : le système, le journal de vol (messages du noyau), et les copies d'usure qu'un SSD garde hors d'atteinte ; seul le chiffrement du disque, activé avant, les couvre.

## Un disque volé

`BOUCHAUD_CHIFFREMENT_V1`, [détail et preuves](STOCKAGE_S1.md#6-illisible-sans-le-mot-de-passe-bouchaud_chiffrement_v1). Une fois « Chiffrer mes fichiers » activé, qui prend le disque doit deviner le mot de passe (scrypt, 32 Mio par essai) ou la clé de secours (125 bits).

- La clé reste en mémoire tant que la machine est allumée, session verrouillée comprise : éteindre protège, verrouiller non.
- Le mot de passe se demande avant le bureau. Si l'en-tête de clé est détruit, la session s'ouvre et les fichiers restent illisibles.
- Ce qui n'est pas couvert est dans les [limites](KNOWN_LIMITATIONS.md). Aucun audit extérieur.

## Profils du navigateur : autorités maximales observées
| Profil | JIT | NET_CONNECT | DEVICE_IO | IPC_TRANSFER | Sandbox / exec appelant |
|---|---|---|---|---|---|
| BrowserBroker | oui | oui | oui | oui | non / autorisé sous autres contrôles |
| BrowserContent (WebContent, WebWorker, ImageDecoder, Compositor) | oui | non | non | oui | oui / refusé |
| BrowserNetwork (RequestServer) | non | oui | non | oui | oui / refusé |
Le bit EXEC du profil Content/Network décrit l'autorité d'image (être lancé), pas l'autorisation de lancer un autre programme. Le courtier dispose aussi de NET_CONNECT : ne pas présenter RequestServer comme l'unique profil doté du bit réseau. Les droits effectifs sont l'intersection des droits ambiants et du profil ; `transition_exec` ne peut en ajouter et `no_new_privs` est monotone. Les répertoires non fiables sont classés avant les noms de courtier. W^X est une règle distincte des permissions JIT ; aucune qualification exhaustive ou de production n'est déduite de cette lecture.
Sources : [`src/kernel/security/profile.rs`](https://github.com/bcharthur/bouchaud-os/blob/11c5b17ebc2d1e9ee0cf3d1851452e938bb2ea6f/src/kernel/security/profile.rs), [`src/kernel/security/execution.rs`](https://github.com/bcharthur/bouchaud-os/blob/11c5b17ebc2d1e9ee0cf3d1851452e938bb2ea6f/src/kernel/security/execution.rs), [`src/kernel/security/wx.rs`](https://github.com/bcharthur/bouchaud-os/blob/11c5b17ebc2d1e9ee0cf3d1851452e938bb2ea6f/src/kernel/security/wx.rs).

## Face à un ordinateur quantique (`BOUCHAUD_POST_QUANTIQUE_V1`)

Une telle machine n'existe pas encore. Deux risques n'attendent pas : une conversation enregistrée aujourd'hui et ouverte plus tard, et une clé de confiance gravée pour des années dans une machine.

| Ce qui est protégé | Comment | État |
|---|---|---|
| Les connexions HTTPS du système, de `bo::Site`, des mises à jour | X25519 **et** ML‑KEM‑768 (groupe TLS `X25519MLKEM768`) : il faut casser les deux. Un serveur qui l'ignore reçoit X25519 seul, sans aller-retour de plus | fait |
| Une mise à jour du système | Ed25519 **et** ML‑DSA‑65 sur le même manifeste (`manifest.sig`, `manifest.sig-pq`) : une clé à deux moitiés exige les deux signatures | fait pour les clés de banc et de laboratoire ; aucune clé de production n'existe encore, `cles_production.rs` dit comment en créer une à deux moitiés |
| Nautile | sa propre pile (OpenSSL de Ladybird) | non mesuré |
| Une application (`BOUCHAUD_EDITEUR_PQ_V1`) | Ed25519 **et** ML‑DSA‑65 si son éditeur a les deux clés. Dès qu'une version signée deux fois est ouverte, une seule signature ne suffit plus, même avec la bonne clé | fait ; au choix de l'éditeur |
| Le catalogue de paquets | Ed25519 seul | à faire |
| Le certificat d'un serveur | ECDSA ou RSA : c'est au Web de changer d'abord | hors de portée |
| Les données sur le disque | AES‑256, à activer : une clé de 256 bits garde une marge face à un ordinateur quantique | fait, sauf `/persist` |

Aucune bibliothèque tierce : `system/tls-core/src/{sha3,mlkem}.rs`, `system/update-core/src/mldsa.rs`. ML‑KEM ne branche, n'indexe et ne divise sur aucun secret ; aucune mesure de fuite par le temps n'a été faite, aucun audit extérieur non plus. C'est pourquoi chaque algorithme neuf s'ajoute à l'ancien et ne le remplace jamais. Preuves : vecteurs du NIST (`tools/crypto/`), OpenSSL 3.5 de l'autre côté (`system/tls-core/tests/session.rs`), installation refusée sans la seconde signature (`tools/ci/run_ab_rollback.sh mise-a-jour`, `tools/ci/banc_cle_retiree.py`). Limite : la liste des clés d'éditeur retirées ne nomme que la moitié Ed25519 de la clé qui remplace. Avec l'OpenSSL 3.0 d'un runner, ces dernières se disent `NOT_RUN` ; les vecteurs passent partout.
