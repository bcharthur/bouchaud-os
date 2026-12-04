# Gouvernance de main — état observé et audit

> Archive · configuration observée en novembre. Pour le périmètre du 4 décembre 2026, consulter la [référence courante](CI_AND_PROOFS.md).

> **Relevé 30/11/2026 :** Le script `tools/ci/configure-protection.sh` exige aussi `non-regression-gate`, absent de `tools/github/ruleset-main.json`. Ne pas importer le ruleset en supposant une équivalence. Vérifier la configuration effective avec un administrateur ; aucune modification de protection dans cette PR.


La PR de ce chantier apporte un **audit en lecture seule**, pas une
protection effective. Le connecteur de développement n'applique pas des
rulesets d'administration.

## État observé le 30/11

`branches/main` retourne `protected: true` et les quatre contextes `fast-gate`, `integration-gate`, `reliability-gate`, `non-regression-gate`. Ne pas importer le ruleset historique à trois checks : il faut une revue administrative séparée pour établir l’ensemble des règles. Aucune protection n’est modifiée par cet audit.

## Preuve indépendante

Lancer Actions → **Governance audit (manuel)** → Run workflow, sur `main`.
Le rapport `governance-report.json` indique le HEAD observé et l'état réel
de protection, ainsi que l'ancienneté de
`docs/current/status.json`. Un code de retour 2 signifie **NON QUALIFIÉ**,
même si des CI produit sont vertes.

`status.json` est un snapshot daté, pas une API de vérité en temps réel :
ne jamais modifier seulement `observed_main_head` pour fabriquer un vert.
Actualiser également les PR ouvertes, anomalies, preuves et verdicts.
L'audit est uniquement un contrôle ; il n'écrit aucune donnée distante.

Le rapport ne prétend pas vérifier l'intégralité des paramètres de ruleset :
la propriété GitHub `branches/main.protected` est le témoin minimal, à
compléter par l'examen humain du ruleset importé.
