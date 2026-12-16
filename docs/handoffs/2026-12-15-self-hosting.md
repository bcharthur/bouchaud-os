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
