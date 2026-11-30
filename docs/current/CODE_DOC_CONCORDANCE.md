# Concordance code ↔ documentation — 30 novembre 2026

Référence auditée : [`11c5b17ebc2d1e9ee0cf3d1851452e938bb2ea6f`](https://github.com/bcharthur/bouchaud-os/tree/11c5b17ebc2d1e9ee0cf3d1851452e938bb2ea6f). Le delta depuis `95ab0678` est exclusivement documentaire (24 fichiers avant cette correction). Les 15 PR ouvertes n'ont pas été fusionnées. Le présent relevé est STATIC, pas un nouveau banc runtime.

| Domaine | Code intégré / constat | Candidat ou limite |
|---|---|---|
| ABI | 1.7 noyau + SDK ; appels 1.4 à 1.7 recensés | Contrats binaires et preuves par appel à vérifier |
| CPU | deux bandes, files CPU, vol, réinsertion des tâches Ready | endurance et courses restantes non closes |
| Memory | rétention de frame exacte, COW puis TLB puis restitution | preuve globale fork et #379 tables vides à consolider |
| GPU | VIRGL intégré et activé sous conditions ; Venus expérimental | #391 non fusionnée ; pas de GPU AMD physique qualifié |
| Storage | transaction A/B ; deux résultats de barrière ignorés | #390 les contrôle ; Ladybird reste non qualifié |
| Console | 64 Kio, fil de drainage, repli | #389 512 Kio ; C22 non qualifié |
| Sécurité | profils, intersection des capacités, NNP monotone | pas de preuve exhaustive ; clé production et anti-rollback non livrés |
| CI | 27 YAML, quatre checks effectivement requis | #386 FULL non qualifié ; divergence ruleset à résoudre séparément |

## Où lire le code et les contrats

- [ABI](NATIVE_ABI.md), [noyau](KERNEL_RUNTIME.md), [sécurité](SECURITY_MODEL.md), [GPU](GRAPHICS_AUDIO_INPUT.md), [stockage](NETWORK_STORAGE.md), [console](OBSERVABILITY_RELIABILITY.md), [CI](CI_AND_PROOFS.md).
- [Relevé Fabric](FABRIC_STATUS.md), [registre des PR](PR_EVIDENCE_REGISTER.md), [issue #392](https://github.com/bcharthur/bouchaud-os/issues/392).
- Sources d'état : [CI Fast](https://github.com/bcharthur/bouchaud-os/actions/runs/46480930668), [Non-regression Gate](https://github.com/bcharthur/bouchaud-os/actions/runs/46480930557), [PR #394](https://github.com/bcharthur/bouchaud-os/pull/394). Aucun nouveau test effectué par cet audit.

## Limites de l'audit

Inventaire Git : 752 fichiers Rust et 454 fichiers sous docs/ avant la présente correction. Lecture ciblée des fonctions citées, pas revue exhaustive des implémentations, de tous les liens ni des preuves anciennes. Le réseau, les pilotes physiques, les contrats binaires détaillés, les appels de compatibilité Linux et le SDK complet restent à auditer. Le JSON conserve ses champs historiques pour éviter une rupture des consommateurs ; `current_observation` est distinct. Toute modification du classificateur CI ou des protections constitue un chantier séparé. Aucun résultat expérimental n'est promu sur main.
