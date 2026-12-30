# ABI native Bouchaud — v1.16 (version du noyau et du SDK)

**Source de vérité du contrat :** `src/kernel/native/abi/{types,numbers,wire}.rs`.
**Description C unique :** `userland/libs/bouchaud-sdk/include/bouchaud/abi.h` (+ wrappers `sdk.h`).
**Gardes :** `tools/verifie-contrat-abi-v1.py` (contrat gelé `tools/architecture/abi-v1-contract.json` : aucun numéro, droit, erreur ou struct existant ne bouge) et `tools/ci/verifie_sdk_abi.py` (le SDK décrit exactement le noyau, testé par mutation). Les deux tournent en CI Fast.
**Preuve d'exécution :** `tools/ci/run_native_ipc_probe.sh` et `tools/ci/run_native_services.sh` (QEMU, ring 3), job `native-ipc-runtime`.

Un programme natif n'inclut que `bouchaud/sdk.h`, définit `int bo_main(const struct bo_start *)` et se construit avec `userland/libs/bouchaud-sdk/build-program.sh` (freestanding, statique, W^X vérifié). Il n'écrit jamais d'appel système brut. Une **application** s'écrit en Rust avec `userland/libs/bo` : §9.

## 1. Version

`bo_version()` rend `major << 16 | minor`. **Même majeur = compatible.** Un mineur n'ajoute que des numéros, des types d'objets, des bits de signal ou des erreurs ; il ne change jamais ce qui existe. Un programme vérifie `major == 1 && minor >= minimum requis`, jamais l'égalité stricte.

| Version | Ajouts |
|---|---|
| 1.0 | handles, canaux (+ envoi atténué), événements, waitsets (poll), régions partagées |
| 1.1 | `PROCESS_SPAWN/INFO/KILL`, objet Process, signal `TERMINATED`, `WAITSET_WAIT`, `TIME_NOW`, erreur `TimedOut` |
| 1.2 | objet **Update** (kind 6), droits `UPDATE_HEALTH` (bit 8) et `UPDATE_INSTALL` (bit 9), `UPDATE_STATE`, `UPDATE_COMMIT_HEALTH`, `UPDATE_INSTALL_BEGIN/WRITE/FINISH/VERIFY` (0x70–0x75) |
| 1.3 | objet **Display** (kind 7), droit `DISPLAY_PRESENT` (bit 10), `DISPLAY_PRESENT` (0x80), erreur `DeviceError` (15) |
| 1.4 | objet **Fenetre** (kind 8), `DISPLAY_INFO` (0x81), `FENETRE_POMPE` (0x90), `FENETRE_LIT` (0x91), `FENETRE_CONFIGURE` (0x92), `FENETRE_FERME` (0x93), `DISPLAY_RELANCE_CLIENT` (0x82) |
| 1.5 | `DISPLAY_ENTREES` (0x83), `FENETRE_ENTREE` (0x94) |
| 1.6 | `SHM_FILL_RECT` (0x44) |
| 1.7 | `SHM_MAP` / `SHM_UNMAP` (projection de mémoire partagée). |
| 1.8 | `WAITSET_ADD` : argument 3 = masque d'intérêt ; 0 = tout sauf `WRITABLE` (un canal ouvert est presque toujours inscriptible, et le surveiller par défaut empêchait `WAITSET_WAIT` de dormir). |
| 1.9 | objet **Graphismes** (kind 9), droit `GRAPHICS_CONTROL` (bit 11), `GRAPHICS_STATE` (0xA0), `GRAPHICS_ORDER` (0xA1), `GRAPHICS_LOADS` (0xA2) |
| 1.10 | manifeste d'application (§9), objets **Dossier** (10), **Fichier** (11), **Reseau** (12), **Flux** (13), appels 0xB0–0xB9 et 0xC0–0xC2, erreurs `AlreadyExists` (16) et `NotEmpty` (17) |
| 1.11 | `acces_choisit` (0xBA) : un fichier choisi par la personne ; erreur `Cancelled` (18) |
| 1.12 | message `Previent` au bureau (§9, avis) ; aucun appel nouveau |
| 1.13 | `canal_choisit` (0xBB), champ `recoit` du manifeste, message `Partage` du bureau (§9, partage) |
| 1.14 | objet **Service** (14), `service_accueille` (0xC3), `service_adresse` (0xC4), champ `ecoute` du manifeste (§9, réseau local) |
| 1.15 | champ `maj` du manifeste (§9, mises à jour) ; aucun appel nouveau |
| 1.16 | objet **Son** (15), `son_joue` (0xC5), `son_reste` (0xC6) (§9, son) |

La version 1.16 est attestée par `ABI_MAJOR` et `ABI_MINOR` dans `types.rs` sur le main de référence. Les numéros et droits des additions sont décrits ci-dessous ; les structures binaires exactes et le SDK priment. Inventaire statique, pas nouvelle qualification de tous les appels.

## 2. Appels

Espace de noms `0x424F_0000 + n` (disjoint des numéros Linux). Retour : `>= 0` succès, `-BO_E_*` erreur.

| n | Appel | Droits exigés | Remarques |
|---|---|---|---|
| 0x00 | `version` | — | |
| 0x01–0x04 | `handle_close/dup/info/count` | dup: DUP, info: INSPECT | dup ne peut que **réduire** les droits |
| 0x10–0x13 | `channel_create/send/recv/send_attenuated` | send: WRITE, recv: READ ; handles transférés : TRANSFER | max 256 Kio + 16 handles par message, 64 messages / 2 Mio en file |
| 0x20–0x23 | `event_create/signal/reset/query` | signal/reset: SIGNAL, query: WAIT | |
| 0x30–0x33 | `waitset_create/add/remove/poll` | add/remove: WRITE sur le waitset, WAIT sur la cible ; poll: READ | |
| 0x34 | `waitset_wait(ws, out, cap, timeout_ns)` | READ | bloquant, voir §6 |
| 0x40–0x43 | `shm_create/size/read/write` | size: INSPECT, read: READ, write: WRITE | plafond par objet selon profil de sécurité |
| 0x44 | `shm_fill_rect(region, decalage, couleur, pixels, lignes, pas)` | WRITE | Remplissage borné ; retourne le nombre de pixels écrits |
| 0x45 | `shm_map(region, prot)` | MAP + READ et/ou WRITE selon prot | bit 0 lecture, bit 1 écriture ; projection des frames partagées, adresse retournée |
| 0x46 | `shm_unmap(adresse)` | projection de l’appelant | Adresse exacte retournée par map ; retrait de la projection |
| 0x50 | `process_spawn(path, len, handles, n, masks, out)` | TRANSFER sur chaque handle | voir §5 |
| 0x51 | `process_info(proc, out)` | INSPECT | `{pid, state, exit_code}` |
| 0x52 | `process_kill(proc)` | SIGNAL | idempotent |
| 0x60 | `time_now()` | — | ns monotones depuis le boot |
| 0x70 | `update_state(cap, out)` | INSPECT | passage du chargeur + bloc META (`struct bo_update_state`, 40 o) |
| 0x71 | `update_commit_health(cap)` | UPDATE_HEALTH | 0 : candidat promu (durable) ; 1 : déjà l'actif Bon ; refus : `ACCESS_DENIED` / `NOT_FOUND` |
| 0x72 | `update_install_begin(cap, slot, manifeste, len, sig64)` | UPDATE_INSTALL | SIGNATURE TRUSTED d'abord (clé de confiance compilée dans le noyau, manifeste canonique ≤ 1 Kio) ; refuse le slot en cours et l'actif ; le slot passe Vide AVANT toute écriture ; session liée au pid |
| 0x73 | `update_install_write(cap, off, buf, len)` | UPDATE_INSTALL | aligné bloc, ≤ 1 Mio, borné à la partition du slot cible |
| 0x75 | `update_install_verify(cap, len)` | UPDATE_INSTALL | relecture DU DISQUE par morceaux (≤ 1 Mio) ; rend les octets restants |
| 0x74 | `update_install_finish(cap, sha256, len, essais)` | UPDATE_INSTALL | doit égaler le manifeste signé ; exige la relecture complète ; SHA-256 relu égal → Candidat{essais} |
| 0x80 | `display_present(cap, region, demande*)` | DISPLAY_PRESENT ; région : READ | pose un rectangle d'une région à l'écran ; bornes jugées avant lecture (`affichage_contrat.rs`) ; refus `WOULD_BLOCK` si le bureau noyau tient l'écran ; rend l'empreinte des pixels relus |
| 0x81 | `display_info(cap)` | DISPLAY_PRESENT | `largeur << 32 \| hauteur` de l'écran |
| 0x82 | `display_relance_client(affichage, rang)` | DISPLAY_PRESENT | relance le client configuré et retourne une capacité Fenetre |
| 0x83 | `display_entrees(affichage, tampon, touches_max)` | DISPLAY_PRESENT | lecture des entrées, nombre de transitions de touche écrites |
| 0x90 | `fenetre_pompe(fen, etat*)` | READ | le noyau valide les messages BOGU du client ; écrit dix `u32` (vivant, pid, taille peinte, dommage repris, trames, face) ; rend 1 vivant / 0 mort |
| 0x91 | `fenetre_lit(fen, region, lecture*)` | READ ; région : WRITE | recopie un rectangle de la face livrée dans la région de l'appelant ; bornes jugées avant toute copie (`fenetre_contrat.rs`) : jamais hors de ce que le client a peint, jamais hors de la région |
| 0x92 | `fenetre_configure(fenetre, largeur, hauteur, focus)` | WRITE | zone utile et foyer |
| 0x93 | `fenetre_ferme(fenetre)` | WRITE | demande de fermeture polie |
| 0x94 | `fenetre_entree(fenetre, genre, a, b, c, d)` | WRITE | route une entrée au client |
| 0xA0 | `graphics_state(cap, etat*)` | INSPECT | mode, échange, copies GPU, trames et créneaux manqués cumulés, empreinte du noyau |
| 0xA1 | `graphics_order(cap, ordre, a, b)` | GRAPHICS_CONTROL | étape du moteur de copie, échange de surfaces, mode natif avec retour automatique, confirmation, classe d'un processus ; `DeviceError` = refusé par le matériel |
| 0xA2 | `graphics_loads(cap, charges*, max)` | INSPECT | un enregistrement par processus utilisateur (`max` ≤ 256) : parent, fenêtre, focus, temps processeur, plus longue salve en cours |
| 0xB0 | `acces_obtient(genre, objet, len)` | manifeste + accord | 1 dossier privé, 2 documents, 3 clés USB, 4 `hote:port` ; avec 0xBA, **la seule façon d'obtenir une racine** |
| 0xB1 | `dossier_ouvre(dossier, nom, len, mode)` | READ et/ou WRITE selon le mode | mode : 1 lire, 2 écrire, 4 créer, 8 neuf, 16 vider, 32 sous-dossier ; un NOM, jamais un chemin ; un lien symbolique est refusé |
| 0xB2 | `dossier_liste(dossier, premier, tampon, cap)` | READ | entrées `{genre u16, len u16, 0 u32, taille u64, nom}` ; 0 à la fin |
| 0xB3 | `dossier_retire(dossier, nom, len)` | WRITE | fichier, ou dossier vide |
| 0xB4 | `dossier_remplace(dossier, nom, len, contenu, taille)` | WRITE | atomique **et** durable au retour ; ≤ 8 Mio |
| 0xB5–0xB6 | `fichier_lit/ecrit(fichier, position, tampon, taille)` | READ / WRITE | ≤ 1 Mio par appel |
| 0xB7–0xB9 | `fichier_taille/retaille/durable(fichier)` | INSPECT / WRITE / WRITE | |
| 0xBA | `acces_choisit(genre, nom, len, sortie, cap ≥ 256)` | manifeste + geste de la personne | genre : 1 lire, 2 modifier, 3 enregistrer ; rend un Dossier qui ne connaît **qu'un nom**, écrit dans `sortie` ; `Cancelled` : elle a renoncé ; `WouldBlock` : sa fenêtre n'est pas devant |
| 0xBB | `canal_choisit(genre, len, sortie, cap ≥ 256)` | manifeste + geste de la personne | rend un Channel vers l'application choisie, dont le nom va dans `sortie` ; mêmes refus que 0xBA |
| 0xC0 | `reseau_connecte(reseau)` | READ+WRITE | nom résolu par le noyau ; la machine elle-même est refusée |
| 0xC1–0xC2 | `flux_lit/ecrit(flux, tampon, taille, delai_ns)` | READ / WRITE | lire 0 : l'autre a fini ; connexion perdue : `PeerClosed` |

**Aucun appel ne crée librement un objet Update.** Le noyau en donne deux à `/bin/serviced system` au lancement : santé (`INSPECT|UPDATE_HEALTH|DUP|TRANSFER`) et installation (`INSPECT|UPDATE_INSTALL|TRANSFER`), que serviced passe atténuée (`INSPECT|UPDATE_INSTALL`) à `updated` seul. Voir [UPDATE_RECOVERY.md](UPDATE_RECOVERY.md).

**Aucun appel ne crée librement un objet Display ni un objet Fenetre.** Le noyau les donne au seul `/bin/composited` qu'il lance lui-même (ni DUP ni TRANSFER). Une `Fenetre` signale READABLE quand le client a écrit, PEER_CLOSED quand il est mort ; la fermer met fin au client. Voir [FENETRES_RING3_PLAN.md](FENETRES_RING3_PLAN.md).

**Aucun appel ne crée un objet Graphismes.** Le noyau le donne à `/bin/serviced system`, qui le passe à `/bin/graphismed` atténué à `INSPECT|GRAPHICS_CONTROL`. La classe ne peut être changée que pour la famille d'une fenêtre ouverte : un service ou un fil noyau rend `AccessDenied`.

## 3. Objets, handles, droits

- **Handle** : identifiant opaque **local au processus** (slot 32 bits + génération 31 bits ; bit 63 nul). Un handle fermé puis réutilisé change de génération : l'ancien identifiant rend `BadHandle` (pas d'ABA).
- **Objet** : compté par références. Il vit tant qu'un handle, un message en file ou un waitset le référence.
- **Droits** (`READ WRITE SIGNAL MAP DUP TRANSFER INSPECT WAIT UPDATE_HEALTH UPDATE_INSTALL DISPLAY_PRESENT GRAPHICS_CONTROL`) : attachés au **handle**, pas à l'objet. Ils ne croissent jamais : `dup` et `send_attenuated` intersectent.
- **Types** : Channel (1), Event (2), WaitSet (3), SharedRegion (4), Process (5), Update (6), Display (7), Fenetre (8), Graphismes (9), Dossier (10), Fichier (11), Reseau (12), Flux (13).
- **DENY par défaut** : un processus neuf n'a **aucun** handle. Il ne reçoit que ce que son lanceur lui passe (§5) ou ce qu'on lui envoie par canal.

## 4. Transfert et propriété

- Un handle envoyé par canal est **copié** (le détenteur garde le sien) avec ses droits ∩ masque. Pour céder, l'émetteur ferme le sien.
- **Interdit (1.1)** : envoyer une extrémité de canal à travers son propre canal (elle ou son pair) → `InvalidArgument`. Sinon la file posséderait l'extrémité qui possède la file : fuite définitive, `PEER_CLOSED` jamais levé.
- **Interdit (1.1)** : ajouter un waitset dans un waitset → `WrongType`. Un waitset qui se surveillait faisait **paniquer le noyau** depuis ring 3 (reproduit : `userland/tests/native-cycles-probe.c`).
- Un processus sans `IPC_TRANSFER` (profils de rendu) ne transfère rien, ni par canal ni par spawn.

## 5. Processus

`process_spawn` lance `path` (absolu) comme **fils réel** de l'appelant :

- parent = appelant, uid/gid = ceux de l'appelant (jamais ceux de la session) ;
- porte d'exécution de l'appelant (`execution::authorize_node`) : un rôle sandboxé ne lance rien ;
- politique de sécurité héritée (`policy::inherit`, transition d'exec, NNP monotone) **avant** que la première tâche du fils soit ordonnançable ;
- jusqu'à 8 handles bootstrap, chacun atténué à son masque, installés avant la première instruction et nommés par `BO_BOOTSTRAP=<id>,<id>` (le runtime SDK les place dans `start->bootstrap[]`, dans l'ordre donné) ;
- résultat : `{pid, process}`, `process` portant `SIGNAL|DUP|TRANSFER|INSPECT|WAIT`.

**Mort.** À la mort (sortie volontaire ou tuée), dans cet ordre : descripteurs fermés, **table de handles natifs libérée** (les pairs voient `PEER_CLOSED`), `TERMINATED` levé sur les objets Process, parent notifié. Garantie exploitable : *quand `TERMINATED` est visible, les canaux du mort sont déjà fermés, et le fils est déjà un zombie.*

**Propriété du zombie (BOUCHAUD_NATIVE_PROCESS_OBSERVATEUR_V1).** Un seul propriétaire : le **parent POSIX**, par `wait4` (SDK : `bo_posix_wait4`), exactement comme pour un fils de `fork`. Le handle Process est un **observateur** : `TERMINATED` + code de sortie copié à la mort ; le fermer, le dupliquer, le transférer ou mourir avec lui ne récolte **jamais** le zombie. Un non-parent qui détient le handle observe mais ne peut pas `wait4` (`ECHILD`). **Pas d’adoption par init** : depuis le chantier du 25/11, le noyau récolte les orphelins zombies et les fils qui deviennent zombies après la mort du parent (`lifecycle.rs`, `recolte_orphelins_a_la_mort`). Le parent vivant reste propriétaire de wait4. Preuve : `userland/tests/native-process-probe.c` (6 cas, exécuté par `run_native_services.sh`).

## 6. Attente et concurrence

- `waitset_poll` : instantané non bloquant des objets dont un signal est levé.
- `waitset_wait` : **level-triggered**, rend dès qu'un signal est levé, `TimedOut` à l'échéance, `0` si un signal POSIX destiné au fil interrompt l'attente. Réveil par la source d'activité native (`src/kernel/native/activite.rs`, `WaitSource` existant) : le ticket est pris **avant** le poll, chaque montée de signal (envoi, fermeture d'extrémité, événement, mort de processus) avance la génération → aucun réveil perdu, aucun verrou tenu en dormant, aucun réveil périodique d'un service inactif. Une tranche de 20 ms ne sert qu'à relire signaux POSIX / état zombie. Coût connu : une montée de signal réveille tous les attendants natifs (qui re-pollent) ; des files par objet pourront le remplacer **sans changer l'ABI**.
- Mesures (TCG, `run_native_services.sh`, RTT ping/pong 200 échantillons) : SMP4 p50 ≈ 0,1 ms ; SMP8 p50 66 µs / p99 0,48 ms ; **SMP1 p50 ≈ 4 ms**, découpé par horodatage de réception : aller (réveil de healthd) p50 1,1 ms / p99 4,1 ms, retour (réveil du superviseur) p50 2,5 ms / p99 6,8 ms ; SMP4 : 44 µs / 39 µs. Les deux jambes sont retardées sans se caler sur le tick : compatible avec une élection derrière d'autres tâches prêtes (mode UP, quantum 4 ms, 10–11 tâches noyau en file au boot), **pas** avec un réveil perdu rattrapé au tick. Attribution fine (pret→élu) : instrumentation noyau, point ouvert P13.
- Le contrat vise la sûreté SMP ; chaque objet a son propre verrou, aucun n'utilise le gros verrou noyau. Les destructeurs d'objets ne s'exécutent jamais sous le verrou d'une table de handles.

## 7. Erreurs

`InvalidCall 1, InvalidArgument 2, BadHandle 3, WrongType 4, AccessDenied 5, WouldBlock 6, BufferTooSmall 7, QueueFull 8, PeerClosed 9, NoSpace 10, Fault 11, TooLarge 12, NotFound 13, TimedOut 14, DeviceError 15, AlreadyExists 16, NotEmpty 17, Cancelled 18`.
Le contrat vise l’absence d’effets partiels en cas d’erreur ; vérifier par appel, notamment pour les opérations d’installation et I/O : ni handle installé, ni message consommé, ni processus lancé (les arguments sont lus et validés avant toute mutation ; les échecs tardifs sont annulés).

## 8. Limites et preuves historiques

- Les projections natives `SHM_MAP/UNMAP` existent depuis 1.7 ; elles ne sont pas une implémentation générale de `mmap` fichier Linux. La région reste vivante tant qu’un handle ou une projection la référence.
- Réveil global (tous les attendants natifs re-pollent) ; latence SMP1 non attribuée (§6).
- `argv` du fils = `[path]` seulement ; la configuration passe par le canal bootstrap.
- Console et sortie passent encore par `write(1)` / `exit_group` (isolés dans le runtime SDK).
- Preuves : appels 1.0/1.1 en TCG et KVM hébergés (CI) ; objet Update (0x70–0x75) en **HOST + TCG seulement** (bancs A/B sous OVMF), ni KVM ni PHYSICAL ; **PHYSICAL non démontré** pour l'ensemble.
- Update : `begin`/`write`/`verify`/`finish` sont sérialisés dans le noyau (`BOUCHAUD_INSTALL_SERIALISE_V1`) ; aucune clé de production n'est configurée (installation refusée hors banc) ; pas d'anti-rollback ([UPDATE_RECOVERY.md](UPDATE_RECOVERY.md)).

## 9. Applications natives (BOUCHAUD_API_NATIVE_V1)

Applications anciennes : couche POSIX. Applications nouvelles : cette API, par la bibliothèque `bo`.

```rust
bo::application! { nom: "Exemple", version: "1.0", reseau: ["exemple.org:80"] }

let prive = bo::Folder::prive()?;               // à elle seule, sans question
prive.remplace("reglages", &octets)?;           // l'ancien ou le nouveau, et sur le disque
let photo = bo::Document::ouvre()?;              // la personne choisit UN fichier : c'est l'accord
let page = bo::Network::vers("exemple.org:80")?.connecte()?;   // la personne est interrogée
canal.envoie_avec(b"tiens", &[(prive.capacite(), Rights::READ)])?;   // prêté, en lecture seule
```

- **Un fichier** : un exécutable statique qui porte son manifeste (note ELF `Bouchaud`, genre `0x424F`). Le retirer d'`Applications` efface ses accès. `tools/release/build_application.sh DOSSIER SORTIE.bo` le construit et refuse un programme sans manifeste ou lié dynamiquement.
- **Son éditeur** (`BOUCHAUD_EDITEUR_V1`). `BO_EDITEUR_CLE=cle.pem build_application.sh …` signe le fichier (Ed25519, en queue) ; `signe_application.py --neuve cle.pem` crée la clé, qui reste chez son auteur. Au premier lancement, le système retient cette clé. Une mise à jour signée de la même garde données et accès ; un fichier du même nom venu d'un autre, ou sans signature, ne s'ouvre pas tant que la personne n'a pas effacé les données de l'ancienne, et n'hérite d'aucun accès. Un fichier modifié après signature ne s'ouvre jamais. Une application non signée est reconnue à son contenu exact : sa mise à jour demande donc d'effacer. Permissions dit « du système », « signée a5b3 » ou « non signée ». La clé dit « le même qu'avant », pas « digne de confiance » : aucun annuaire d'éditeurs n'existe. **Deux signatures** (`BOUCHAUD_EDITEUR_PQ_V1`) : avec OpenSSL ≥ 3.5, `--neuve cle.pem` crée aussi `cle.pq.pem` (ML‑DSA‑65) ; présente à côté, elle signe aussi. Un éditeur passe d'une signature à deux sans rien perdre, jamais de deux à une : garder les deux fichiers. Un système antérieur lit un fichier signé deux fois comme « non signé ».
- **Une clé volée se retire** (`BOUCHAUD_CLE_RETIREE_V1`). `system/editeurs-retires`, livré dans le système signé, nomme les clés auxquelles ne plus se fier et, s'il y en a une, celle qui remplace chacune. Une mise à jour du système suffit : ce que la clé retirée a signé ne s'ouvre plus et ne s'installe plus, déjà installé compris, et la personne lit pourquoi. La version signée de la nouvelle clé se propose comme une mise à jour ; données et réponses restent. Aucun autre éditeur ne profite du retrait. Une clé retirée sans remplaçante laisse les données en place, que seule Permissions peut supprimer. `signe_application.py --publique CLE.pem` donne les chiffres à publier. La liste livrée est vide. Preuve : `tools/ci/banc_cle_retiree.py`.
- **Avis** (`BOUCHAUD_AVIS_V1`) : `Window::previens("phrase")`. Le bureau pose la bulle au nom que le système connaît à l'application (celui de son fichier), jamais au titre qu'elle se donne ; une application POSIX, dont le titre est libre, est refusée. La phrase tient en une ligne de 160 caractères, sans caractère qui se cache ou retourne le texte. Trois avis en trente secondes, aucun si la fenêtre est devant. Nautile a son propre message : il donne le chemin du fichier enregistré, et c'est le bureau qui rédige « Téléchargé. Cliquez pour l'installer. ». Preuve : `tools/ci/banc_incident.py`, `tools/gui/test_notification.rs`. La personne coupe les avis d'une application dans Permissions, sans rien changer d'autre ; l'application n'en sait rien.
- **Son** (`BOUCHAUD_SON_NATIF_V1`) : `Son::ouvre()?.note(440.0, durée, 0.3)`, ou `joue(&bo::son::wav(octets)?)`. Chaque application a sa voix ; le noyau mélange jusqu'à seize voix (`src/drivers/audio/melange.rs`), et le son d'un programme POSIX (`/dev/dsp`) par-dessous. Un seul format passe : 48 kHz, stéréo, 16 bits ; `bo` convertit. Le volume et le choix de la sortie restent à la personne. Aucune question, car un son n'apprend rien sur elle ; l'interrupteur « Avis et son » de Permissions fait taire une application, qui n'en sait rien. Fermer l'application coupe son son. **Limites** : pas de micro ; une voix a jusqu'à 100 ms de retard, davantage tant qu'un programme POSIX joue ; un MP3 est à décoder par l'application. Preuves : `tools/ci/banc_son.py` écoute la carte de l'émulateur (AC'97 et HDA), `tools/audio/test_melange.rs`.
- **Réseau local** (`BOUCHAUD_SERVICE_V1`) : `ecoute: 8080` au manifeste, puis `Service::ouvre(8080)?.accueille(délai)`. La personne permet « recevoir des connexions de votre réseau local », à part d'Internet. Un seul port, celui annoncé ; une demande venue d'un autre réseau reste sans réponse. Retirer l'accès ferme le port et les connexions ouvertes. **Rien n'est chiffré** : qui écoute le même réseau lit tout ce qui passe. Après avoir tout écrit, `Stream::termine` attend que l'autre ait tout reçu et dit s'il a coupé avant. Retirer l'accès, ou fermer l'application, arrête aussi un appareil en plein envoi (`BOUCHAUD_TCP_ORPHELIN_V1`) : avant, plus rien ne lui répondait et il insistait des minutes.
- **Relais** (`userland/apps/relais`) : un téléphone scanne un code, prend ou donne un fichier. **C'est du HTTP en clair** : sur le même réseau, quelqu'un d'équipé peut lire le fichier et le code, et s'en servir tant que Relais est ouvert. L'écran et la page du téléphone le disent : chez soi, pas sur un Wi-Fi public. Un chiffrement que le navigateur du téléphone accepterait sans alerte demande un certificat public, que cet ordinateur n'a pas. Dix appareils à la fois ; un appareil muet perd sa place en huit secondes. Un transfert coupé, trop gros ou sans place est effacé, et la raison est dite des deux côtés. Un fichier fait 2 Go au plus, 64 Mo sans volume personnel (`/persist` seul). Pas encore joué : un disque personnel réellement plein, un vrai téléphone. Preuves : `tools/ci/banc_service.py`, `tools/ci/banc_relais.py`.
- **Réseau chiffré** (`BOUCHAUD_BO_SUR_V1`) : `Network::securise()` ouvre une connexion TLS 1.3, et `Site` lit et envoie dessus. Le serveur doit prouver qu'il est l'hôte annoncé au manifeste, devant les autorités du système ; aucun réglage ne s'en passe, et rien n'est envoyé à un serveur refusé. Une page arrivée à moitié est une erreur. **`Site`** (`BOUCHAUD_SITE_V1`) garde la session entre deux demandes et la rouvre si le serveur a raccroché, décompresse (gzip contrôlé, borné par `max`) et ne renvoie jamais un envoi resté sans réponse. Une application POSIX embarque sa propre pile et ses propres autorités. La question montre toutes les adresses que l'accord ouvre. Météo (`userland/apps/meteo`) en vit : elle n'envoie que la ville choisie, au kilomètre, et garde le dernier relevé pour quand Internet manque. Preuve : `tools/ci/banc_reseau_sur.py` (47 contrôles, KVM, Météo comprise) et `system/tls-core/tests/session.rs` (face à OpenSSL).
- **Une seule fois ouverte** : l'ouvrir de nouveau ramène sa fenêtre ; deux exemplaires se partageraient le même dossier privé.
- **Désinstaller** (`BOUCHAUD_DESINSTALLATION_V1`) : un bouton dans Permissions, confirmé sur place. L'application, ses données, ses accès et son éditeur partent ensemble ; son nom redevient libre. Fermée d'abord ; celles du système restent.
- **Télécharger** (`BOUCHAUD_TELECHARGEMENTS_V1`) : « Téléchargements » du dossier personnel mène là où Nautile enregistre ; avant, Fichiers montrait un autre dossier, toujours vide.
- **Installer** (`BOUCHAUD_INSTALLATION_V1`, `src/gui/installation.rs`) : un double-clic dans Fichiers sur un `.bo` téléchargé montre son nom, sa version, son éditeur et ce qu'il pourra demander ; « Installer » le copie dans `Applications` sous le nom de son manifeste, puis l'ouvre. La copie est vérifiée avant de prendre la place de l'ancienne : on installe ce qui a été montré, ou rien. Du même éditeur, c'est « Mettre à jour », et les données restent ; ouverte, elle est d'abord à fermer. D'un autre éditeur, ou du nom d'une application livrée, c'est refusé.
- **Se tenir à jour** (`BOUCHAUD_MAJ_APPLICATIONS_V1`, `src/gui/maj_applications.rs`). `maj=https://…/NOM.bo` dans le manifeste : l'agent `/bin/bo-ota` (anneau 3, sans autorité) lit `NOM.bo.version` au démarrage, toutes les 6 h et sur demande, puis télécharge en mémoire une version plus récente. Le noyau vérifie l'éditeur, la signature, la version et l'API comme pour une installation à la main. Si elle ne demande rien de plus, elle remplace l'ancienne dès que l'application est fermée ; sinon la personne est prévenue et décide. Une version qui est tombée ne revient pas. Réglage : Personnalisation, Applications. Preuve : `tools/ci/banc_maj_applications.py`.
- **Ouvrir** : le lanceur montre chaque `.bo` sous le nom de son fichier, avec l'icône qu'il porte (note `0x4249`, 64×64 RVBA brut : le noyau ne décode aucune image d'un programme téléchargé) ; aucun bit d'exécution à poser. Fichiers montre `Applications` dans sa barre latérale.
- **Le manifeste ne donne rien, il ferme.** Dès le lancement et pour toujours, le processus perd POSIX : ni chemin (sauf polices et apparence), ni prise, ni `fork`, ni `execve`, ni signal vers un autre. Reste une **liste** : mémoire, fils, horloge, descripteurs confiés par le bureau. Un appel Linux ajouté demain est donc refusé d'office.
- **Un accès non annoncé est refusé sans déranger la personne** ; un accès annoncé pose la question une fois.
- **Choisir, c'est permettre.** `Document::ouvre`, `modifie` et `enregistre` font peindre par le noyau un panneau que l'application ne voit pas. Elle reçoit le fichier choisi et lui seul : ni ses voisins, ni leurs noms, ni le droit de le supprimer. Rien à annoncer, aucune question. Refusé si sa fenêtre n'est pas au premier plan ; un remplacement est dit avant. Carnet n'a ainsi aucun accès aux documents (`src/gui/choix.rs`, `src/gui/atelier/choix.rs`).
- **Ses données sont à la personne.** Permissions dit ce que chaque application a rangé dans son dossier privé, même désinstallée, et le supprime après confirmation ; ouverte, l'application est d'abord à fermer. C'est une suppression, pas un effacement des cellules du disque.
- **Chaque usage relit l'accord** : le retirer ferme les fichiers, dossiers et connexions déjà ouverts, même prêtés à un autre processus.
- **Versions** : `api=1.N` se lance sur tout noyau 1.M avec M ≥ N ; sinon le lancement est refusé, et dit pourquoi.

### Partager entre applications (BOUCHAUD_PARTAGE_V1)

Une application ne peut ni en nommer une autre, ni la lancer, ni savoir qu'elle existe. Elle propose un **genre** de contenu ; le bureau montre celles dont le manifeste l'annonce (`recoit: ["texte"]`) ; la personne choisit, et ce geste est l'accord. L'autre s'ouvre ou revient devant, et chacune tient un bout du même canal.

- Envoyer : `Channel::partage_texte(t)`, ou `Channel::vers(genre)` pour un autre contenu. Recevoir : `Event::Recu { genre, de, canal }`, puis `canal.prends_texte()`.
- `de` est le nom que le **système** connaît, pas celui que l'émetteur se donne.
- Prêter un fichier sans le copier : `envoie_avec`, avec `READ | INSPECT`. Celui qui reçoit ne peut ni l'écrire ni élargir ce droit ; retirer la permission de l'émetteur coupe aussi ce qu'il a prêté.
- **Internet ne se prête pas** : une poignée Reseau ou Flux passée à une autre application y est refusée. Chacune a la réponse de la personne, la sienne.
- Le canal dure tant que les deux le gardent. Si l'autre ne s'ouvre pas, se ferme ou se tait, l'émetteur reçoit `Ferme` ou `Delai`, jamais une attente sans fin.
- Genres : `[a-z0-9-]`, 24 lettres, 8 par application. Convention : « texte » est un message UTF-8, auquel on répond par un message quand il est pris.

### Ce que cela change par rapport à POSIX

Chaque ligne est un contrôle du banc ci-dessous, sauf mention contraire. Le même source, compilé sans manifeste, sert de témoin.

| Une application… | POSIX (témoin) | Native |
|---|---|---|
| plus sûre | lire et effacer un document, sortir sur Internet, tuer un autre programme : 14 gestes sur 14 réussissent (témoin lancé hors du bureau ; dans le bureau, les permissions filtrent réseau et documents, pas le reste) | 14 sur 14 refusés ; un fichier ou une destination à la fois, par un geste de la personne ; retirer l'accord coupe ce qui est déjà ouvert |
| plus facile à écrire | choisir un fichier : à écrire soi-même, avec accès à tout le dossier | `Document::ouvre()?`, une ligne ; `remplace` est atomique et durable sans `fsync` ni renommage |
| plus facile à distribuer | exécutable, icône, lanceur et droits à part | un fichier `.bo`, un double-clic pour l'installer ou le mettre à jour en gardant ses données ; le retirer efface ses accès (`banc_installation.py`) |
| plus robuste | sa mort est aussi propre ; un fichier réécrit sur place peut rester à moitié écrit après une coupure | une faute mémoire ferme fenêtre, panneau et connexions, le bureau continue ; après une coupure, `remplace` laisse l'ancien ou le nouveau (`run_coupure_persistance.sh`) |
| portable d'une version à l'autre | aucune version demandée : l'échec vient en cours d'usage | Carnet 1.0 (API 1.10, bibliothèque d'alors) marche sur le noyau 1.12 ; une application trop récente est refusée au lancement, avec la raison ; celle qui se passe d'une nouveauté déclare la version qui lui suffit et continue de marcher sur l'ancien système (Minuteur sur le système de `d0bf70b6`, essayé à la main dans les deux cas) |

Pas démontré : l'écriture par quelqu'un d'autre que ce projet ; deux versions **majeures** ; une distribution signée par un tiers (les clés du banc sont les nôtres) ; un annuaire d'éditeurs ; le retrait d'une clé par une vraie mise à jour (le banc démarre avec la liste).

Preuve : `tools/ci/banc_api_native.py` (163 contrôles, KVM ; le même source sans manifeste sert de témoin, puis Carnet, `userland/apps/carnet`, s'utilise à la souris et au clavier) et `COUPURE_PROGRAMME=… tools/ci/run_coupure_persistance.sh` (coupures pendant `remplace`). **PHYSICAL** (Trigkey) à `8054c2c7` : Carnet s'ouvre depuis le lanceur, « Enregistrer une copie… » et « Importer… » passent par le panneau, Permissions montre et supprime ses données (suppression jouée à `142cab50`). Refus d'un autre éditeur, mise à jour signée, installation, coupures : NOT_RUN.

Limites : la signature est lue avant l'ouverture, pas à chaque page chargée ensuite ; l'éditeur n'est retenu que pour les applications natives ; une poignée en transit dans un message non lu n'est pas coupée tout de suite, mais ne donnera rien ; un document choisi est à rechoisir au lancement suivant ; pas d'attente d'un Flux dans un waitset (lire avec un délai, dans une `Task`) ; ni serveur ni UDP dans la bibliothèque ; TLS 1.3 seulement.

Sources de revue : [`src/kernel/native/abi/numbers.rs`](https://github.com/bcharthur/bouchaud-os/blob/11c5b17ebc2d1e9ee0cf3d1851452e938bb2ea6f/src/kernel/native/abi/numbers.rs), [`src/kernel/native/abi/types.rs`](https://github.com/bcharthur/bouchaud-os/blob/11c5b17ebc2d1e9ee0cf3d1851452e938bb2ea6f/src/kernel/native/abi/types.rs), [`src/kernel/native/abi/dispatch.rs`](https://github.com/bcharthur/bouchaud-os/blob/11c5b17ebc2d1e9ee0cf3d1851452e938bb2ea6f/src/kernel/native/abi/dispatch.rs), [`src/kernel/native/fenetre.rs`](https://github.com/bcharthur/bouchaud-os/blob/11c5b17ebc2d1e9ee0cf3d1851452e938bb2ea6f/src/kernel/native/fenetre.rs), [`src/kernel/process/thread/lifecycle.rs`](https://github.com/bcharthur/bouchaud-os/blob/11c5b17ebc2d1e9ee0cf3d1851452e938bb2ea6f/src/kernel/process/thread/lifecycle.rs), [`userland/libs/bouchaud-sdk/include/bouchaud/abi.h`](https://github.com/bcharthur/bouchaud-os/blob/11c5b17ebc2d1e9ee0cf3d1851452e938bb2ea6f/userland/libs/bouchaud-sdk/include/bouchaud/abi.h).
