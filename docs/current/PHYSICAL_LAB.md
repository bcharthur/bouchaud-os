# Bouchaud Physical Lab

`BOUCHAUD_LAB_PHYSIQUE_V1`. Construire, signer, déployer, redémarrer, qualifier et rétablir des candidats sur le Trigkey Speed S5, **depuis un commit Git, sans intervention**, pendant que le développement continue.

**État au 4 décembre.** Le laboratoire est intégré depuis #396. Les huit contrôles ont qualifié l’image composée `0d1be736`, sur USB A/B, avec `cdb228a4` dans le slot de secours. La chronologie inclut aussi les gels, retours au slot précédent et tentatives sans installation. [Campagnes et SHA](TRIGKEY_CAMPAIGN.md)

## Réseau et publication du canal LAB

Le déploiement observé utilise le Trigkey en Ethernet vers la box et le PC en Wi-Fi. Le collecteur de #398 vérifie l’annonce de découverte, puis l’identité du pair BRDP. La télémétrie vise le pair authentifié. Le miroir sert une release LAB signée. Le câble en lien local demeure le secours. Le chemin PC en Ethernet a été répété sous KVM (13/13 sur l’image de banc `14b644e5`). La continuité après une vraie extinction prolongée du PC demande sa propre observation. [Campagne réseau](https://github.com/bcharthur/bouchaud-os/pull/398#issuecomment-7379102407)

Le 3 décembre, `update-status` est resté muet avant deux comparaisons Wikipédia. L’ancien outil publiait avant de vérifier la joignabilité et pouvait laisser `49123198` disponible pour un cycle OTA ultérieur. Les deux rapports portent `INJOIGNABLE_AVANT`. Une installation de ce SHA par cet incident n’est pas établie. Dans #398, `cec67be4` vérifie la cible avant publication et remet le canal sur la release du dernier sain après une fin sans qualification. Servir une séquence déjà installée donne `AJour`. Rétablir volontairement un ancien **contenu** après une installation confirmée utilise au contraire une **nouvelle séquence**. [Correctif du miroir et tests](https://github.com/bcharthur/bouchaud-os/commit/cec67be460dcd1af913afeaa780f6ffebc90f868)


## Principe : aucune seconde infrastructure

| Besoin | Mécanisme existant réutilisé |
|---|---|
| Image USB amorçable A/B | `build_trigkey_ab_image.sh`, profil `BO_PROFIL=lab` |
| NVMe interne intouchable | feature `cle-usb-test` : ATA et NVMe en lecture seule au niveau du transport ; seule la clé dont le GUID GPT est gravé dans le noyau est inscriptible (`TRIGKEY_CLE_USB_TEST.md`) |
| Signature LAB ≠ production | feature `cle-lab` + `BOUCHAUD_CLE_LAB` (moitié publique) ; le noyau LAB ne fait confiance qu'à cette clé ; `fabrique_release.py --canal lab --cle-lab` |
| Canal LAB ≠ stable | `ota.conf` : `canal=lab`, `source=` miroir HTTP du labo, `redemarrage=consenti` |
| Transfert, vérification, slot inactif | `bo-ota` (ring 3) télécharge par parties ; `updated` écrit le slot **inactif** ; le noyau revérifie signature, plancher anti-retour, empreinte relue sur disque |
| Redémarrage, bascule, rollback | chargeur A/B : essais bornés, retour automatique au slot sain, RECOVERY après échecs répétés |
| SHA réellement démarré, santé | BRDP `update status` : `build_commit` du binaire qui répond, slot, raison du chargeur, `health_confirmed` |
| Journaux, métriques, anomalies | BRDP (`status`, `services`, `memory`, `rtl8168`, `blackbox`, journal série RAM) ; télémétrie UDP 2223 |
| Écriture de la clé USB | `tools/install/installe_ssd.py` (identité exacte + phrase tapée) |

L'orchestrateur `tools/lab/bplab.py` ne fait que les enchaîner. Bibliothèque standard Python seulement.

## Garde-fous

- Une image LAB n'est **jamais** une release : `manifest-ab.json` porte `"profil": "lab"`, que `verifie_artefacts_release.py` refuse ; la signature LAB est `developpement=true` ; `verifie-cle-dev.py` interdit `cle-lab`, `BOUCHAUD_CLE_LAB` et `BO_PROFIL` dans les chemins de publication.
- `BOUCHAUD_CLE_LAB` sans la feature fait échouer la construction ; `cle-lab` et `banc-cle-dev` sont exclusives ; le profil production refuse toute variable LAB posée.
- Secrets hors dépôt : `~/.config/bouchaud-lab/` (0700, fichiers 0600) : clé privée Ed25519, jeton BRDP, GUID de la clé USB. `bplab` refuse un secret lisible par d'autres et n'en affiche aucun. L'image LAB contient le jeton BRDP en clair : **elle ne se distribue pas**.
- Anti-retour intact : chaque candidat a une séquence neuve (horloge, strictement croissante). « Revenir au dernier sain » après un candidat confirmé mais disqualifié = republier son commit **sous une séquence neuve** (`bplab retablir`), jamais redescendre.
- Qualification : `QUALIFIE_PHYSIQUE` seulement si **tous** les contrôles sont `PASS`. Un contrôle sans donnée est `NOT_RUN` et donne `INCOMPLET`. Contrôles : SHA démarré = candidat, santé des services critiques confirmée, auditeur noyau sain, aucune mort de service, RTL8168 au second tour d'anneau, relevé mémoire, journal série sans panique, même démarrage et horloge qui avance après `stabilite_s`.

## Cycle d’un candidat avec les outils de #398

```text
bplab deployer <commit>
  ├ vérifie la joignabilité BRDP avant toute construction ou publication
  ├ arbre de construction du labo (worktree détaché, cache cargo conservé) → image lab, séquence N
  ├ fabrique_release --canal lab --cle-lab → releases/N → canal/lab (lien atomique)
  ├ BRDP update status (boot_id avant) → BRDP ota verifier
  │     Trigkey : bo-ota lit canal/lab, télécharge, updated installe le slot inactif, redémarre
  ├ attente côté hôte : nouveau boot_id → health_confirmed
  │     silence > gel_s : alimentation cycle (prise pilotée) ; 3 cycles max = 3 essais du chargeur
  ├ verdict de bascule : CANDIDAT_SAIN | SANS_SANTE | ROLLBACK | RECOVERY | NON_INSTALLE | INJOIGNABLE
  └ qualification matérielle (t0, t0 + stabilite_s) → QUALIFIE_PHYSIQUE → etat.json:dernier_sain
        sinon : remettre le miroir sur la release du dernier sain
        rétablissement du contenu après bascule confirmée : séquence neuve
```

Tout se passe dans le processus hôte. `bplab file ajoute <commit>` dépose une demande et rend la main ; `bplab travailleur` (lancé une fois, en arrière-plan) les traite une par une. `bplab etat` donne le résumé en une lecture. **Personne n'attend activement.**

## Mise en route

```bash
python3 tools/lab/bplab.py init          # clés, jeton, GUID, ~/.config/bouchaud-lab/lab.json
$EDITOR ~/.config/bouchaud-lab/lab.json  # source_ota (gravée dans l'image), cible, alimentation
python3 tools/lab/bplab.py image <commit>   # ~/.local/share/bouchaud-lab/constructions/image-s…/disque-ab.img
nohup python3 tools/lab/bplab.py servir      > ~/.local/share/bouchaud-lab/journal/servir.log 2>&1 &
nohup python3 tools/lab/bplab.py travailleur > ~/.local/share/bouchaud-lab/journal/travailleur.log 2>&1 &
```

`lab.json` :

| Clé | Rôle |
|---|---|
| `source_ota` | liste d'URL `http://…/lab` **gravées dans l'image** ; l'agent essaie chacune |
| `ecoute` | adresse et port du miroir (`0.0.0.0`, 8765) |
| `cible` | adresse BRDP du Trigkey (bail DHCP ou adresse LAB `169.254.x.y`) |
| `alimentation` | `{"type":"manuel"}`, ou `{"type":"commande","couper":[argv],"allumer":[argv]}` (prise pilotée sur le LAN) |
| `delais` | `installation_s`, `sante_s`, `gel_s`, `stabilite_s`, `brdp_s` |

## Réseau autonome (sans ICS) — BOUCHAUD_LAB_RESEAU_AUTONOME_V1

But : le Trigkey branché sur le réseau domestique (box ou switch), le PC en
Wi-Fi ou en Ethernet, sans partage ICS ni adresse figée. Le câble direct et
le lien local 169.254/16 restent le mode de secours.

| Brique | Avant | Après |
|---|---|---|
| DHCP | bail « terminal » : jamais renouvelé | durée (option 51), renouvellement à T1, réacquisition à expiration et au retour du lien |
| BRDP | écoute sur 169.254/16 seulement | aussi sur l'adresse du bail (port 2222 seul) ; même HMAC par connexion |
| Identité | adresse dérivée de la MAC | identité stable (MAC) + preuve HMAC du jeton : annonce et commande `lab prouve` |
| Découverte | adresse figée dans lab.json | annonce UDP 2223 en diffusion toutes les 15 s et à chaque changement de bail, signée HMAC (aucun secret) ; le collecteur la vérifie et tient `cible.json` |
| Télémétrie | diffusion en clair vers 169.254.255.255 | annonce seule en diffusion ; événements en unicast vers le dernier client authentifié quand un bail existe (diffusion lien local en mode câble direct) |
| Miroir OTA | sources gravées à la compilation | source de laboratoire poussée par BRDP authentifié (`ota source URL`, réseau privé seulement) ; signatures, anti-retour et A/B inchangés |
| Diagnostic | silence = « gel » | cible introuvable / adresse changée / sans bail / lien coupé / BRDP muet / miroir muet / redémarrage / gel confirmé |

Une annonce n'est jamais une authentification : BRDP authentifie chaque
connexion (nonce + HMAC), et l'hôte exige la preuve d'identité du Trigkey
avant toute opération sensible.

### Mise en service sur le réseau domestique

1. Image LAB contenant ce lot (annonce, `lab prouve`, `ota source`) installée
   sur le slot actif, **avant** de déplacer le câble (en câble direct : le
   lien local suffit pour déployer).
2. Sur le PC : `bplab telemetrie` (collecteur) et `bplab servir` (miroir)
   tournent ; `lab.json` a `"cible": "auto"` (une adresse écrite reste un
   forçage de dépannage). WSL en `networkingMode=mirrored`, règles Hyper-V
   entrantes TCP 8765 et UDP 2223 sur le profil du réseau domestique ; le
   pare-feu Windows reste actif, la box n'a aucune redirection de port.
3. Câble du Trigkey dans la box (ou un switch du même LAN). En moins d'une
   minute : bail DHCP, annonce vérifiée (`CIBLE_VUE` au journal du
   collecteur), `bplab cible` rend l'adresse du bail.
4. `bplab etat` donne l'état réseau classé ; `bplab deployer` pousse l'URL du
   miroir vue depuis la route courante (Wi-Fi ou Ethernet) avant `ota verifier`.

États de `bplab etat` (champ `reseau.etat`) — aucun n'est « gel » par défaut :

| État | Sens |
|---|---|
| `JOIGNABLE` | BRDP authentifié, identité prouvée |
| `PC_SANS_RESEAU` | le PC n'a pas de route vers la cible |
| `COLLECTEUR_ARRETE` | `bplab telemetrie` ne tourne pas : rien ne permet de trancher |
| `JAMAIS_ANNONCE` | aucune annonce reçue (Trigkey éteint, ailleurs, image antérieure) |
| `ANNONCE_RECENTE_BRDP_MUET` | le noyau annonce (vivant), BRDP ne répond pas — **pas un gel** ; `attend_bascule` ne coupe pas l'alimentation |
| `BRDP_OCCUPE` | BRDP ne sert **qu'une session à la fois** et un processus de ce PC la tient (`detenteurs` : PID et commande) ; toute autre connexion reçoit un refus TCP, comme si le service était absent. Fermer ce processus suffit, sans redéploiement. Pour suivre la console série en continu, utiliser `bplab direct` (port 2224), qui laisse BRDP libre |
| `AUTH_REFUSEE` | jeton différent |
| `IDENTITE_NON_PROUVEE` | une machine répond à l'adresse sans prouver l'identité (usurpation ou image antérieure hors câble direct) |
| `ANNONCES_TUES` | plus d'annonce depuis plus de 60 s, collecteur actif : arrêt, redémarrage ou gel |

Répétition QEMU des 13 scénarios réseau (LAN de la box simulé par un pont, PC
sans lien local avec une interface Wi-Fi et une Ethernet, baux courts, perte de
lien, changement d'adresses, usurpation, gel simulé) :

```bash
BOUCHAUD_DEBUG_TOKEN=bouchaud-qemu-lab-test tools/ci/build_kernel.sh
tools/lab/repetition_reseau.py target/x86_64-bouchaud_os/debug/bootimage-bouchaud-os.bin bouchaud-qemu-lab-test [TRAVAIL]
```

Verdict `LAB_RESEAU_QEMU_OK` et `TRAVAIL/rapport.json` (PASS/ECHEC/NOT_RUN par scénario).

## Répétition QEMU (avant tout passage sur le Trigkey)

```bash
tools/lab/repetition_qemu.sh ~/.local/share/bouchaud-lab/constructions/image-s<N>-<sha> <commit-candidat>
```

L'image LAB initiale démarre comme clé `usb-storage` sous OVMF, avec KVM si disponible. Elle tourne avec un NVMe témoin et le LAN 192.168.1.0/24 reproduit : l'adresse du miroir gravée dans l'image est redirigée vers `bplab servir`. Puis `bplab deployer` joue le cycle complet. Résultat : `LAB_REPETITION_QEMU_OK` si la bascule est `CANDIDAT_SAIN`, le SHA démarré est celui du candidat, la santé est confirmée, le journal est sans panique, le démarrage reste stable et le NVMe témoin est identique octet pour octet. Niveau QEMU : la qualification matérielle (RTL8168) n'y a pas de sens.

## Récupération après un gel complet

Le chargeur ne revient au slot sain qu'**au démarrage suivant**. Un noyau figé ne redémarre pas seul, et aucun chien de garde matériel n'est armé aujourd'hui. Le mécanisme est donc externe : une prise pilotable sur le LAN, commandée par `bplab alimentation cycle` ; le BIOS doit être réglé sur « restore on AC power loss = Power On ». Sans prise configurée, `bplab` s'arrête sur `GEL_INTERVENTION_REQUISE`. Le chien de garde du FCH AMD (SP5100 TCO) est la piste interne suivante : non implémenté.

## Journal physique

- **2026-12-01, premier démarrage de l'image LAB.** L'écran reste figé sur le fond du préchargeur. Image de diagnostic (`bplab image --diag`) : le chargeur s'arrête sur `TRACE: exiting boot services`.
  - **Avec** la page de passage, que META soit écrite ou non : gel. **Sans** elle : démarrage jusqu'au bureau.
  - Cause : le type mémoire de chargeur d'OS `0x8000B0AB`. Corrigé par `BOUCHAUD_PASSAGE_TYPE_STANDARD_V1` (voir `UPDATE_RECOVERY.md`).
  - La répétition QEMU a ensuite attrapé avant tout flash une panique du préchargeur : `MemoryType::custom()` refuse les types standard. Corrigé dans `63b635b9`.
  - Retirer les ouvertures exclusives du préchargeur (`9e8b2a68`) ne suffisait pas. Ce changement reste en place, car il est sans effet de bord.
- **Même démarrage, sans passage.** La télémétrie reproduit le défaut connu du premier tour d'anneau RTL8168 : réception bloquée à 64 trames de 12 à environ 20 s, puis reprise de degré 3. Le bail DHCP a été obtenu (`192.168.137.211`), puisque l'agent OTA a interrogé le miroir. L'émission s'arrête ensuite entre 32 et 37 s.

## Limites observées lors du premier bring-up (1er décembre)

- **Bloqueur initial de `QUALIFIE_PHYSIQUE` : la boîte noire n'est pas persistée sur une clé A/B.** Le disque A/B n'a pas de partition `BOUCHAUD-BLACKBOX`. Lui en ajouter une ne suffirait pas : quand la boîte noire prend une clé, le pilote lui cède le volume (`BOUCHAUD_USB_STOCKAGE_CEDE`), et META ou STATE deviendraient inaccessibles. Une seconde clé, elle, est refusée en écriture par `cle-usb-test`. L'auditeur noyau rend donc `AUDIT_BLACKBOX_PERSISTENCE_STALL`, et le contrôle `auditeur_noyau_sain` échoue, à raison. Ce constat est daté du premier bring-up. Les campagnes suivantes ont satisfait le contrôle de l’auditeur. Voir le [registre des campagnes](TRIGKEY_CAMPAIGN.md).

- Image antérieure à `BOUCHAUD_LAB_RESEAU_AUTONOME_V1` : BRDP n'écoute que sur l'adresse LAB (`169.254.x.y`), sans annonce ni `lab prouve` ; elle reste pilotable en câble direct (`cible_secours`), pas sur le réseau domestique.
- La source OTA poussée vit en RAM : un redémarrage l'oublie, `bplab deployer` la repousse.
- WSL2 en NAT : le Trigkey ne joint pas le miroir et la télémétrie (diffusion) n'arrive pas. Il faut le mode réseau `mirrored` de WSL, ou un relais de port Windows.
- Une vérification OTA refusée (signature, plancher, réseau) n'est visible qu'au bout de `installation_s` (`NON_INSTALLE`) ; la raison est dans le journal série capturé.
- Images sans Navigateur tant que l'artefact natif CI n'est pas fourni (`livrable=non`, sans effet pour le labo).

## Bureau en direct

`bplab.py direct` ouvre le bureau du Trigkey en direct sur `http://127.0.0.1:8770/` : image, console série, et souris et clavier après « Prendre la main ». Le noyau pousse sur le port TCP 2224 les seules tuiles de 64 pixels qui changent (`src/net/diag_distant/vue.rs`), après la même preuve que BRDP (nonce et HMAC). Un client à la fois ; la souris réelle garde la priorité 10 s. Tant que ce relais tourne, `clic`, `touche`, `texte` et `ecran` passent par lui. Comme BRDP, le flux est authentifié mais non chiffré : réseau local de confiance uniquement. La commande `texte` exige `--fenetre TITRE` et refuse de taper ailleurs ; `ecran` rend le titre actif et le commit de l'image qui tourne. Banc : `tools/lab/repetition_direct.py`.

### Suivre et agir en texte

Pour un agent, ou un terminal : le relais lit en continu le texte du flux et rend ce que chaque geste a changé. Rien n'est enregistré.

```sh
tools/lab/bplab.py voir                # ce qui est affiché, avec positions
tools/lab/bplab.py voir --suivre       # puis chaque changement, en continu
tools/lab/bplab.py agit 'clic:Terminal' 'texte:cargo check' touche:entree --attend 'Finished|error' --delai 600
```

Gestes : `clic:`, `double:`, `droit:` (position `X,Y` ou libellé visible), `molette:X,Y,CRANS`, `glisse:X1,Y1,X2,Y2`, `touche:ctrl+s`, `texte:`, `pause:S`, `fenetre:TITRE` (la suite est abandonnée si cette fenêtre ne reçoit pas le clavier). Un libellé absent ou présent plusieurs fois est refusé.

La lecture demande `tesseract-ocr` et `tesseract-ocr-fra` (ou `BOUCHAUD_TESSERACT`). Elle ne voit pas les icônes et confond parfois deux caractères : vérifier un résultat important par la console série ou par un fichier. `ecran` reste réservé aux preuves de qualification.

## Se servir de la machine comme une personne

`python3 tools/lab/humain.py [repos vite cercles secoue dock lanceur fenetre]` navigue et surveille en même temps. La machine joue elle-même les gestes (ordre `geste`, jusqu'à mille rapports par seconde, départ et arrivée adoucis, trajet arqué) ; pendant ce temps l'outil lit la console et l'indice de fluidité ressentie (ordre `ressenti`).

L'indice (`src/gui/ressenti.rs`, lignes `[RESSENTI]` du journal) note chaque demi-seconde de 0 à 100. Il retient le pire de deux défauts : le temps où ce qui devait bouger est resté immobile, et l'âge du mouvement de souris que l'image montre enfin. Il ne voit pas le contenu des applications, ni ce qui se passe entre la fin de la trame et l'allumage de l'écran (une période au plus).
