# Écrire une application native

Une application Bouchaud est **un seul fichier**, `Nom.bo` : le programme, ce qu'il pourra demander, et son icône. L'installer, c'est le double-cliquer. L'ABI et ses preuves sont dans [NATIVE_ABI.md](NATIVE_ABI.md).

## Sans ce dépôt : le kit

`tools/release/construit_kit.sh kit.tar.gz` fait une archive de 200 Ko qui suffit seule : la bibliothèque `bo`, trois applications en exemple, ce guide, et une commande.

```sh
./bo pret                             # ce qui manque sur votre ordinateur, et comment l'installer
./bo nouvelle "Mes courses" ~/courses
./bo teste ~/courses
./bo construit ~/courses              # Mes courses.bo
```

Il faut Linux, ou WSL sous Windows. Le kit reprend les fichiers du système que le compilateur lit vraiment : la bibliothèque ne peut pas y différer de celle du système. Preuve (hôte) : `tools/ci/test_kit.sh` le déplie ailleurs, y crée, teste, construit et signe une application, et vérifie qu'aucun fichier du dépôt n'est lu.

## La première, en trois commandes

```sh
tools/release/nouvelle_application.sh "Mes courses" ~/courses
cargo test --manifest-path ~/courses/Cargo.toml --target x86_64-unknown-linux-gnu   # depuis un dossier hors du dépôt
tools/release/build_application.sh ~/courses "Mes courses.bo"
```

Elle s'ouvre déjà : une fenêtre, un bouton, une donnée gardée, un test. Copiez le fichier sur une clé USB, ou téléchargez-le avec Nautile, puis ouvrez-le dans Fichiers.

## Ce qu'elle a, ce qu'elle demande

| Besoin | Code | La personne voit |
|---|---|---|
| Garder ses données | `Folder::prive()?.remplace("etat", octets)` | rien : c'est son dossier à elle, atomique et durable |
| Un fichier choisi | `Document::ouvre()?`, `Document::enregistre("nom.txt")?` | un panneau ; l'application ne reçoit que ce fichier |
| Tous les documents | `documents: oui` au manifeste, puis `Folder::documents()?` | une question, une fois |
| Internet | `reseau: ["exemple.org:443"]`, puis `Network::vers("exemple.org:443")?` | une question qui nomme les adresses |
| Être jointe par un appareil proche | `ecoute: 8080` au manifeste, puis `Service::ouvre(8080)?.accueille(délai)` | une question, une fois ; rien d'Internet n'y arrive. Rien n'est chiffré : dites-le à la personne |
| Prévenir | `fenetre.previens("Le thé est prêt.")?` | une bulle au nom de l'application, qui la ramène d'un clic ; la personne peut les couper dans Permissions |
| Jouer un son | `Son::ouvre()?.note(880.0, durée, 0.4)?`, ou `.joue(&bo::son::wav(octets)?)?` | rien ; elle peut faire taire l'application dans Permissions |
| Envoyer un texte à une autre | `Channel::partage_texte(texte)?` | un panneau : à quelle application ? |
| En recevoir un | `recoit: ["texte"]` au manifeste, puis `Event::Recu { de, canal, .. }` et `canal.prends_texte()?` | l'application s'ouvre avec le contenu |
| Un travail long | `Task::lance(\|suivi\| …)`, puis `fenetre.attend(&[tache.fd()], None)` | la fenêtre répond toujours |
| Plusieurs travaux à la fois | `Group::neuf()`, `groupe.lance(\|poste\| …)`, puis `fenetre.attend_groupe(&mut groupe, None)` | une seule attente pour les gestes et les résultats ; lâcher le groupe arrête tout |
| Lire ou envoyer sur un site | `Site::vers("exemple.org:443")?.lis("/chemin")`, `.envoie(…)` | chiffré, session gardée, décompressé, jamais envoyé deux fois |

Le système signe la bulle, n'en montre pas plus de trois en trente secondes, et se tait quand la fenêtre est devant. Elle ne part pas d'une application fermée.

Ce qui n'est pas au manifeste ne peut pas être demandé. Un refus est une erreur ordinaire, `Error::Refuse` : dites à la personne ce qu'elle ne pourra pas faire, et continuez.

## Trois habitudes

- **Enregistrer à chaque changement.** `remplace` rend la main quand c'est sur le disque : il n'y a rien à sauver à la fermeture.
- **Dessiner avec `t.palette`.** Clair, sombre et la couleur du bureau suivent.
- **Séparer ce qui se teste.** Lire et calculer dans des fonctions pures ; Minuteur (`userland/apps/minuteur`) montre une application complète, tests compris, en 250 lignes ; Carnet et Météo vont plus loin.

## Sur quels systèmes elle marche

Une application marche sur le système pour lequel elle est écrite et sur tous les suivants, sans la recompiler. Sans précision, elle demande l'API 1.11. Le partage entre applications demande la 1.13, `ecoute` la 1.14, `maj` la 1.15. Les avis datent de la 1.12 : sur un système plus ancien, `previens` ne fait rien. Si l'application n'a pas de sens sans eux, dites-le :

```rust
bo::application! { nom: "Minuteur", version: "1.0", api: "1.12", icone: "../icone.rgba" }
```

Un système trop ancien refuse alors de l'ouvrir et dit pourquoi : « Mettez Bouchaud à jour : Minuteur 1.0 demande l'API 1.12, ce système offre 1.11. » `bo::version()` donne la version du système, pour qui veut s'adapter.

## Distribuer une mise à jour

Annoncez où se trouve la dernière version, et le système s'en charge :

```rust
bo::application! { nom: "Mes courses", version: "1.1", api: "1.15", maj: "https://exemple.org/mes-courses.bo" }
```

`build_application.sh` écrit alors deux fichiers, à poser côte à côte sur n'importe quel serveur HTTPS : `mes-courses.bo` et `mes-courses.bo.version`. La version se compte en nombres (`1.10` vient après `1.9`). La mise à jour se fait sans question quand l'application est fermée ; si la nouvelle version annonce un accès de plus, la personne décide.

Le système garde la version d'avant et ses données. Si la nouvelle s'arrête toute seule dans sa première minute, ou ne démarre pas, les deux reviennent et la personne en est prévenue ; dès qu'elle a tenu une minute, ou que la personne l'a refermée, la copie est effacée. Vous n'avez rien à écrire pour cela.

Signez toujours avec la même clé, et gardez-la hors du dépôt : une mise à jour garde les données de la personne seulement si la même clé la signe.

```sh
tools/release/signe_application.py --neuve ~/cles/editeur.pem      # une seule fois
BO_EDITEUR_CLE=~/cles/editeur.pem tools/release/build_application.sh ~/courses "Mes courses.bo"
```

## Entrer dans le Catalogue

L'application Catalogue lit `catalogue/catalogue.txt` de ce dépôt, une liste signée. Pour y proposer la vôtre, ouvrez une PR qui ajoute :

1. votre `.bo`, signé par votre clé, dans `catalogue/` ;
2. un bloc de trois lignes dans `catalogue/applications.txt` : `chemin`, `auteur`, `resume`.

Le nom, la version, les accès demandés, la taille et l'empreinte ne s'écrivent pas : `tools/release/publie_catalogue.py --cle CLE.pem` les lit dans le fichier, et signe la liste. Personne ne peut donc annoncer moins que ce que son application demandera. Une application non signée est refusée.

Chez la personne, Catalogue vérifie la signature de la liste, refuse une liste plus ancienne que la sienne, puis vérifie l'empreinte du fichier. Il ne sait que **proposer** : c'est le bureau qui montre l'éditeur et les accès, et la personne qui installe. Rien n'est envoyé sur elle.

Exemple complet, écrit avec le kit seul : `catalogue/sources/convertisseur`. Preuve : `tools/ci/banc_catalogue.py` (`BOUCHAUD_CATALOGUE_V1`).

Preuve du gabarit : `tools/ci/test_nouvelle_application.sh` le crée, le teste, le construit et relit son manifeste.
