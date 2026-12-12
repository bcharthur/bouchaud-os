# Installation et mise à jour du Trigkey

Le système de référence démarre sur une **clé USB A/B**. Le Ryzen 7 5800H est identifié par CPUID. Le NVMe interne reste protégé au niveau transport. Le constructeur A/B embarque les services natifs et l’agent OTA. L’outil serveur installé au laboratoire incorpore des changements de #398 encore en revue sur GitHub.

La dernière installation observée a écrit le slot inactif, vérifié le contenu, démarré `0d1be736` et confirmé sa santé. Le slot B contient `cdb228a4`. Pour retrouver la séquence exacte et le verdict, consulter le [journal physique](TRIGKEY_CAMPAIGN.md). Pour le choix du slot et la distinction entre rollback local et nouvelle installation signée, consulter la [politique de récupération](UPDATE_RECOVERY.md). Le [guide de première utilisation](TRIGKEY_PREMIERE_UTILISATION.md) décrit le parcours du laboratoire.

## GO / NO-GO : installation LAB NVMe sur le Trigkey (2026-12-11)

**Avis : GO sous trois conditions** — (1) rien à conserver sur le disque interne, ou sauvegarde faite et vérifiée ; (2) une **seconde** clé USB pour l'installateur, la clé LAB actuelle restant intacte comme secours ; (3) accord explicite d'Arthur. Aucune écriture sur le vrai NVMe n'a eu lieu.

Commit : `651d323d` (`claude/lab-nvme-20261210`). Disque visé : le seul NVMe interne, Kingston OM8SEP4512N 512 Go, secteurs de 512 octets ; son numéro de série est gravé dans l'image et conservé hors dépôt. Tout autre disque est ignoré.

Image (hors dépôt, contient les secrets du labo, à ne pas diffuser) : `D:\Arthur\BouchaudOS\bouchaud-installation-nvme-651d323d.img`, SHA-256 `67323f3312d4f958d92d3f9346cf05111c7570df02d68b39b1271d87c4271f77`.

### Preuves

| Essai | Niveau | Résultat |
|---|---|---|
| Disque non autorisé seul : ignoré, rien d'écrit | QEMU | PASS |
| Installation, un disque témoin placé avant la cible reste identique octet pour octet | QEMU | PASS |
| Coupure de courant pendant l'installation, puis réinstallation | QEMU | PASS |
| Trois démarrages sans clé, dont un sans écran ; données conservées | QEMU | PASS |
| Boîte noire du disque interne relue après trois coupures | QEMU | PASS |
| Pilotage à distance et mises à jour signées A→B puis B→A | QEMU | PASS |
| Mise à jour cassée : retour automatique au slot sain | QEMU | PASS (`d3f9ffa4`/`79f94f2b`) |
| Coupure de courant pendant l'écriture d'une mise à jour | QEMU | PASS (`e689995e`) |
| Installateur production, disque vierge et disque étranger | QEMU | PASS |
| Image production sans jeton, clé LAB ni identifiants Wi-Fi | BUILD | PASS |
| Règle d'écriture, disposition du disque, garde (22 témoins négatifs) | HOST | PASS |
| Même commit en profil clé USB sur le Trigkey ; disque interne identifié en lecture seule | PHYSICAL | PASS |
| Installation et démarrage depuis le vrai NVMe | PHYSICAL | **NOT_RUN** |

### Risques résiduels

- Le firmware du Trigkey n'a jamais démarré ce système depuis le NVMe : ordre de démarrage et démarrage sans écran restent à constater.
- L'installation **détruit tout** le disque interne.
- Reconnexion Wi-Fi et réglages Bluetooth après redémarrage d'un système installé : NOT_RUN (pas de radio en machine virtuelle).
- La boîte noire perd au plus les dernières 45 secondes lors d'une coupure.
- Les canaux de mise à jour des profils clé et NVMe sont séparés par leur adresse, pas par le contenu signé du manifeste : ne pas publier à la main d'un canal dans l'autre.
- Le jeton de pilotage est dans l'image, non chiffré : un accès physique au disque le révèle.
- Pas de coupure d'alimentation à distance : si les deux slots étaient perdus, il faudrait une intervention avec une clé.

### Procédure

1. Écrire l'image sur la seconde clé (Rufus, mode DD). Ne pas réutiliser la clé LAB.
2. Brancher écran, clavier, câble réseau et cette clé ; choisir la clé dans le menu de démarrage du firmware.
3. L'écran liste les partitions du disque. Touche `I`, puis taper `EFFACER` (disque occupé) ou `INSTALLER` (disque vierge), Entrée. Ne rien débrancher pendant l'écriture.
4. À « Installation terminée », retirer la clé, Entrée. La suite (santé, pilotage, première mise à jour A/B) se vérifie à distance avec `BOUCHAUD_LAB_JSON=~/.config/bouchaud-lab/lab-nvme.json BOUCHAUD_LAB_DONNEES=~/.local/share/bouchaud-lab-nvme`.

### Récupération

- Installation interrompue : rebrancher la clé d'installation, l'écran d'installation revient.
- Mise à jour défaillante : retour automatique au slot précédent.
- Système installé qui ne démarre plus : démarrer sur la clé LAB (disque interne en lecture seule, diagnostic possible) ; réinstaller avec la clé d'installation.
- Revenir à l'ancien système : réinstaller celui-ci depuis son propre support et restaurer la sauvegarde.

## Qualification virtuelle de l'installation (2026-12-10, `e59ea691`, PHYSICAL=NOT_RUN)

Sur NVMe virtuel (QEMU/OVMF), image de production :

| Essai | Banc | Résultat |
|---|---|---|
| Installation sur disque vierge, démarrage sans la clé | `run_installation_qemu.py` | `PASS` |
| Disque portant un autre système : rien d'écrit sans la phrase EFFACER | `run_installation_qemu.py --etranger` | `PASS` |
| Partition d'état à travers coupures et changement de slot | `run_state_ab.sh` | `PASS` |
| Installateur hôte : relecture, réinstallation, montage abîmé puis réparé | `run_installe_ssd_qemu.sh` | `PASS` |
| Noyau qui panique ou gèle, métadonnées abîmées, santé jamais confirmée, mise à jour, récupération | `run_ab_rollback.sh` (`panique`, `gel`, `meta-0`, `meta-2`, `sante-ko`, `mise-a-jour`, `recovery-rollback`, `echecs-repetes`) | 8/8 `PASS` |

**Ce qui bloque une installation permanente pilotable.** L'image installable est
l'image de **production** : ni BRDP, ni mises à jour signées LAB, ni boîte
noire. L'image **LAB** les porte, mais met tous les disques internes en lecture
seule (`cle-usb-test`). Installer un système LAB sur le NVMe demande d'étendre
la règle d'écriture à un NVMe portant le GUID autorisé : c'est un changement de
garde de sécurité, à décider avant d'écrire sur le vrai disque.

## Dossier technique des phases de novembre

Les verdicts ci-dessous sont ceux des bancs à leur date. Les procédures d’installation sur image disque concernent un support dédié de test. Le support employé pour les campagnes physiques est la clé USB identifiée. [Protections de la clé](TRIGKEY_CLE_USB_TEST.md)

| Phase | Objet | État | Preuve |
|---|---|---|---|
| 0 | Fusion #300/#301/#302/#304, main vérifiée | **FAIT** | CI au SHA exact |
| 0 | « Unix & Filesystem Reliability » en check requis | Hors des quatre contextes requis au 4 décembre | API de protection de main |
| 1 | Disposition ESP / META / SYS-A / SYS-B / RECOVERY | **FAIT** (image) | QEMU TCG/OVMF (`trigkey-ab-preflight`, `run_ab_rollback.sh`) |
| 1 | Partition STATE | **FAIT** (image) | QEMU TCG/OVMF (`run_state_ab.sh`) |
| 2 | Installateur SSD dédié (hôte Linux) | **FAIT**, jamais lancé sur un vrai disque | HOST (13 tests) + QEMU TCG/OVMF (`run_installe_ssd_qemu.sh`) |
| 3 | Image de livraison unique (A/B + STATE, services, compositeur, DOOM, Navigateur, /etc, OTA stable) | **FAIT** ; Navigateur prouvé seulement dans le job CI qui a l'artefact | QEMU TCG/OVMF, image exacte, gestes réels (`test_livraison_qemu.py`) |
| 4 | Release signée, canaux, promotion | **FAIT (outillage)**, bloqué par la clé | HOST (31 tests, dont témoins négatifs) + QEMU TCG (banc A/B) |
| 5 | Agent OTA : vérification signée périodique | **TRANCHE 1 FAITE** (vérifie, n'installe pas) | HOST (`test_ota.rs`) + QEMU TCG (`run_ab_rollback.sh ota-verifie`, serveur HTTP hôte) |
| 5 | Agent OTA : téléchargement HTTPS, reprise, installation, redémarrage consenti, santé, rollback | Scénarios de panne en QEMU. Installation OTA LAB observée sur USB réel | QEMU TCG (`run_ab_rollback.sh ota-complet` et `ota-rollback`) |
| 6 | Ed25519, anti-retour, refus sans clé | **FAIT** | HOST + QEMU TCG |
| 6 | Rotation et révocation de clé | **PROCÉDURE** | aucun banc |
| 7 | Rollback, recovery | **FAIT** | QEMU TCG (`run_ab_rollback.sh`, 11 scénarios) |
| 8 | Persistance à travers coupures et changement de slot | **FAIT** | QEMU TCG/OVMF (`run_state_ab.sh` : A, A, B ; compteur 1, 2, 3) |
| 9 | Réseau RTL8168, DHCP, DNS, TLS, horloge | LAN et pages HTTPS exercés sur images de lot. Chaque refus TLS et scénario d’horloge garde son propre niveau. | [Campagnes physiques](TRIGKEY_CAMPAIGN.md) |
| 10 | `bo-update status|historique|verifier|consentir` (Terminal) | **FAIT** | compile, garde des commandes ; exécution QEMU : voir ci-dessous |
| 11 | Qualification physique | Huit contrôles LAB sur `0d1be736` | [Rapports par SHA](TRIGKEY_CAMPAIGN.md) |
| 12 | Scripts Windows | **NON FAIT** | procédure manuelle ci-dessous |

Détail des lignes marquées « voir ci-dessous » :

- **Partition STATE (phase 1, `BOUCHAUD_STATE_AB_V1`).**
  - `build_trigkey_ab_image.sh` pose une 6e partition `BOUCHAUD-STATE` (256 Mio dans l'image, type `B0DC8A5D-0001`), la dernière du disque, à zéro.
  - Le noyau la monte comme volume persistant (`installation::monte_le_systeme_installe`) : `/persist` vit dessus. Une mise à jour réécrit un slot, jamais STATE.
  - Chaque démarrage d'un système installé incrémente `/persist/.bouchaud/demarrages`, puis synchronise et journalise `BOUCHAUD_PERSIST_DEMARRAGES n=… slot=…`. C'est le témoin du banc.
  - **Montage sain (`BOUCHAUD_MONTAGE_SAIN_V1`, revue #307).** Le montage distingue :
    - volume **neuf** : les deux superblocs entièrement nuls ;
    - **restauration complète** ;
    - **échec** : zone ou table illisible, table incohérente, superblocs abîmés mais non nuls, ou un seul fichier non relu.

    Après un échec, ni le compteur ni aucune synchronisation n'écrivent : `persistance::synchronise` rend `REFUS_MONTAGE_INCOMPLET` pour tout appelant, et le disque reste intact pour une réparation. Le journal le dit : `BOUCHAUD_PERSIST_MONTAGE etat=echec raison=… consequence=lecture_seule`.
  - **Défaut trouvé par ce banc et corrigé.** `persistance::monte()` tenait le verrou tournant du RAMFS pendant ses lectures disque. Sur NVMe, une lecture cède le processeur, et LOCKDEP paniquait (`held_rank=50 … acquiring=scheduler-transition`) au premier montage. Le disque est désormais lu sans verrou, et le dépôt dans le RAMFS se fait sous verrou, sans E/S. Ce défaut n'apparaissait qu'avec une persistance sur NVMe, que rien n'exerçait jusque-là.
- **Installateur SSD dédié (phase 2, `BOUCHAUD_INSTALL_SSD_V1`).**
  - `tools/install/installe_ssd.py` s'exécute **sur un hôte Linux** : le SSD dédié y est branché (adaptateur USB-NVMe ou baie) avant d'être monté dans le Trigkey.
  - `liste` montre les disques. `installe` exige la cible **et** son identité exacte `modèle|série|octets`, lue dans `/sys/block`. Il ne choisit jamais de disque.
  - Le mode par défaut est un dry-run. `--execute` demande en plus la phrase tapée `EFFACER <SÉRIE>`.
  - Refus :
    - une partition (et non le disque entier) ;
    - un disque utilisé **directement ou indirectement** (revue #307). Les dépendances de stockage sont remontées dans sysfs (`holders`/`slaves`, récursivement) depuis chaque système monté et chaque swap. Cela couvre LVM, dm-crypt, RAID md, tout device-mapper et les membres btrfs. Une pile ouverte mais non montée suffit à refuser (`detenu_par`). Une source `/dev/…` non résoluble, comme `/dev/root`, est refusée : en cas d'ambiguïté, on refuse ;
    - un numéro de série illisible ;
    - une image altérée ou plus grande que le disque ;
    - une image dont la dernière partition n'est pas STATE.
  - Après écriture : `fsync`, puis **relecture intégrale** comparée à l'empreinte. STATE est ensuite étendue jusqu'à la fin du disque : GPT de secours écrite avant la primaire, CRC recalculés, relecture des deux.
  - Sa **zone persistante finale** (les 128 derniers Mio, là où le noyau la cherche) et son premier Mio sont ensuite **mis à zéro, synchronisés et relus**. Rien d'une installation précédente ne peut réapparaître (revue #307).
  - Banc `run_installe_ssd_qemu.sh`, sur un fichier de 2 Gio, 6 démarrages QEMU :
    1. Un témoin vérifie qu'un refus de confirmation n'écrit rien.
    2. Installation, puis compteur 1 puis 2.
    3. **Réinstallation sur ce SSD déjà utilisé**, puis compteur 1 (volume neuf) et 2 : rien de l'installation précédente ne réapparaît.
    4. **Les deux superblocs abîmés** : montage `echec`, aucun compteur, zone **identique octet pour octet** après le démarrage.
    5. **Réparation** : compteur 3, l'état d'avant est intact.
  - La commande noyau historique `installer --go [--ecrase]` (ESP + SYSTEME, sans A/B, sans identité) **ne doit pas servir** pour le Trigkey.
  - **Jamais lancé sur un vrai disque** par cette session.
- **Image de livraison unique (phase 3, `BOUCHAUD_LIVRAISON_V1`).**
  - **Une seule image** : `build_trigkey_ab_image.sh` (avec `BO_NATIF_LADYBIRD`). Le ramdisk de chaque slot est le système complet assemblé par `assemble_systeme.sh` :
    - `serviced`, `healthd`, `updated`, `logd` ;
    - `composited` ;
    - DOOM (doomgeneric épinglé, Freedoom 0.13.0 vérifié) ;
    - Navigateur et ses processus (artefact natif de la CI), avec ses certificats, ses polices et sa page d'accueil ;
    - `/etc/bouchaud/version` (version, commit, séquence, canal) ;
    - `/etc/bouchaud/ota.conf` : canal **stable**, téléchargement automatique, redémarrage **sur consentement** ;
    - `/etc/bouchaud/composants` : ce qui est embarqué et ce qui manque. Sans Navigateur, l'image est marquée `livrable=non`.
  - **Image de release.** Avec `BO_SEQUENCE > 0`, elle porte aussi son registre anti-retour (slot A = N, plancher N) : un système fraîchement installé ne se repropose pas sa propre release.
  - **Test sur l'image exacte** (`test_livraison_qemu.py`).
    - Il démarre une copie jetable sous QEMU/OVMF (NVMe, e1000) et utilise la **souris de QEMU**. La géométrie du bouton Démarrer et des lignes du menu est journalisée par l'Atelier lui-même.
    - Il ouvre le Terminal, DOOM puis Navigateur par le menu Démarrer, et exige pour chacun la fenêtre, le processus ring 3 et la **première trame livrée**. Pour Navigateur, il exige aussi la première trame de son interface.
    - Il exige enfin la santé des services, STATE montée, l'agent OTA actif, aucune panique, et l'image inchangée.
    - Verdicts : `LIVRAISON_QEMU_OK` (livrable) ou `PARTIEL` (Navigateur absent, dit).
    - Le job CI `ladybird / image Trigkey de livraison` le lance avec `--exige-ladybird`. Le workflow de release aussi : **une release sans Navigateur est refusée**.
  - **Preuve locale** (sans l'artefact Navigateur) : bureau, Terminal (invite `root:/$`), DOOM (écran titre Freedoom), STATE, OTA, aucune panique. Verdict `LIVRAISON_QEMU_PARTIEL` honnête.

## OTA actif sur l'image livrée (`BOUCHAUD_OTA_V1`)

- **Configuration embarquée** : `/etc/bouchaud/ota.conf`.
  - `canal=stable` ; la source est `releases/latest/download` du dépôt.
  - `telechargement=consenti` : vérification, téléchargement et préparation du slot inactif sont **automatiques**.
  - `redemarrage=demande` : **jamais** de redémarrage sans `bo-update consentir`.
  - Option `redemarrage=fenetre:HH-HH:MIN` : redémarrage automatique entre HH et HH (UTC), seulement après MIN minutes **sans aucune entrée** clavier ou souris (au moins 5). Il n'y a jamais de redémarrage pendant une session active.
- **Vérification** : au démarrage, **dès que le réseau a un bail** (sans délai d'abandon), quand il revient après une perte, toutes les 6 h, et à la demande (`bo-update verifier`).
- **État persistant dans STATE.**
  - `/persist/.bouchaud/ota-etat` contient : `version`, `commit`, `canal`, `slot_actif`, `release_slot_actif`, `release_slot_inactif`, `plancher`, `release_en_echec`, `dernier_demarrage`, `reseau`, `derniere_verification`, `dernier_telechargement`, `prochaine_installation`.
  - `/persist/.bouchaud/ota-historique` garde les 50 dernières lignes : refus, installations refusées, candidat prêt, redémarrage et son consentement, **rollback** (lu dans la raison du chargeur).
  - **Lecture** : `bo-update status` et `bo-update historique`, dans le Terminal de l'Atelier.
  - **Écriture** : en RAMFS sous verrou, sans E/S. C'est l'écriture différée qui synchronise, et avant un redémarrage OTA, une synchronisation explicite.
- **Canal `testing`** : non automatisé. GitHub n'offre pas d'URL « dernière prerelease », et un canal testing exige une étiquette précise. **BLOCKED** : à concevoir (pointeur de canal signé).

## Campagne D : réseau hostile (`BOUCHAUD_OTA_RESEAU_V1`, banc `ota-reseau`)

Un seul banc, `tools/ci/run_ab_rollback.sh ota-reseau` (QEMU TCG/OVMF, NVMe, e1000), sert la release 1001 depuis un réseau hostile. Le serveur HTTPS de banc est `tools/ci/serveur_ota_banc.py` : chaque défaut est volontaire, unique et journalisé côté serveur. Séquence attendue et obtenue en local : `A~ A* B+`.

| Défaut | Conséquence exigée | Preuve |
|---|---|---|
| Source au certificat d'une **CA inconnue** (même nom, même adresse) | Refus **avant toute requête** : `certificat_non_fiable` | `BOUCHAUD_OTA_TLS_REFUS … ancre de confiance inconnue` ; aucun `GET` côté serveur |
| Source en **HTTP 500** | Refus nommé : `manifeste_http_erreur` | `BOUCHAUD_OTA_HTTP_STATUT statut=500` |
| **Partie altérée** (bonne taille, un octet changé) | Contenu, pas transport : téléchargement refusé (`partie_empreinte_differente`), **non** repris sur place, relance du cycle à 60 s | historique `telechargement_refuse`, `BOUCHAUD_OTA_RELANCE dans_s=60` |
| **Partie tronquée** (Content-Length complet, moitié du corps) | Transport : **cette** partie reprise | `REPRISE … part002 essai=1 raison=partie_tronquee`, puis `essai=2 resultat=ok` |
| **Lien coupé 20 s** (`set_link`) après la partie 3 | Reprise de la partie 4 au retour du lien | `REPRISE … part004 essai=[2-4] resultat=ok` |
| **Alimentation coupée** après la partie 5 | Démarrage suivant : interruption **vue dans STATE**, rien d'écrit dans un slot ; tout recommence depuis la partie 0, sous signature | `BOUCHAUD_OTA_TELECHARGEMENT_INTERROMPU`, slot A `raison=actif`, puis installation, `B+` |

Changements de comportement apportés par cette campagne :

- **TLS strict pour l'OTA** (`BOUCHAUD_TLS_CONFIANCE_V1`).
  - Le **premier essai du banc a montré** que le noyau acceptait le certificat d'une CA inconnue et téléchargeait toute la release depuis ce serveur. Le client HTTPS du noyau, conçu pour le navigateur, signalait `[TLS !]` mais continuait.
  - Désormais, une source `https` exige à chaque redirection une chaîne de confiance, le nom couvert et un certificat non expiré, **avant** d'envoyer la requête. Une session keep-alive non fiable n'est pas réutilisée, et une redirection vers `http` est refusée.
  - Un miroir déclaré `http` reste permis : la décision repose sur la signature du manifeste.
  - Le navigateur ne change pas.
- **Relance bornée** : après un échec récupérable, 60 s, puis 120 s, … sans dépasser 6 h. Une réussite remet le compteur à zéro.
- **État relu sur STATE** au démarrage : le dernier téléchargement et la dernière vérification traversent les redémarrages, dans des bornes (32 champs, clés `[a-z0-9_]`).
- **Ce qui n'existe pas encore** : la reprise **d'octets** à travers un redémarrage. Les parties vivent en RAM. Une coupure fait tout recommencer, et rien n'est jamais installé à partir d'un téléchargement incomplet.

## Politique OTA en anneau 3 (P4, `BOUCHAUD_OTA_ANNEAU3_V1`)

**Fait (branche `claude/trigkey-ota-ring3`).** L'agent quitte le noyau.

- **L'agent** : `/bin/bo-ota` (`userland/services/ota/`, Rust std, musl statique).
  - C'est un service **non critique** de `serviced` ; le contrat de santé v3 est inchangé.
  - Il fait ce que faisait le fil noyau `ota`, avec les mêmes lignes de journal :
    - vérification signée et HTTPS strict ;
    - parties avec reprise, préparation dans `/update/`, `pret generation=N` ;
    - nouvel essai après un refus ;
    - état et historique dans STATE.
- **Le TLS** : la pile du **dépôt**, sans bibliothèque tierce. Le blocage « choix d'une pile TLS en anneau 3 » est donc levé sans import.
  - `system/tls-core` compile les **fichiers** TLS du noyau (`#[path]`) : une correction s'applique aux deux dans le même commit, avec les mêmes racines.
  - Le handshake est générique sur un `Transport` et une `Plateforme` (aléatoire, heure). `validate.rs` ne lit plus aucune horloge.
- **Ce que le noyau garde** :
  - **L'installation** : `updated` installe, et le noyau revérifie tout au `begin` et au `finish`.
  - **Son état d'autorité**, publié en lecture seule et régénéré à chaque ouverture : `/proc/bouchaud/ota`. On y trouve les clés de confiance, l'anti-retour, les releases des slots, le candidat, les refus, le bail réseau, le consentement et les demandes de vérification.
  - **Le redémarrage**. L'agent écrit `/update/redemarrage` ; le noyau ne le suit que si META porte un candidat, puis selon la politique ou le consentement.
- **Conséquence** : un agent compromis peut gaspiller de la bande passante ou se taire. Il ne peut ni installer une image non signée, ni redescendre de version, ni redémarrer sans candidat vérifié.

**Preuves.**
- `tools/ci/test_bo_ota_tls.sh` (CI Fast) : la pile du noyau sur un socket Linux, contre de vrais serveurs TLS 1.3.
  - CA de banc : acceptée, octets et empreinte exacts.
  - CA inconnue et nom non couvert : refusés **avant** toute requête (le serveur n'en reçoit aucune).
  - Serveur absent : refus de transport.
- `ota-complet` en local, sous QEMU TCG : `A* B+ B=` et `AB_OTA_COMPLET_OK`.
  - 24 parties en HTTPS strict depuis l'anneau 3 ;
  - partie 5 coupée, puis reprise ;
  - premier `finish` refusé volontairement, puis reproposé (génération 2) ;
  - candidat, redémarrage décidé par le noyau, B commité, puis `a_jour`.
- Les autres bancs `ota-*` sont qualifiés par la CI.

**Reste à faire.**
- Profil de sécurité dédié à l'agent. Il tourne aujourd'hui avec le profil `System` de `serviced`, comme les autres services.
- Reprise d'octets d'un téléchargement à travers un redémarrage.
- Chaîne TLS **réelle** de GitHub depuis l'anneau 3 : P11b, physique ; le proxy de la session intercepte TLS.

## Incident intermittent `ota-complet` (non résolu, surveillé)

- **L'échec.** `ab-rollback (ota-complet)` a échoué **une fois** en CI, au SHA ec0ea87, au démarrage 1 (verdict `A!`).
- **Cause inconnue.** À ce SHA, la trap du serveur de banc écrasait celle qui lance le diagnostic (corrigé dans d993d63).
- **Depuis** : succès en CI à d993d63 (×2), 6f44125 et `main@df30caa` ; 5 succès en local.
- **Statut.** Ce n'est **pas** considéré comme résolu. Tout nouvel échec doit être diagnostiqué : les lignes `AB_DIAG` OTA, `updated` et HTTPS figurent désormais dans le journal du job.
- **Nouvel indice** : `ota-rollback`, run 43301393229, SHA 260fc0c, même verdict `A!` au démarrage 1.
  - Ce que montre `AB_DIAG` :
    - la partie 13 attend 12,8 s puis revient vide ;
    - les trois essais suivants reviennent vides en 3 s, **sans poignée TLS terminée** ;
    - le téléchargement est refusé.
  - **Cause probable**, côté banc :
    - le serveur HTTPS de banc faisait sa poignée TLS dans sa boucle d'acceptation, sans délai ;
    - une connexion figée bloquait donc toutes les suivantes ;
    - le banc `ota-reseau`, avec sa coupure de lien, a reproduit ce blocage de façon déterministe.
  - **Correction** : `tools/ci/serveur_ota_banc.py` fait la poignée dans le fil de chaque connexion, avec un délai de 60 s.
  - **Statut inchangé** : ce n'est **pas** déclaré résolu tant que des runs ultérieurs n'ont pas été observés, et la cause du premier gel de connexion, côté invité, reste inconnue.

## Agent OTA, tranche 2 : de la release signée au slot actif (`BOUCHAUD_OTA_V1`)

**Validé sous QEMU TCG/OVMF, sur deux versions système réellement distinctes. Non testé sur le Trigkey.**

- **Consentement explicite**, dans la configuration :
  - `telechargement=consenti` : sans lui, l'agent signale `consentement_requis` et ne télécharge rien ;
  - `redemarrage=consenti` : sans lui, il installe puis attend (`BOUCHAUD_OTA_REDEMARRAGE_EN_ATTENTE`).
  - Il n'existe pas de mode implicite.
- **Téléchargement.** La première source dont le verdict est `disponible` est retenue, ce verdict reposant sur le manifeste signé seul.
  - La release est publiée **en parties de 4 Mio** (`fabrique_release.py --parties-mio 4`, ajouté au workflow `release-trigkey.yml`).
  - Deux bornes l'imposent : le client HTTPS du noyau plafonne une réponse à 8 000 000 octets, et un fichier RAMFS à 64 Mio.
  - Chaque partie est vérifiée contre l'index (taille, SHA-256), et **le flux entier contre le manifeste signé** (taille, SHA-256). Une partie non conforme est refusée, et rien n'est mis en place.
- **Reprise.** Une partie qui échoue côté réseau est retentée (4 essais, pause croissante). Les parties déjà vérifiées sont conservées. Une partie reçue mais différente de l'index n'est **pas** retentée.
- **Installation.** L'agent met la release en place dans `/update/` et pose `pret` en dernier. `updated` (ring 3, seul détenteur de la capacité d'installation) l'installe dans le slot **inactif**. Le noyau revérifie tout à `begin` et à `finish` : signature, matériel, plancher, empreinte relue sur disque.
- **Après installation.** Redémarrage consenti, puis le chargeur démarre le candidat, puis commit de santé ou rollback automatique.
- **Release en échec.** Une release qui a échoué sa santé sur cette machine (son slot est Mauvais) n'est **jamais reproposée** (`release_deja_en_echec_ici`). Une release plus récente l'est.
- **CA de banc.** Feature `banc-ca-dev` plus `BOUCHAUD_CA_BANC_DEV`, pour servir l'HTTPS de l'hôte sous QEMU. La variable seule fait échouer la construction. `tools/verifie-cle-dev.py` refuse la feature dans `default`, toute mention dans un chemin de livraison, et toute pose de la variable hors du banc A/B.

| Banc QEMU TCG | Ce qui est exigé | Résultat local |
|---|---|---|
| `ota-complet` | A (release 1000, noyau v1) télécharge en **TLS 1.3** (chaîne vérifiée, CA de banc) la release 1001 : 24 parties. La partie 5 est **coupée une fois** par le serveur et doit être reprise. `updated` installe dans B, puis redémarrage consenti, B démarre (**autre noyau** : `BOUCHAUD_BUILD commit=ota-v2-…`), commit de santé, plancher à 1001. Au 3ᵉ démarrage, l'agent est `a_jour`, sans nouveau téléchargement. STATE : compteur 1, 2, 3 | `A* B+ B=`, `AB_OTA_COMPLET_OK` |
| `ota-rollback` | Même chaîne, mais la release 1001 a un service critique défaillant : trois démarrages B refusés, puis **retour automatique à A**. STATE : compteur strictement croissant sur les 5 démarrages. Plancher **inchangé**. Au retour sur A : `release_deja_en_echec_ici`, **aucun** retéléchargement | `A* B- B- B- A=`, `AB_OTA_ROLLBACK_OK`, compteur 1 à 5 |

**Limites.**
- Les parties téléchargées vivent en RAM : la reprise vaut à l'intérieur d'un démarrage, pas à travers un redémarrage.
- Une source dont l'image ne vérifie pas n'entraîne pas de repli sur une autre source dans le même cycle : le cycle suivant réessaie.
- Le tout-automatique n'existe pas.
- L'image de production n'embarque pas encore `ota.conf`.
- **Physique** : non testé sur le Trigkey (RTL8168, horloge, racines publiques vers github.com, coupure secteur pendant l'écriture).

## Agent OTA, tranche 1 (`BOUCHAUD_OTA_V1`)

- **Fonctionnement.** Tâche noyau `ota`, lancée au démarrage. Elle attend un bail réseau, puis vérifie à chaque cycle (au démarrage, puis toutes les 6 h) chaque ligne `source=` de `/etc/bouchaud/ota.conf`.
  - Elle télécharge `<source>/manifest` et `<source>/manifest.sig`, en HTTPS (TLS et racines du noyau) ou en HTTP pour un miroir local.
  - Seul un statut **200** est accepté.
  - Elle décide **uniquement sur le manifeste signé**, jamais sur `release.json`, avec `update-core::ota::decide`. C'est la même politique que `begin` : clé de confiance, manifeste v2 canonique, matériel, plancher anti-retour, et release plus récente que le slot courant.
  - Elle journalise `BOUCHAUD_OTA_VERIFIE source=… resultat=disponible|a_jour|refuse raison=…`.
- **Canal stable.** La source est `https://github.com/<owner>/<repo>/releases/latest/download`. Le « latest » de GitHub est la dernière release **non** prerelease, c'est-à-dire une release promue par `release-trigkey.yml`.
- **Fail closed.** Sans clé de production engagée, chaque source est refusée (`aucune_cle_de_confiance`).
- **Ce que la tranche 1 ne fait pas.** Elle ne télécharge pas l'image, n'installe rien et ne redémarre pas : une installation demandera le consentement (tranche 2). Le mode tout-automatique n'existe pas. L'image de production n'embarque pas encore `ota.conf`, l'agent y est donc inactif (`BOUCHAUD_OTA_INACTIF`).
- **Preuves.**
  - HOST : `tools/update/test_ota.rs`. Il couvre les cas « disponible », « à jour » et « installation neuve », plus des témoins de refus : aucune clé, autre clé, octet ou bit altéré, rétrogradation signée, autre matériel, v1, non canonique, registre illisible.
  - QEMU TCG : `run_ab_rollback.sh ota-verifie`, avec une carte e1000 et le réseau utilisateur de QEMU. L'hôte sert six sources. Le banc exige exactement six verdicts : `ok` disponible (1001), `egal` à jour (1000), `vieux` rétrograde, `arm` matériel incompatible, `autre` signature non fiable, `absent` injoignable. Il exige aussi qu'**aucune** installation ne démarre et que le serveur ait réellement été sollicité.
  - **Défaut trouvé par ce banc et corrigé** : un 404 était lu comme un corps de manifeste.
- **Non qualifié** : la mise à jour de production par le canal stable doit être éprouvée avec sa clé et son image. Les visites de GitHub par Navigateur et les installations OTA du canal LAB ont des preuves physiques séparées.

## Ce qui est en place

### Anti-retour (`BOUCHAUD_ANTI_RETOUR_V1`, PR #305)

Voir `UPDATE_RECOVERY.md` § « Authenticité ≠ anti-rollback ».

- **Manifeste v2 signé.**
  - Il porte une séquence monotone et une famille matérielle.
  - Le plancher est stocké dans META, blocs 3 et 4 (deux copies, CRC).
- **Refus.** Le noyau refuse :
  - une release plus ancienne que le plancher ;
  - un manifeste v1 après un plancher ;
  - une autre famille matérielle ;
  - un registre illisible.
- **Rollback local.** Il reste possible.
- **Preuves.**
  - HOST : `tools/update/test_anti_retour.rs`, 11 tests, dont une coupure à chaque octet.
  - QEMU TCG : `run_ab_rollback.sh mise-a-jour`. Le banc vérifie le refus d'une release signée plus ancienne et d'une release signée pour un autre matériel. Il vérifie aussi que le plancher monte au commit de santé.

### Clés de production (`BOUCHAUD_CLES_PRODUCTION_V1`)

- **Liste des clés.** `src/kernel/update/cles_production.rs` liste les moitiés publiques des clés de production.
  - Elle est décodée à la compilation : une clé mal formée casse la construction.
  - **Elle est vide** : un système de production refuse toute installation (`aucune_cle_de_confiance`).
- **Clé de banc.** Elle n'existe que dans une construction `banc-cle-dev` (feature + variable).
  - Elle naît et meurt dans un répertoire temporaire de `run_ab_rollback.sh`.
- **Garde `tools/verifie-cle-dev.py`.** Ce garde refuse :
  - la feature dans `default` ;
  - toute mention de la clé de dev dans un chemin de livraison (`release.yml`, `release-trigkey.yml`, les deux scripts d'image) ;
  - tout bloc PEM de clé privée commité ;
  - un `release-trigkey.yml` déclenchable autrement qu'à la main ;
  - un secret lu hors environnement protégé ;
  - un runner `self-hosted`.

### Chaîne de release (`BOUCHAUD_RELEASE_V1`)

| Pièce | Rôle |
|---|---|
| `tools/release/build_trigkey_ab_image.sh` | image disque A/B + **image d'un slot** (`system-slot.img`, la charge utile d'une mise à jour) ; refuse un arbre sale |
| `tools/release/smoke_trigkey_ab_qemu.sh` | démarre une **copie jetable** de cette image sous QEMU/OVMF et exige un vrai signal de santé ; échoue si l'empreinte de l'original a changé (revue #306, témoin `test_trigkey_ab_smoke.py`) |
| `tools/release/verifie_artefacts_release.py` | avant signature et avant publication : `SHA256SUMS` couvre **exactement** les fichiers publiés ; disque == empreinte de construction == `manifest-ab.json` ; image de slot == manifeste signé ; preuve QEMU du même commit ; signature par une clé engagée, jamais `developpement` |
| `tools/release/garde_release.py` | refuse : hors `main` ; qualification non verte **au SHA exact** (CI Fast, Integration, Non-regression Gate, Reliability V3, Unix & Filesystem Reliability) ; aucune clé de production engagée ; étiquette existante ; version réutilisée ; séquence non croissante |
| `tools/release/fabrique_release.py` | manifeste v2 canonique, signature Ed25519, `release.json`, `SHA256SUMS` ; refuse une signature qui ne vérifie avec aucune clé engagée (mauvais secret), une sortie non vide |
| `tools/release/cle_publique.py` | extrait la moitié publique d'une clé (hors ligne) |
| `.github/workflows/release-trigkey.yml` | **manuel seulement** : garde → image + QEMU → signature (environnement `trigkey-testing`) → prérelease immuable `trigkey-s<N>-<version>` ; promotion `testing → stable` sans nouvelle signature (environnement `trigkey-stable`) |

- **Ce qui ne publie rien.** Un push, même sur `main`, ne publie rien, et une pull request non plus.
- **Le secret.** Il n'est lu que dans le job `signe`, après approbation de l'environnement.
  - Il est écrit dans un fichier 0600, puis effacé.
  - Le job vérifie que la signature correspond à une clé **engagée dans le dépôt**.
- **Lien avec le banc A/B.** Le banc `run_ab_rollback.sh mise-a-jour` installe un manifeste produit par `fabrique_release.py`, avec la clé de banc.
  - Le format émis par la release est donc celui que le noyau installe (QEMU TCG).

**Aujourd'hui, toute exécution du workflow est refusée par la garde.** Le motif est `aucune_cle_de_production_engagee`, et ce refus est voulu.

### 4. Rotation et révocation

- **Rotation.** Elle se fait en trois étapes :
  1. Engager la nouvelle clé publique à côté de l'ancienne.
  2. Publier une release signée par l'**ancienne**, qui fait confiance aux deux.
  3. Remplacer ensuite le secret par la nouvelle clé.
- **Révocation.** Retirer l'ancienne clé de `cles_production.rs` dans une release suivante.
  - Une machine qui n'a pas reçu cette release fait encore confiance à l'ancienne clé.
  - Aucun banc ne prouve encore ce scénario.

## Risques de perte de données

- `installer --go --ecrase` (installateur noyau existant) détruit les partitions étrangères du NVMe. **Ne pas l'utiliser sur le Trigkey.**
- Une clé privée perdue empêche toute mise à jour signée.
- Une clé privée divulguée permet d'installer n'importe quoi au-dessus du plancher. Il faut alors la révoquer en urgence.
- Le plancher anti-retour ne descend jamais. Une release publiée par erreur avec une séquence très haute bloque toutes les suivantes.
  - Il faut alors republier avec une séquence encore plus haute.
  - D'où la garde de monotonie, et la saisie manuelle de la séquence.
