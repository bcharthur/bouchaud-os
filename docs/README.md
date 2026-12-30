# Documentation de Bouchaud OS

Commencer par la [vision](VISION.md) (où l'on va, ce qui manque) et par [docs/current](current/README.md) (état, limites, architecture, exploitation).

| Dossier | Contenu |
|---|---|
| [current/](current/README.md) | Références tenues à jour |
| [architecture/](architecture/) | Conception du noyau : mémoire, verrous, horloges |
| [ladybird/](ladybird/) | Portage du navigateur |
| [linux-compat/](linux-compat/) | ABI Linux : appels système, ELF, arborescence |
| [atlas/](atlas/README.md) | Architectures externes étudiées et leurs licences |
| [p13/](p13/), [preuves/](preuves/) | Mesures et preuves datées, échecs compris |
| [handoffs/](handoffs/) | Passations de décembre 2026 |

Un sujet, un document, mis à jour sur place. Les récits de jalons, passations closes et anciennes captures ont été retirés de l'arbre les 24 et 30 décembre 2026 ; ils restent lisibles dans Git :

```bash
git log --diff-filter=D --name-only -- docs
git show 318a98e2:docs/historique/README.md
```
