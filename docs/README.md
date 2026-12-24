# Documentation de Bouchaud OS

Commencer par [docs/current](current/README.md) : état, limites, feuille de route, architecture, exploitation.

| Dossier | Contenu |
|---|---|
| [current/](current/README.md) | Références tenues à jour |
| [architecture/](architecture/) | Conception du noyau : mémoire, SMP, horloges |
| [ladybird/](ladybird/) | Portage du navigateur, jalon par jalon |
| [linux-compat/](linux-compat/) | ABI Linux : appels système, ELF, arborescence |
| [atlas/](atlas/README.md) | Architectures externes étudiées et leurs licences |
| [p13/](p13/), [preuves/](preuves/), [perf/](perf/), [evidence/](evidence/) | Mesures et preuves datées, échecs compris |
| [handoffs/](handoffs/) | Passations de décembre 2026 |

Un sujet, un document, mis à jour sur place. Les notes, lots et manifestes d'avant décembre 2026 ont été retirés de l'arbre le 24 décembre ; ils restent lisibles dans Git :

```bash
git log --diff-filter=D --name-only -- docs/historique docs/history
git show 318a98e2:docs/historique/README.md
```
