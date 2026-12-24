# CI et preuves

État au 24 décembre 2026. Ce document remplace `CI_CD_FABRIC.md` et les inventaires de novembre (lisibles dans Git avant `318a98e2`).

## Trois niveaux

| Niveau | Quand | Ce qui tourne |
|---|---|---|
| **A** développement | chaque push, toute branche | `ci.yml` : compilation, gardes, tests hôte, politique de CI |
| **B** avant fusion | chaque PR vers `main`, puis `main` après fusion | `integration.yml`, `reliability-v3.yml`, `non-regression.yml`, et `bouchaud-ci.yml` ou `ladybird-native-browser.yml` selon les chemins modifiés |
| **C** qualification | nuit, semaine, avant publication | `nightly.yml`, `endurance.yml`, `ladybird-sync.yml`, campagne FULL, puis `release*.yml` et `p13-*.yml` à la main |

Quatre contrôles sont requis sur `main` : `fast-gate`, `integration-gate`, `reliability-gate`, `non-regression-gate`. `tools/ci/check_pipeline_policy.py` vérifie qu'un arbre n'est testé qu'une fois par niveau.

## Ce qui bloque quoi

| | PR | Publication |
|---|---|---|
| Quatre contrôles requis | oui | oui, sur le SHA exact |
| `Unix & Filesystem Reliability` | selon les chemins | oui |
| Nuit complète (`Nightly Full`) | non | oui |
| Campagne FULL, preuves locales SMP2 et SMP8 comprises | non | oui |
| Suites « diagnostic » de Ladybird (double surface, virtio, e2e, comparaison de performance) | non, elles tournent sur `main` | non |

Jusqu'au 24 décembre, `integration-gate` exigeait la campagne FULL sur chaque tête de PR : 2 h 20, lancée à la main. Le contrôle est resté rouge sur les 29 dernières PR alors que leurs suites passaient, et un rouge permanent ne signale plus rien. L'exigence est maintenant dans `tools/release/garde_release.py`, qui refuse de publier sans elle. Aucun seuil ni aucune suite n'a changé.

## Lancer la campagne FULL

Sur la tête de `main` à publier :

```bash
sha=$(git rev-parse origin/main)
git push origin "$sha:refs/tags/ci-fabric/FULL/$sha/main"
```

Elle réunit CI Fast, non-régression, Integration, Reliability V3, navigateur strict, nuit, endurance et Windows, et exige les preuves locales `bouchaud-local/reveils-smp2-kvm` et `bouchaud-local/reveils-smp8-kvm` (`tools/ci/reliability/preuve_reveils_locale.py`). Les contrats sont dans `tools/ci/fabric_contracts.json`. Le profil CERTIFICATION ajoute P13 sur runners dédiés.

## Lire un résultat

| Environnement | Ce qu'il permet d'affirmer |
|---|---|
| HOST | la logique pure, sur la machine de construction |
| TCG | le démarrage et le comportement, en émulation |
| KVM | l'invité accéléré ; le temps volé par l'hôte compte |
| WHPX | QEMU accéléré sous Windows |
| PHYSICAL | la machine réelle, au SHA et à l'image nommés |

- Un verdict vaut pour un SHA et un niveau. `skipped`, `cancelled`, `NON_QUALIFIANT` ou une preuve absente ne valent pas PASS.
- Un `QUALIFIE_ECHEC` mesuré reste un échec, même après un rejeu vert.
- Un runner hébergé SMP8 sous TCG prouve la stabilité, pas la précision des réveils : celle-ci se prouve sous KVM local. `regime_hote` dans `preuve.json` décrit l'hôte, il n'entre dans aucun verdict.
- Jamais `P13_STRICT=0`, jamais un runner KVM4 présenté comme du SMP8.
- Un rouge intermittent est classé dans [KNOWN_LIMITATIONS.md](KNOWN_LIMITATIONS.md), avec sa signature, tant que sa cause n'est pas prouvée.

## Navigateur

Le navigateur n'est reconstruit que si sa recette change (`tools/ci/ladybird_empreinte.py`) ; sinon l'artefact de même empreinte est réutilisé. Détail : [production de l'artefact](../CI_LADYBIRD_PRODUCTION.md), [paliers](../CI_PALIERS.md).

## Ajouter un workflow

D'abord chercher à compléter un workflow existant. Un essai ponctuel se joue avec `workflow_dispatch` ou en local. GitHub garde dans la barre latérale tout workflow qui a encore des exécutions, même quand son fichier n'existe plus : un essai terminé doit partir avec ses exécutions.
