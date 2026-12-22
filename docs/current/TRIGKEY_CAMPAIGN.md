# Campagnes physiques du Trigkey

**Dernière qualification physique archivée** : le 4 décembre à 00:24:02 UTC, `0d1be736` est sain en A après OTA (séquence 1796343442). Le précédent sain `cdb228a4` est en B (1796342286). Une prochaine installation écrirait ce dernier slot. Ce relevé provient des fichiers du PC de laboratoire. [Compte rendu de la comparaison](https://github.com/bcharthur/bouchaud-os/pull/406#issuecomment-7396883877)

Une lecture ultérieure de `veille.jsonl` sur le PC confirme le build `0d1be736a2dc`, le slot A et la santé à `2026-12-04T08:51:32+00:00`.

Le tableau transcrit tous les répertoires présents dans `~/.local/share/bouchaud-lab/runs/`. Les heures dans les identifiants sont celles du nom de répertoire. `rapport.json` décrit la bascule, `qualification.json` les contrôles effectivement joués. Un candidat peut démarrer sain, satisfaire les huit contrôles et échouer ensuite sur une page web, comme `bfc84cd4` (Wikipédia 0/3). Les lignes de qualification isolée concernent le SHA lu dans le rapport. Le prélèvement incomplet du 2 décembre ne fournit aucun verdict.

| Dossier de preuve local | SHA du candidat ou du contrôle | Bascule | Verdict du banc |
|---|---|---|---|
| `20261201-202734-qualif` | 63b635b92509 | — | ECHEC |
| `20261201-202958-d80184d7554d` | d80184d7554d | NON_INSTALLE | sans verdict |
| `20261202-094518-qualif` | inconnu | — | sans verdict |
| `20261202-095104-94198c7ac96e` | 94198c7ac96e | CANDIDAT_SAIN | ECHEC |
| `20261202-100015-c53f754a511a` | c53f754a511a | CANDIDAT_SAIN | QUALIFIE_PHYSIQUE |
| `20261202-142616-7d75c210a297` | 7d75c210a297 | CANDIDAT_SAIN | QUALIFIE_PHYSIQUE |
| `20261202-165848-c7643021d7d1` | c7643021d7d1 | ROLLBACK | REPRISE_DEMONTREE |
| `20261202-203613-2136ac1a6d82` | 2136ac1a6d82 | CANDIDAT_SAIN | QUALIFIE_PHYSIQUE |
| `20261202-212438-735ad759cdc7` | 735ad759cdc7 | GEL_INTERVENTION_REQUISE | sans verdict |
| `20261203-085734-qualif` | 735ad759cdc7 | — | QUALIFIE_PHYSIQUE |
| `20261203-101744-qualif` | 8f2e9c35c94a | — | QUALIFIE_PHYSIQUE |
| `20261203-102059-bbbaf6f3b510` | bbbaf6f3b510 | CANDIDAT_SAIN | ECHEC |
| `20261203-102603-8f2e9c35c94a` | 8f2e9c35c94a | CANDIDAT_SAIN | QUALIFIE_PHYSIQUE |
| `20261203-103234-bbbaf6f3b510` | bbbaf6f3b510 | CANDIDAT_SAIN | QUALIFIE_PHYSIQUE |
| `20261203-140601-8b67d10bebf8` | 8b67d10bebf8 | CANDIDAT_SAIN | QUALIFIE_PHYSIQUE |
| `20261203-145006-9789ea034132` | 9789ea034132 | CANDIDAT_SAIN | QUALIFIE_PHYSIQUE |
| `20261203-150249-49379a331563` | 49379a331563 | CANDIDAT_SAIN | QUALIFIE_PHYSIQUE |
| `20261203-151421-d4e2c2075a0c` | d4e2c2075a0c | CANDIDAT_SAIN | QUALIFIE_PHYSIQUE |
| `20261203-152357-e8d5ba600cf1` | e8d5ba600cf1 | CANDIDAT_SAIN | QUALIFIE_PHYSIQUE |
| `20261203-153359-cdb228a4ba70` | cdb228a4ba70 | CANDIDAT_SAIN | QUALIFIE_PHYSIQUE |
| `20261203-154319-cdb228a4ba70` | cdb228a4ba70 | CANDIDAT_SAIN | QUALIFIE_PHYSIQUE |
| `20261203-155722-097c4d73e794` | 097c4d73e794 | CANDIDAT_SAIN | QUALIFIE_PHYSIQUE |
| `20261203-161121-44e56d88b343` | 44e56d88b343 | CANDIDAT_SAIN | QUALIFIE_PHYSIQUE |
| `20261203-162602-f1be478b6845` | f1be478b6845 | CANDIDAT_SAIN | QUALIFIE_PHYSIQUE |
| `20261203-164020-9789ea034132` | 9789ea034132 | CANDIDAT_SAIN | QUALIFIE_PHYSIQUE |
| `20261203-165353-49379a331563` | 49379a331563 | CANDIDAT_SAIN | QUALIFIE_PHYSIQUE |
| `20261203-170754-e8d5ba600cf1` | e8d5ba600cf1 | CANDIDAT_SAIN | QUALIFIE_PHYSIQUE |
| `20261203-172254-8b67d10bebf8` | 8b67d10bebf8 | CANDIDAT_SAIN | QUALIFIE_PHYSIQUE |
| `20261203-173739-cdb228a4ba70` | cdb228a4ba70 | CANDIDAT_SAIN | QUALIFIE_PHYSIQUE |
| `20261203-205756-c7f67eaf6475` | c7f67eaf6475 | INJOIGNABLE_AVANT | sans verdict |
| `20261203-205913-49123198930d` | 49123198930d | INJOIGNABLE_AVANT | sans verdict |
| `20261204-002345-cdb228a4ba70` | cdb228a4ba70 | CANDIDAT_SAIN | QUALIFIE_PHYSIQUE |
| `20261204-003120-bfc84cd46bd1` | bfc84cd46bd1 | CANDIDAT_SAIN | QUALIFIE_PHYSIQUE |
| `20261204-005806-cdb228a4ba70` | cdb228a4ba70 | CANDIDAT_SAIN | QUALIFIE_PHYSIQUE |
| `20261204-011722-0d1be736a2dc` | 0d1be736a2dc | CANDIDAT_SAIN | QUALIFIE_PHYSIQUE |

Sur `0d1be736`, les huit contrôles portent sur le SHA démarré, la santé des services critiques, l’auditeur noyau, l’absence de mort de service, le second tour RX RTL8168, le relevé mémoire, le journal sans panique et la continuité du même boot. Le contrôle réseau comptait 429 paquets et 365 restitutions au second tour. Les deux prélèvements de stabilité sont espacés d’environ 123 s. Les contrôles d’endurance longue, de panne secteur et de navigation ont leurs propres protocoles.

## Avant les campagnes OTA de décembre

Le rapport du 13 septembre documente GOP 1920 × 1080, 16 CPU et timers actifs et deux contrôleurs xHCI. `f2398ef5` est sa base de consolidation ; l’archive de ce boot n’embarque ni SHA ni ELF exact. Les essais suivants ont produit des traces du navigateur, de ses services et de la remise de main SMP. Le 25 septembre, le compte rendu de BRDP V1.2 rapporte arrêt et lancement du navigateur, acquittement de redémarrage et retour du contrôle après reboot. Ces archives restent des preuves sur leurs sessions identifiées. [Bring-up du 13 septembre](../TRIGKEY_FLUIDITE_2026-09-13.md) · [Navigation](../ladybird/TRIGKEY_2026-09-13_NAVIGATION.md) · [Services](../ladybird/TRIGKEY_2026-09-14_SERVICES.md) · [Diagnostic SMP](../TRIGKEY_AUDIT_2026-09-15.md) · [Relevé BRDP](../history/STATUS_2026-10-07.md)

## Protocole complémentaire et provenance

Pour la dernière image, le dossier local `constructions/s1796343442-0d1be736a2dc/` contient `manifest-ab.json`, `disque-ab.img`, son fichier SHA-256, `kernel.elf` et `kernel-slot.elf`. Le manifeste de construction porte `proof_level=BUILD_ONLY`. C’est le rapport de démarrage et de santé, dans le dossier `runs/` correspondant, qui apporte la preuve physique. Pour les sources, la topologie et la construction du disque, voir le [laboratoire](PHYSICAL_LAB.md).

## 1. Identification de chaque image

`BOUCHAUD_HWPROBE_CPUID brand="…" family=… model=… stepping=… eax=…` puis le rapport `/diagnostics` (PCI, mémoire, GOP).
Référence mesurée et provenance : [CPUID du 5800H](TRIGKEY_REFERENCE.md).

Relever aussi : RAM utilisable, liste PCI (NVMe, RTL8168 `10ec:8168`, xHCI, HDA `class=04:03`, iGPU `class=03`), mode GOP courant.

## 2. Étapes et critères

| # | Étape | Preuve exigée (marqueur ou observation) | Échec si |
|---|---|---|---|
| 1 | Boot UEFI | `BOUCHAUD_BOOT_POINT` jusqu'au bureau | arrêt, reboot, triple fault |
| 2 | SMP | `SMP4_AP_STARTED count=15 expected=15`, `SMP_NG2_SCHEDULER` | < 15 AP |
| 3 | GOP | `BOUCHAUD_HWPROBE_DISPLAY current=WxH` = résolution écran | image corrompue |
| 4 | Clavier | `BOUCHAUD_USB_HID_FIL_LANCE` + saisie terminal | touche perdue/répétée |
| 5 | Souris | `[USB-HID-POINT]` + déplacement fluide | gel du pointeur |
| 6 | Hotplug USB | débrancher/rebrancher clavier : reprise sans reboot | périphérique perdu |
| 7–9 | Stockage du support USB autorisé | lecture, écriture et vidange sur la clé identifiée | toute écriture interne ou erreur de vidange |
| 10 | Reboot/persistance | le fichier de l'étape 8 relu identique après reboot | contenu absent/différent |
| 11 | RTL8168 | `BOUCHAUD_TRIGKEY_RTL8168_DETECTED`, `…_LINK_UP` | pas de lien câble branché |
| 12–14 | DHCP / DNS / TCP | bail obtenu, résolution d'un nom, connexion TCP | timeout |
| 15 | TLS | page HTTPS chargée (certificat validé) | erreur TLS |
| 16 | Desktop | bureau interactif 5 min sans gel | gel > 1 s |
| 17 | Navigateur | `BOUCHAUD_STAGE2_LADYBIRD_RUNTIME_OK`, fenêtre navigateur | crash au lancement |
| 18 | Example Domain | `https://example.com` rendu | page blanche |
| 19 | Wikipedia | page article rendue, images | blocage |
| 20–21 | Scroll / clic | défilement molette, lien suivi | saccade > 1 s, clic perdu |
| 22 | Multi-onglets | 5 onglets cross-site | crash |
| 23 | Process swaps | navigation cross-site (nouveau WebContent) | ancien process non libéré |
| 24 | Worker | page avec Web Worker | worker bloqué |
| 25 | Sandbox | `NNP_ABSENT` absent du journal ; profils de rendu confinés | rendu non confiné |
| 26 | Crash/recovery navigateur | tuer un WebContent : onglet récupéré, bureau vivant | bureau gelé, panique |
| 27 | Persistance navigateur | cache/historique relus après redémarrage du navigateur | perte |
| 28 | Reboot | redémarrage propre | blocage à l'extinction |
| 29 | Endurance | 60 min navigation + défilement, aucune panique | panique, gel, fuite mémoire croissante |
| 30 | Blackbox recovery | extraire la boîte noire de la clé et la symboliser avec `kernel.elf` | illisible / non symbolisable |

**Machine figée sans panique = FAIL.** Une étape non exécutée = `NOT_RUN`, jamais `PASS`.

## 2bis. A/B, rollback et recovery sur la machine (BOUCHAUD_LOADER_AB_V1)

Le constructeur de référence pour cette série est `tools/release/build_trigkey_ab_image.sh`. Le lot LAB contient les services de santé et de mise à jour. AB2, AB6 et AB8 ont chacun leurs propres critères. Le verdict général du laboratoire ne suffit pas à les cocher.

Image : un disque GPT A/B construit par `uefi-image-builder --disque-ab OUT shim.efi meta.img SLOT_A SLOT_B RECOVERY` (même chaîne que `tools/ci/run_ab_rollback.sh`), les ramdisks des slots contenant `serviced`, `healthd`, `updated`, `logd` **en plus** de l'archive Navigateur. Flash sur **clé USB** ; jamais le NVMe interne pour cette campagne.

| # | Étape | Preuve exigée | Échec si |
|---|---|---|---|
| AB1 | Boot A (image neuve : A actif, A et B Bons) | `BOUCHAUD_AB_BOOT slot=A raison=actif`, `SERVICED_HEALTH_COMMIT … already_good` | autre slot, pas de santé |
| AB2 | Candidat B qui panique (`banc-ab-panique`, META `b-candidat:3`) : couper le courant à chaque panique | 3 × `slot=B raison=candidat_essai_consomme`, puis `slot=A raison=rollback_candidat_epuise` | un 4e boot de B |
| AB3 | Candidat B sain | `result=committed`, puis `slot=B raison=actif` au boot suivant | B jamais confirmé |
| AB4 | Mise à jour par `updated` (slot inactif vide, manifeste dans le ramdisk actif) | `UPDATED_INSTALL_OK`, `UPDATED_REFUSALS_OK`, puis AB3 | refus manquant, B non bootable |
| AB5 | Touche **R** maintenue au boot | `BOUCHAUD_AB_RECOVERY_BOOT raison=demandee`, console `recovery>` à l'écran, `etat` lisible | bureau lancé |
| AB6 | `verifie A`, `verifie B`, `rollback` puis `rollback --confirme` | `conforme`, refus sans `--confirme`, `BOUCHAUD_RECOVERY_ROLLBACK_OK` | écriture sans confirmation |
| AB7 | META corrompu (deux copies) | `BOUCHAUD_RECOVERY_PRET raison=recovery_requise`, aucun slot booté | boot deviné |
| AB8 | Coupure secteur pendant AB4 (écriture du slot) | au boot suivant : A boote, B `vide` ou `candidat` cohérent, jamais un B à moitié écrit booté | B partiel booté |

Ces étapes ne sont **jamais** déclarées PASS sur la foi des preuves QEMU : `NOT_RUN` tant qu'elles n'ont pas été jouées sur la Trigkey avec le manifeste de l'image.

## 3. Rapport

Remplir `docs/current/TRIGKEY_CRITERIA_EXAMPLE.json` (copie datée) avec : `manifest.json` (copié), résultat par étape (`PASS/FAIL/NOT_RUN` + preuve), ligne CPUID, journaux/boîte noire en artefacts. Relier le rapport et le SHA dans le champ `last_physical` de [status.json](status.json).
