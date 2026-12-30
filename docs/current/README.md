# Documentation courante de Bouchaud OS

**24 décembre 2026.** Commencer par le document qui répond à la question posée.

| Question | Référence |
|---|---|
| Qu’est-ce qui marche ou non ? | [État courant](STATUS_CURRENT.md), [limites](KNOWN_LIMITATIONS.md), [feuille de route](ROADMAP_CURRENT.md) |
| Comment travaille-t-on, humain ou IA ? | [Méthode](../../BOUCHAUD_AI_CONTEXT.md), [branches et pull requests](../../CONTRIBUTING.md) |
| Sur quels PC ? | [Matériel](MATERIEL.md) |
| Comment fonctionne chaque couche (OSI, pilotes, services, entrées et sorties) ? | [Fonctionnement](FONCTIONNEMENT.md) |
| Comment démarrer et suivre le code ? | [Construire et démarrer](../../README.md#construire-et-démarrer), [architecture](ARCHITECTURE_CURRENT.md), [concordance](CODE_DOC_CONCORDANCE.md) |
| Qu’a-t-on réellement mesuré ? | [Performances](PERF_LADYBIRD.md), [campagnes Trigkey](TRIGKEY_CAMPAIGN.md), [CI et preuves](CI_AND_PROOFS.md) |
| Où reprendre le travail ? | [Fabric](FABRIC_STATUS.md), [limites](KNOWN_LIMITATIONS.md), [jalons](ROADMAP_CURRENT.md) |
| Comment retrouver une note ancienne ? | [Documentation](../README.md) |

## Références courantes

- **Architecture et ABI** : [ARCHITECTURE_CURRENT.md](ARCHITECTURE_CURRENT.md), [ARCHITECTURE_PRODUCT_TRUTH.md](ARCHITECTURE_PRODUCT_TRUTH.md), [NATIVE_ABI.md](NATIVE_ABI.md), [ECRIRE_UNE_APPLICATION.md](ECRIRE_UNE_APPLICATION.md), [KERNEL_RUNTIME.md](KERNEL_RUNTIME.md), [SECURITY_MODEL.md](SECURITY_MODEL.md).
- **Mises à jour** : [UPDATE_RECOVERY.md](UPDATE_RECOVERY.md), [TRIGKEY_INSTALL_UPDATE.md](TRIGKEY_INSTALL_UPDATE.md).
- **Réglages et BouchaudVisuels** : [REGLAGES.md](REGLAGES.md), [PORTAGE_VISUELS.md](PORTAGE_VISUELS.md), [WIFI_BT_QUALIFICATION.md](WIFI_BT_QUALIFICATION.md), [PHYSICAL_LAB.md](PHYSICAL_LAB.md).
- **Développer sur le Trigkey** : [AUTO_DEVELOPPEMENT.md](AUTO_DEVELOPPEMENT.md) (RustRover, Rust, Claude Code, atelier durable).
- **Atelier** : [ATELIER_DESIGN_SYSTEM.md](ATELIER_DESIGN_SYSTEM.md), [ATELIER_HANDOFF.md](ATELIER_HANDOFF.md), [ATELIER_AUDIT_ABC.md](ATELIER_AUDIT_ABC.md), [FENETRES_RING3_PLAN.md](FENETRES_RING3_PLAN.md).
- **Navigateur et graphique** :
  - [BOUCHAUD_NAVIGATEUR.md](BOUCHAUD_NAVIGATEUR.md), [E2E_LADYBIRD.md](E2E_LADYBIRD.md), [PERF_LADYBIRD.md](PERF_LADYBIRD.md) ;
  - [P10_GPU_COMPOSITEUR.md](P10_GPU_COMPOSITEUR.md), [P10_PLUS_ROADMAP.md](P10_PLUS_ROADMAP.md).
- **Trigkey et release** : [TRIGKEY_REFERENCE.md](TRIGKEY_REFERENCE.md), [TRIGKEY_CAMPAIGN.md](TRIGKEY_CAMPAIGN.md), [RELEASE_TRIGKEY_CHECKLIST.md](RELEASE_TRIGKEY_CHECKLIST.md), [TRIGKEY_CLE_USB_TEST.md](TRIGKEY_CLE_USB_TEST.md), [TRIGKEY_PREMIERE_UTILISATION.md](TRIGKEY_PREMIERE_UTILISATION.md).
- **Fiabilité, stockage, réseau** : [OBSERVABILITY_RELIABILITY.md](OBSERVABILITY_RELIABILITY.md), [NON_REGRESSION.md](NON_REGRESSION.md), [STOCKAGE_S1.md](STOCKAGE_S1.md), [NETWORK_STORAGE.md](NETWORK_STORAGE.md), [BOUCHAUD_STABLE_BASELINE.md](BOUCHAUD_STABLE_BASELINE.md), [P13_QUALIFICATION_TRUTH_GATE.md](P13_QUALIFICATION_TRUTH_GATE.md).

## Niveaux de preuve

Niveaux de preuve distincts : STATIC, HOST, TCG, KVM, WHPX, PHYSICAL. Un workflow vert ne transforme pas un niveau en un autre.

## Références par couche

- [Noyau](KERNEL_RUNTIME.md), [sécurité](SECURITY_MODEL.md), [graphisme](GRAPHICS_AUDIO_INPUT.md), [pilote AMD 3D (conception)](PILOTE_AMD_3D.md), [réseau et stockage](NETWORK_STORAGE.md), [fiabilité](OBSERVABILITY_RELIABILITY.md), [ABI](NATIVE_ABI.md).

## Concordance avec les sources

[CODE_DOC_CONCORDANCE.md](CODE_DOC_CONCORDANCE.md) : vérifications statiques ciblées, écarts corrigés, limites de preuve et points restant à auditer. `status.json` consigne le dernier main effectivement observé.
