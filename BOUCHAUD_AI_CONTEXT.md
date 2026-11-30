# Bouchaud OS — contexte de reprise (humain ou IA)

Ce fichier n'est plus un état du projet : il renvoie aux sources de vérité.

1. `git fetch && git rev-parse HEAD origin/main`.
2. [`docs/current/README.md`](docs/current/README.md) : comprendre le projet en cinq minutes.
3. [`docs/current/status.json`](docs/current/status.json) : instantané daté (SHA de `main`, verdicts, PR ouvertes).
4. [`README.md`](README.md) : présentation, fonctionnalités par niveau de preuve, construction, tests.

**Hiérarchie de vérité** : le code du HEAD, puis les journaux et la CI du **même** HEAD, puis `docs/current/`, puis le reste. Une preuve vaut pour un SHA et un niveau (HOST, TCG, KVM, PHYSICAL), jamais au-delà.

L'ancienne version de ce fichier (octobre 2026, HEAD `3658af04`) est archivée dans [`docs/history/BOUCHAUD_AI_CONTEXT_2026-10.md`](docs/history/BOUCHAUD_AI_CONTEXT_2026-10.md).


## Reprise Fabric — 30 novembre 2026

Référence main observée : `95ab0678d7a60d419a2bc26f573b5fe1329e2742`.
Le fichier docs/current/status.json contient un relevé du 30 novembre et conserve les preuves du 11 novembre comme historiques. Les preuves historiques restent utiles pour leurs SHA respectifs.

Source de suivi : [issue #392](https://github.com/bcharthur/bouchaud-os/issues/392). Les premières tranches Memory/CPU ont été fusionnées via #383, #384 et #387 ; vérifier les travaux résiduels #379 et #385 (issue ou PR selon disponibilité). Aucun Fabric n'est déclaré intégralement terminé.

| PR | Branche | Tête observée | État |
|---|---|---|---|
| [#386](https://github.com/bcharthur/bouchaud-os/pull/386) | `codex/ci-cd-fabric` | `38d5cb104cbc53a82a116b7d531e0f80e2d4f049` | Brouillon |
| [#389](https://github.com/bcharthur/bouchaud-os/pull/389) | `codex/console-telemetrie-experimentale` | `348446ab61b341aafd35b5a239e9f16e0939d5d1` | Brouillon |
| [#390](https://github.com/bcharthur/bouchaud-os/pull/390) | `codex/storage-fabric` | `30b2a90633c7aa4511cfae8d806eff757574a3ab` | Brouillon |
| [#391](https://github.com/bcharthur/bouchaud-os/pull/391) | `codex/gpu-fabric` | `2cf134110c1046b9eda70a006fdbe342f913521d` | Brouillon |

### GPU #391

Lectures partielles : 155 072 640 → 22 270 080 octets sur 240 trames. 48 lectures Canvas : 3659,1 → 21,8 ms (TCG/Venus/Lavapipe). Recopies face-arrière : 554 465 280 → 2 457 600 octets sur le banc dédié. Aucun gain global de démarrage Vulkan face au CPU n'est établi.

- `3d55bf50d7b72465bede1ceade032b705dd4a3d9` : injection de refus SET_SCANOUT sur ressource inconnue avant rattachement du contexte, compatible QEMU 8.2. Run [46290525209](https://github.com/bcharthur/bouchaud-os/actions/runs/46290525209) : refus réel 4611, restitution, repli, reprise et pixels TCG/KVM. Ce n'est pas un refus natif de CTX_ATTACH_RESOURCE.
- `2cf134110c1046b9eda70a006fdbe342f913521d` : restitution de la revendication CPU du banc P13 lorsque le fil console migre avant validation. Cause historique plausible mais non démontrée. Conserver l'échec initial [46290525344](https://github.com/bcharthur/bouchaud-os/actions/runs/46290525344), vérifier [46313813632](https://github.com/bcharthur/bouchaud-os/actions/runs/46313813632) et les checks exacts. Vérifier séparément la provenance Vulkan et le smoke du noyau final.

### Console #389

Six jobs dédiés réussis [46267686812](https://github.com/bcharthur/bouchaud-os/actions/runs/46267686812). Temps CPU du fil de vidange TCG SMP4 : 747,71 → 507,07 ms ; aucun gain Ladybird démontré. C22 [46267691284](https://github.com/bcharthur/bouchaud-os/actions/runs/46267691284), job 141368879631 : faute utilisateur 0x1400000000, swaps incomplets, marqueur mémoire final absent. Comparer référence et candidat, identifier le mapping et son cycle de vie avant correction.

### Storage #390

Unix/FS [46270643791](https://github.com/bcharthur/bouchaud-os/actions/runs/46270643791) ; P95 NVMe séquentiel TCG SMP4 338,85 → 3,93 ms, permutation 403,58 → 3,65 ms ; fsync 12,599 → 9,309 ms sur le banc de 3 Mio + 1 octet. Sept scénarios ATA, restitution unique du CID tardif, 3071 autres lectures intactes.

Ladybird [46270648378](https://github.com/bcharthur/bouchaud-os/actions/runs/46270648378) : erreurs E/S et scénarios sans trame. Piste non confirmée : barrières de durabilité devenues obligatoires dans src/fs/persistance/io.rs et volume.rs. Identifier la première erreur, le volume réel, la capacité et le retour du pilote ; comparer main. Ne pas supprimer les barrières ni transformer un échec en succès. Aucun correctif ChatGPT publié sur cette branche.

### CI/CD #386

Profils FAST/FABRIC/FULL/CERTIFICATION, BIOS mutualisé, contrôle des artefacts. FULL [46270693642](https://github.com/bcharthur/bouchaud-os/actions/runs/46270693642) non qualifié ; anomalie NMI [46270675894](https://github.com/bcharthur/bouchaud-os/actions/runs/46270675894). Soak SMP4 [46267102282](https://github.com/bcharthur/bouchaud-os/actions/runs/46267102282) : fil noyau console TID 106, PID 10, slot 6, CPU 2, prêt hors file. Le compteur de rejet n'attribue pas la cause. Examiner pick_next, remet_si_perdue et signale_taches_orphelines ; étendre le témoin de rejet aux fils noyau sans affaiblir les assertions. Rejeu local réussi ne clôt pas l'incident historique.

### Ordre de reprise

1. Vérifier les têtes et preuves GitHub ; préserver les modifications locales non publiées.
2. Corriger Storage, Console et ordonnanceur avec reproduction, test négatif et qualification du SHA exact. Ne pas relancer en boucle.
3. Vérifier GPU, préparer l'intégration des quatre PR sans fusion automatique.
4. Mesurer les gains cumulés du produit, puis seulement envisager Network, IPC et Intelligence Fabric.
5. Objectifs produit non acquis : bureau 5 s, 60 FPS, P95 interactif 16,67 ms, endurance 72 h sur Trigkey Ryzen 7 5700U. Distinguer HOST, TCG, KVM, WHPX et PHYSICAL ; Venus/Lavapipe ne constitue pas une preuve GPU AMD native.

Les deux commits GPU sont les seules corrections ChatGPT publiées pendant cette consolidation ; les trois autres anomalies restent ouvertes. Aucun changement de seuil, protection ou fusion sans décision du mainteneur.


### Après fusion documentaire #388

Main observé : `f718decd56f2d2c04c6dbf7870709c242b39352e` ; diff documentaire seul depuis la référence fonctionnelle. Voir [relevé Fabric](docs/current/FABRIC_STATUS.md) pour l'inventaire des PR et les workflows vérifiés.

### Audit documentaire complémentaire

Le noyau expose l’ABI 1.7. Le [registre des PR](docs/current/PR_EVIDENCE_REGISTER.md) lie chaque candidat à ses documents exacts et à ses commits, sans recopier une branche sur main. Les procédures de protection divergent (trois gates dans le ruleset, quatre dans le script) ; décision administrateur nécessaire. Les preuves historiques et les candidats ne sont pas des qualifications du main.

## Reprise après #394 — contrôle code ↔ documentation

Référence observée : `11c5b17ebc2d1e9ee0cf3d1851452e938bb2ea6f` ; trois PR documentaires fusionnées, CI Fast et Non-regression Gate post-fusion réussies. Les 15 têtes ouvertes du registre restent inchangées au relevé. Lire [CODE_DOC_CONCORDANCE](docs/current/CODE_DOC_CONCORDANCE.md) avant les chantiers ; ne pas confondre présence du code, qualification historique et intégration du delta. Points importants : ABI 1.7 (projection SHM), orphelins récoltés sans adoption, VIRGL intégré, durabilité `/persist` non garantie si barrière non confirmée, #389 512 Kio non fusionnée. Revoir les éventuels travaux locaux Codex séparément ; ils ne sont pas attestés sur GitHub.
