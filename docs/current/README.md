# Documentation courante de Bouchaud OS

**30 décembre 2026.** Commencer par la question posée.

| Question | Référence |
|---|---|
| Où va le projet, et que manque-t-il ? | [Vision](../VISION.md), [feuille de route](ROADMAP_CURRENT.md) |
| Qu'est-ce qui marche ou non ? | [État courant](STATUS_CURRENT.md), [limites](KNOWN_LIMITATIONS.md) |
| Sur quels PC ? | [Matériel](MATERIEL.md) |
| Comment fonctionne chaque couche ? | [Fonctionnement](FONCTIONNEMENT.md), [glossaire](GLOSSARY.md) |
| Comment construire et démarrer ? | [Construire](CONSTRUIRE.md), [parcours du code](ARCHITECTURE_CURRENT.md) |
| Comment écrire une application ? | [Écrire une application](ECRIRE_UNE_APPLICATION.md), [ABI native](NATIVE_ABI.md) |
| Qui a le droit de faire quoi, et contre quoi est-on protégé ? | [Sécurité, IA et quantique](SECURITY_MODEL.md) |
| Comment travaille-t-on, humain ou IA ? | [Méthode](../../BOUCHAUD_AI_CONTEXT.md), [branches et pull requests](../../CONTRIBUTING.md) |

## Par sujet

- **Noyau** : [exécution](KERNEL_RUNTIME.md), [CPU](CPU_FABRIC.md), [chantiers et invariants](FABRIC_STATUS.md), [conception détaillée](../architecture/).
- **Mises à jour** : [conception et reprise](UPDATE_RECOVERY.md), [installer et mettre à jour le Trigkey](TRIGKEY_INSTALL_UPDATE.md).
- **Bureau** : [design system](ATELIER_DESIGN_SYSTEM.md), [réglages](REGLAGES.md), [visuels repris](PORTAGE_VISUELS.md), [ce qui reste dans le noyau](INVENTAIRE_GUI_NOYAU.md) et [comment l'en sortir](FENETRES_RING3_PLAN.md), [banc de réactivité](BANC_ATELIER.md).
- **Graphique** : [vue d'ensemble](GRAPHICS_AUDIO_INPUT.md), [pilote AMD 3D](PILOTE_AMD_3D.md), [compositeur](P10_GPU_COMPOSITEUR.md), [GPU en anneau 3](P10_GPU_RING3.md), [accélération](P10_PLUS_ROADMAP.md).
- **Navigateur** : [Nautile](BOUCHAUD_NAVIGATEUR.md), [parcours de bout en bout](E2E_LADYBIRD.md), [performances](PERF_LADYBIRD.md), [l'essayer sur un PC](../ladybird/TESTER_LOCALEMENT.md).
- **Réseau et stockage** : [vue d'ensemble](NETWORK_STORAGE.md), [données gardées](STOCKAGE_S1.md), [Wi‑Fi et Bluetooth](WIFI_BT_QUALIFICATION.md).
- **Mesures et fiabilité** : [observabilité](OBSERVABILITY_RELIABILITY.md), [métriques système](SYSTEM_METRICS.md), [non-régression](NON_REGRESSION.md), [CI et preuves](CI_AND_PROOFS.md), [hôtes KVM de qualification](qualification-kvm.md), [ce qu'exigera une version stable](BOUCHAUD_STABLE_BASELINE.md).
- **Trigkey** : [la machine](TRIGKEY_REFERENCE.md), [laboratoire à distance](PHYSICAL_LAB.md), [campagnes](TRIGKEY_CAMPAIGN.md), [liste avant essai](RELEASE_TRIGKEY_CHECKLIST.md), [clé USB d'essai](TRIGKEY_CLE_USB_TEST.md), [première utilisation](TRIGKEY_PREMIERE_UTILISATION.md), [y développer](AUTO_DEVELOPPEMENT.md).
- **Licences** : [dépendances](DEPENDENCIES_AND_LICENSES.md).

Niveaux de preuve distincts : HOST, TCG, KVM, WHPX, PHYSICAL. Un workflow vert ne transforme pas un niveau en un autre. `status.json` consigne le dernier `main` observé.
