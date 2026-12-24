# Travailler sur Bouchaud OS

## `main` est la production

`main` contient ce qui peut être installé sur la machine. On n'y pousse jamais directement : on y entre par une pull request dont les quatre contrôles obligatoires sont verts (`fast-gate`, `integration-gate`, `reliability-gate`, `non-regression-gate`). La fusion dans `main` demande l'accord d'Arthur.

## Une branche par changement

| Préfixe | Pour |
|---|---|
| `features/` | une nouvelle fonction (`features/wifi-mot-de-passe`) |
| `fix/` | un défaut (`fix/souris-au-demarrage`) |
| `docs/` | la documentation seule |
| `chore/` | outillage, CI, ménage |
| `release/` | une livraison groupée exceptionnelle |

```bash
git fetch origin
git switch -c features/ma-fonction origin/main
# ... travail, tests ...
git push -u origin features/ma-fonction
gh pr create --base main
```

## Une pull request

- Elle vise `main`, jamais une autre branche de travail : pas de piles de PR.
- Elle est petite et se fusionne en quelques jours. Une PR abandonnée est fermée, avec une phrase qui dit pourquoi.
- Sa description dit ce qui change et ce qui a été vérifié, à quel niveau : hôte, émulateur ou machine réelle. Ce qui n'a pas été joué est écrit `NOT_RUN`.
- Une fois fusionnée, sa branche est supprimée.

## Avant de pousser

```bash
for g in tools/verifie-*.py; do python3 "$g" || break; done
tools/ci/build_kernel.sh
```

## Contrôles

Un contrôle rouge se lit, il ne se relance pas jusqu'au vert. Un rouge intermittent se classe dans `KNOWN_LIMITATIONS.md` avec sa signature. La campagne longue (nuit, endurance, preuves SMP2 et SMP8) bloque la publication, pas la PR : [CI et preuves](docs/current/CI_AND_PROOFS.md).

## Documentation

Un document par sujet, mis à jour dans la même PR que le code. L'état du projet est dans `docs/current/STATUS_CURRENT.md` ; ce qui manque, dans `docs/current/KNOWN_LIMITATIONS.md`.

## Ne jamais

- publier un secret (clés de signature, jeton de diagnostic, identifiants Wi-Fi) ;
- affaiblir un test ou une garde pour obtenir du vert ;
- écrire sur un disque physique sans accord explicite.
