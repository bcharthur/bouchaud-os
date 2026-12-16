# Self-hosting sur le Trigkey · 15 décembre 2026

Branche `features/self-hosting-physique`. Usage, état et limites : [AUTO_DEVELOPPEMENT.md](../current/AUTO_DEVELOPPEMENT.md). Suite de la [passation du 13 décembre](2026-12-13-rustrover.md).

## Fait dans cette campagne

| Commit | Changement | Niveau |
|---|---|---|
| `f58ab4f8` | Bureau en direct (`bplab.py direct`), TCP 2224 | PHYSICAL |
| `3395ad6e` | Presse-papiers partagé, molette, Alt, accents, F1 à F12 dans l'IDE | HOST |
| `ddbf3353` | Page de connexion dans un onglet du navigateur | compilé ; démarrage PHYSICAL |
| `d1a06768` | Volumes lus à la demande, terminfo | PHYSICAL |
| `18a2e346` | Les applications enregistrent avant une fermeture ou un redémarrage | PHYSICAL (`bd69cd05`) |
| `e6475b42` | Gardes réalignées sur les corps partagés du #PF et du #UD, sans règle retirée | HOST |
| `39ac2874` | `/proc/<pid>/cmdline`, `exe`, `cwd` | PHYSICAL ; `run_vfs.sh` TCG |
| `9e503a66` | Suivre et piloter le direct en texte (`bplab.py voir`, `agit`) | PHYSICAL |
| `bd69cd05` | Copie livrée en retard par Java acceptée sur geste de l'utilisateur | PHYSICAL |

## Ce qui a trompé

- RustRover perdait le projet ouvert et sa confiance à chaque redémarrage, alors que le dépôt et les connexions survivaient : il n'écrit ses réglages qu'en se fermant, et le système le tuait.
- L'arbre du projet restait sur « loading… » : la JVM ne trouvait pas son propre exécutable dans `/proc`, et l'échec remontait par JCEF jusqu'à l'arbre.

## Reste à faire

1. Cycle sans PC : construction et signature en CI, puis OTA depuis GitHub. La clé LAB devrait devenir un secret d'environnement protégé : **décision d'Arthur**. Une image LAB contient le jeton BRDP et le numéro de série du NVMe ; ne jamais en publier une dans ce dépôt public.
2. Retour arrière démontré : `bplab.py deployer --banc-ab-panique`.
3. Intégrer le Ladybird qui annonce les onglets, puis rendre la session du navigateur persistante.
4. ~~`fsnotifier`~~ désactivé explicitement (glibc sur musl, pas d'`inotify`) ; à requalifier sur le Trigkey (plus d'avertissement attendu).
5. ~~Claude Code bloqué après Ctrl+C~~ : cause probable corrigée (groupes de processus), à requalifier sur le Trigkey.

## Candidat du soir (#431, base #430) : état et essai physique

Niveau atteint à `e26dc65` : compilé et HOST (`test_inotify` 9, `test_cache_jetable` 10, `test_atelier_format`, `test_relais_ota` 5, sondes `groupes-probe` et `inotify-probe` sur Linux hôte). TCG/KVM : sondes jouées par `Integration` (étape « Groupes de processus… »), verdict à lire sur le SHA exact. PHYSICAL : `NOT_RUN` pour tout. Preuve FULL : tag `ci-fabric/FULL/<sha>/claude/friendly-ramanujan-yj5rna` sur la tête finale uniquement (le Merge Gate la réclame ; voir [CI_CD_FABRIC.md](../current/CI_CD_FABRIC.md)).

Déploiement minimal (PC allumé, noyau seul, aucun volume à reconstruire) :

1. `git fetch && git switch --detach <sha>` ; arbre propre.
2. `python3 tools/lab/bplab.py file ajoute <sha>` puis lire `bplab etat` plus tard.

Qualification sur le Trigkey, dans cet ordre :

1. RustRover : plus d'avertissement fsnotifier.
2. `claude`, deux Ctrl+C : le terminal reste utilisable. Ctrl+C sur `sleep 100` : retour au prompt.
3. `atelier.sh noyau` deux fois autour d'un redémarrage : seconde compilation incrémentale ; relever la RAM.
4. `claude` et `gh auth status` encore connectés après redémarrage.

Retour arrière : `bplab.py deployer --banc-ab-panique`, ou `bplab retablir` (séquence neuve). Annulation fonctionnelle isolée : `git revert 7dee453` (groupes/PTY), `dcfaaff` (atelier), `b1729e6` (inotify).

Echecs CI traites sur #431 (causes racines, aucun seuil touche) :

| Job | Cause | Correction |
|---|---|---|
| `ladybird-artefact` build | util-linux 404 sur `mirrors.edge.kernel.org` (libmount) | overlay vcpkg, source `cdn.kernel.org`, SHA-512 inchange (`13d8d3f`) |
| `unix-fs` | `df` attendait 4096 inodes, le RAMFS en a 65 536 | lecture de `MAX_NODES` dans la source (`13d8d3f`) |
| sondes groupes et inotify (KVM) | marque prefixee par l'horodatage serie | prefixe retire avant analyse (`ddad554`) ; les deux sondes passent sous KVM |
| smoke « deux tampons », `perf apres-double` | `ddbf3353` (#430) ajoute le bit onglets : `capacites=0x3`, test fige sur `0x1` | on exige le bit 0 et `tampons=2` (`9f84ef8`) |
| `bureau ring 3` | `0dc48b1` (#430) deduisait le mode connexion de `BOUCHAUD_M9_URL` : console coupee et URL retiree pour tout navigateur lance avec une URL | marqueur explicite `BO_CONNEXION=1` (`f59de62`) |
| `robustesse` (crash d'un rendu) | `907ef72f` livre la faute au gestionnaire : `SIGSEGV_LIVRE`, plus de `PROCESS_FAULT` | le test reconnait les deux traces du meme pid (`f59de62`) |

Non fait : `fsnotifier` musl natif (volume signé à reconstruire sur le PC), coffre des identifiants (conception seule, décision d'Arthur), image avec `BO_OTA_SOURCE` incluant le relais `tools/lab/relais_ota_github.sh`, clé de signature OTA de production (décision d'Arthur).
