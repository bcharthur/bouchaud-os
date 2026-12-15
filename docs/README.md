# Inventaire de la documentation

Au **4 décembre 2026**, l’arbre Git de `9549e5f1` contient **494 documents et pièces associées** selon le périmètre ci-dessous. La porte d’entrée technique est [docs/current](current/README.md). Pour reprendre un travail en cours, lire la [passation courte](../BOUCHAUD_AI_CONTEXT.md).

Le catalogue recense chaque fichier suivi sous `docs/` (y compris les données de mesure, captures, patchs et outils archivés), ainsi que les textes techniques, README, notices et licences ailleurs dans le dépôt. Les configurations, sources, pages du navigateur embarqué et fichiers de construction ne sont pas des guides. Le dépôt ne contient ni `AGENTS.md` ni `CONTRIBUTING.md`. Les consignes permanentes sont dans [CLAUDE.md](../CLAUDE.md).

Le classement porte sur l’usage du fichier à cette date. **Actuel et exact** indique une référence vérifiée pour son périmètre. **Actuel mais incomplet** signale notamment un guide local qui ne fournit pas une qualification du système. Un rapport ou une preuve conserve son SHA et sa date, même si sa conclusion a depuis été dépassée. Les contradictions corrigées concernaient surtout le CPU du Trigkey, la campagne PHYSICAL, les services A/B, l’ABI 1.8, l’anti-retour et les anciennes PR Fabric. [Concordance des corrections](current/CODE_DOC_CONCORDANCE.md)

| Qualification du document | Nombre |
|---|---:|
| Actuel et exact | 15 |
| Actuel mais incomplet | 78 |
| Historique à préserver | 232 |
| Obsolète comme état courant | 4 |
| Preuve expérimentale | 144 |
| Redondant comme référence courante | 2 |
| Référence normative | 19 |

## Catalogue par emplacement

<details>
<summary>Racine (8)</summary>

| Fichier suivi | Classe |
|---|---|
| [BOUCHAUD_AI_CONTEXT.md](../BOUCHAUD_AI_CONTEXT.md) | Actuel et exact |
| [CLAUDE.md](../CLAUDE.md) | Référence normative |
| [LICENSE](../LICENSE) | Référence normative |
| [LICENSE-APACHE](../LICENSE-APACHE) | Référence normative |
| [LICENSE-MIT](../LICENSE-MIT) | Référence normative |
| [README.md](../README.md) | Actuel et exact |
| [STATUS.md](../STATUS.md) | Actuel et exact |
| [THIRD_PARTY_NOTICES.md](../THIRD_PARTY_NOTICES.md) | Référence normative |

</details>

<details>
<summary>docs/current (88)</summary>

| Fichier suivi | Classe |
|---|---|
| [docs/current/AI_HANDOFF_TEMPLATE.md](current/AI_HANDOFF_TEMPLATE.md) | Référence normative |
| [docs/current/ARCHITECTURE_CURRENT.md](current/ARCHITECTURE_CURRENT.md) | Actuel et exact |
| [docs/current/ARCHITECTURE_PRODUCT_TRUTH.md](current/ARCHITECTURE_PRODUCT_TRUTH.md) | Actuel mais incomplet |
| [docs/current/ATELIER_AUDIT_ABC.md](current/ATELIER_AUDIT_ABC.md) | Historique à préserver |
| [docs/current/ATELIER_DESIGN_SYSTEM.md](current/ATELIER_DESIGN_SYSTEM.md) | Actuel mais incomplet |
| [docs/current/ATELIER_HANDOFF.md](current/ATELIER_HANDOFF.md) | Historique à préserver |
| [docs/current/AUTO_DEVELOPPEMENT.md](current/AUTO_DEVELOPPEMENT.md) | Actuel et exact |
| [docs/current/AUDIT_2026-11-25_SUIVI.md](current/AUDIT_2026-11-25_SUIVI.md) | Historique à préserver |
| [docs/current/BANC_ATELIER.md](current/BANC_ATELIER.md) | Preuve expérimentale |
| [docs/current/BANC_CANDIDAT_WINDOWS.md](current/BANC_CANDIDAT_WINDOWS.md) | Preuve expérimentale |
| [docs/current/BANC_WHPX_AVANT_APRES.md](current/BANC_WHPX_AVANT_APRES.md) | Preuve expérimentale |
| [docs/current/BOUCHAUD_NAVIGATEUR.md](current/BOUCHAUD_NAVIGATEUR.md) | Actuel mais incomplet |
| [docs/current/BOUCHAUD_STABLE_BASELINE.md](current/BOUCHAUD_STABLE_BASELINE.md) | Actuel mais incomplet |
| [docs/current/CI_AND_PROOFS.md](current/CI_AND_PROOFS.md) | Actuel mais incomplet |
| [docs/current/CODEX_NIGHT_SHIFT.md](current/CODEX_NIGHT_SHIFT.md) | Obsolète comme état courant |
| [docs/current/CODE_DOC_CONCORDANCE.md](current/CODE_DOC_CONCORDANCE.md) | Actuel et exact |
| [docs/current/CPU_FABRIC.md](current/CPU_FABRIC.md) | Preuve expérimentale |
| [docs/current/DEPENDENCIES_AND_LICENSES.md](current/DEPENDENCIES_AND_LICENSES.md) | Référence normative |
| [docs/atlas/README.md](atlas/README.md) | Atlas des architectures externes : licences vérifiées, décisions de réutilisation |
| [docs/current/E2E_LADYBIRD.md](current/E2E_LADYBIRD.md) | Actuel mais incomplet |
| [docs/current/FABRIC_STATUS.md](current/FABRIC_STATUS.md) | Actuel et exact |
| [docs/current/FENETRES_RING3_PLAN.md](current/FENETRES_RING3_PLAN.md) | Actuel mais incomplet |
| [docs/current/GLOSSARY.md](current/GLOSSARY.md) | Actuel mais incomplet |
| [docs/current/GRAPHICS_AUDIO_INPUT.md](current/GRAPHICS_AUDIO_INPUT.md) | Actuel mais incomplet |
| [docs/current/HISTORY_AND_DECISIONS.md](current/HISTORY_AND_DECISIONS.md) | Historique à préserver |
| [docs/current/INVENTAIRE_GUI_NOYAU.md](current/INVENTAIRE_GUI_NOYAU.md) | Actuel mais incomplet |
| [docs/current/KERNEL_RUNTIME.md](current/KERNEL_RUNTIME.md) | Actuel mais incomplet |
| [docs/current/KNOWN_LIMITATIONS.md](current/KNOWN_LIMITATIONS.md) | Actuel et exact |
| [docs/current/MAIN_GOVERNANCE_AUDIT.md](current/MAIN_GOVERNANCE_AUDIT.md) | Historique à préserver |
| [docs/current/MODERNITY_AND_DIFFERENTIATION.md](current/MODERNITY_AND_DIFFERENTIATION.md) | Actuel mais incomplet |
| [docs/current/NATIVE_ABI.md](current/NATIVE_ABI.md) | Référence normative |
| [docs/current/NETWORK_STORAGE.md](current/NETWORK_STORAGE.md) | Actuel mais incomplet |
| [docs/current/NON_REGRESSION.md](current/NON_REGRESSION.md) | Référence normative |
| [docs/current/OBSERVABILITY_RELIABILITY.md](current/OBSERVABILITY_RELIABILITY.md) | Actuel mais incomplet |
| [docs/current/P10_GPU_COMPOSITEUR.md](current/P10_GPU_COMPOSITEUR.md) | Historique à préserver |
| [docs/current/P10_GPU_RING3.md](current/P10_GPU_RING3.md) | Preuve expérimentale |
| [docs/current/P10_PLUS_ROADMAP.md](current/P10_PLUS_ROADMAP.md) | Obsolète comme état courant |
| [docs/current/P13_QUALIFICATION_TRUTH_GATE.md](current/P13_QUALIFICATION_TRUTH_GATE.md) | Historique à préserver |
| [docs/current/PASSATION_2026-11-17.md](current/PASSATION_2026-11-17.md) | Historique à préserver |
| [docs/current/PASSATION_2026-11-17_SUITE.md](current/PASSATION_2026-11-17_SUITE.md) | Historique à préserver |
| [docs/current/PERF_LADYBIRD.md](current/PERF_LADYBIRD.md) | Preuve expérimentale |
| [docs/current/PERF_SORTIES_VM.md](current/PERF_SORTIES_VM.md) | Historique à préserver |
| [docs/current/PHYSICAL_LAB.md](current/PHYSICAL_LAB.md) | Actuel mais incomplet |
| [docs/current/PR_EVIDENCE_REGISTER.md](current/PR_EVIDENCE_REGISTER.md) | Actuel et exact |
| [docs/current/README.md](current/README.md) | Actuel et exact |
| [docs/current/RELEASE_EVIDENCE_LIVE.md](current/RELEASE_EVIDENCE_LIVE.md) | Actuel mais incomplet |
| [docs/current/RELEASE_TRIGKEY_CHECKLIST.md](current/RELEASE_TRIGKEY_CHECKLIST.md) | Référence normative |
| [docs/current/ROADMAP_CURRENT.md](current/ROADMAP_CURRENT.md) | Actuel et exact |
| [docs/current/SECURITY_MODEL.md](current/SECURITY_MODEL.md) | Actuel mais incomplet |
| [docs/current/STATUS_CURRENT.md](current/STATUS_CURRENT.md) | Actuel et exact |
| [docs/current/STOCKAGE_S1.md](current/STOCKAGE_S1.md) | Actuel mais incomplet |
| [docs/current/SYSTEM_METRICS.md](current/SYSTEM_METRICS.md) | Actuel mais incomplet |
| [docs/current/TRIGKEY_CAMPAIGN.md](current/TRIGKEY_CAMPAIGN.md) | Actuel et exact |
| [docs/current/TRIGKEY_CLE_USB_TEST.md](current/TRIGKEY_CLE_USB_TEST.md) | Actuel mais incomplet |
| [docs/current/TRIGKEY_CRITERIA_EXAMPLE.json](current/TRIGKEY_CRITERIA_EXAMPLE.json) | Référence normative |
| [docs/current/TRIGKEY_INSTALL_UPDATE.md](current/TRIGKEY_INSTALL_UPDATE.md) | Actuel mais incomplet |
| [docs/current/TRIGKEY_PREMIERE_UTILISATION.md](current/TRIGKEY_PREMIERE_UTILISATION.md) | Actuel mais incomplet |
| [docs/current/TRIGKEY_REFERENCE.md](current/TRIGKEY_REFERENCE.md) | Actuel et exact |
| [docs/current/TRIGKEY_T1_VIDANGE_USB.md](current/TRIGKEY_T1_VIDANGE_USB.md) | Preuve expérimentale |
| [docs/current/UPDATE_RECOVERY.md](current/UPDATE_RECOVERY.md) | Actuel mais incomplet |
| [docs/current/atelier/2026-11-10/bureau.png](current/atelier/2026-11-10/bureau.png) | Preuve expérimentale |
| [docs/current/atelier/2026-11-10/doom.png](current/atelier/2026-11-10/doom.png) | Preuve expérimentale |
| [docs/current/atelier/2026-11-10/fichiers-doom.png](current/atelier/2026-11-10/fichiers-doom.png) | Preuve expérimentale |
| [docs/current/atelier/2026-11-10/mire.png](current/atelier/2026-11-10/mire.png) | Preuve expérimentale |
| [docs/current/atelier/capture-atelier-bureau.png](current/atelier/capture-atelier-bureau.png) | Preuve expérimentale |
| [docs/current/atelier/capture-atelier-quatre-fenetres.png](current/atelier/capture-atelier-quatre-fenetres.png) | Preuve expérimentale |
| [docs/current/atelier/capture-atelier2-bureau-1280x720.png](current/atelier/capture-atelier2-bureau-1280x720.png) | Preuve expérimentale |
| [docs/current/atelier/capture-atelier2-quatre-fenetres-1280x720.png](current/atelier/capture-atelier2-quatre-fenetres-1280x720.png) | Preuve expérimentale |
| [docs/current/atelier/capture-atelier2-uefi-2560x1600.png](current/atelier/capture-atelier2-uefi-2560x1600.png) | Preuve expérimentale |
| [docs/current/atelier/capture-avant-main-69e179a4.png](current/atelier/capture-avant-main-69e179a4.png) | Preuve expérimentale |
| [docs/current/atelier/capture-incA-apres-echap.png](current/atelier/capture-incA-apres-echap.png) | Preuve expérimentale |
| [docs/current/atelier/capture-incA-bureau-1280x720.png](current/atelier/capture-incA-bureau-1280x720.png) | Preuve expérimentale |
| [docs/current/atelier/capture-incA-centre-diagnostic-actif.png](current/atelier/capture-incA-centre-diagnostic-actif.png) | Preuve expérimentale |
| [docs/current/atelier/capture-incA-centre-ouvert.png](current/atelier/capture-incA-centre-ouvert.png) | Preuve expérimentale |
| [docs/current/atelier/capture-incA-sans-carte-reseau.png](current/atelier/capture-incA-sans-carte-reseau.png) | Preuve expérimentale |
| [docs/current/atelier/capture-incB-centre-animations.png](current/atelier/capture-incB-centre-animations.png) | Preuve expérimentale |
| [docs/current/atelier/capture-incD-bureau-fichiers.png](current/atelier/capture-incD-bureau-fichiers.png) | Preuve expérimentale |
| [docs/current/atelier/capture-s1-fichiers-notes-persistants.png](current/atelier/capture-s1-fichiers-notes-persistants.png) | Preuve expérimentale |
| [docs/current/atelier/comparaison-avant-apres.png](current/atelier/comparaison-avant-apres.png) | Preuve expérimentale |
| [docs/current/atelier/comparaison-incA-barre-haute.png](current/atelier/comparaison-incA-barre-haute.png) | Preuve expérimentale |
| [docs/current/atelier/comparaison-incD-fichiers.png](current/atelier/comparaison-incD-fichiers.png) | Preuve expérimentale |
| [docs/current/atelier/sequence-audit-rafale-5-fermetures.png](current/atelier/sequence-audit-rafale-5-fermetures.png) | Preuve expérimentale |
| [docs/current/atelier/sequence-incB-fermeture.png](current/atelier/sequence-incB-fermeture.png) | Preuve expérimentale |
| [docs/current/atelier/sequence-incB-interruption.png](current/atelier/sequence-incB-interruption.png) | Preuve expérimentale |
| [docs/current/atelier/sequence-incB-ouverture.png](current/atelier/sequence-incB-ouverture.png) | Preuve expérimentale |
| [docs/current/atelier/sequence-incC-reduire-restaurer.png](current/atelier/sequence-incC-reduire-restaurer.png) | Preuve expérimentale |
| [docs/current/atelier/sequence-incC-survol-dock.png](current/atelier/sequence-incC-survol-dock.png) | Preuve expérimentale |
| [docs/current/atelier/sequence-incD-fichiers-interactions.png](current/atelier/sequence-incD-fichiers-interactions.png) | Preuve expérimentale |
| [docs/current/patches/qemu-virtio-gpu-fenced-unmap.patch](current/patches/qemu-virtio-gpu-fenced-unmap.patch) | Historique à préserver |
| [docs/current/status.json](current/status.json) | Actuel et exact |

</details>

<details>
<summary>THIRD_PARTY_LICENSES (1)</summary>

| Fichier suivi | Classe |
|---|---|
| [THIRD_PARTY_LICENSES/ladybird-BSD-2-Clause.txt](../THIRD_PARTY_LICENSES/ladybird-BSD-2-Clause.txt) | Référence normative |

</details>

<details>
<summary>assets (4)</summary>

| Fichier suivi | Classe |
|---|---|
| [assets/atelier/ATTRIBUTIONS.md](../assets/atelier/ATTRIBUTIONS.md) | Référence normative |
| [assets/atelier/sources/fond/LICENSE-GPL-3.0.txt](../assets/atelier/sources/fond/LICENSE-GPL-3.0.txt) | Référence normative |
| [assets/atelier/sources/fond/LICENSE-LGPL-3.0.txt](../assets/atelier/sources/fond/LICENSE-LGPL-3.0.txt) | Référence normative |
| [assets/atelier/sources/lucide/LICENSE](../assets/atelier/sources/lucide/LICENSE) | Référence normative |

</details>

<details>
<summary>docs/ · racine (45)</summary>

| Fichier suivi | Classe |
|---|---|
| [docs/ARCHITECTURE.md](ARCHITECTURE.md) | Redondant comme référence courante |
| [docs/ARCHITECTURE_DIRECTION.md](ARCHITECTURE_DIRECTION.md) | Historique à préserver |
| [docs/AUDIT_12_CHANTIERS.md](AUDIT_12_CHANTIERS.md) | Historique à préserver |
| [docs/AUDIT_VERROUILLAGE_SYSCALLS.md](AUDIT_VERROUILLAGE_SYSCALLS.md) | Historique à préserver |
| [docs/BKL_LATENCY_AUDIT.md](BKL_LATENCY_AUDIT.md) | Historique à préserver |
| [docs/BOUCHAUD_LAB_QEMU_E2E.md](BOUCHAUD_LAB_QEMU_E2E.md) | Historique à préserver |
| [docs/BOUCHAUD_LAB_REMOTE.md](BOUCHAUD_LAB_REMOTE.md) | Historique à préserver |
| [docs/BOUCHAUD_OS_0_1.md](BOUCHAUD_OS_0_1.md) | Historique à préserver |
| [docs/BROWSER_ASYNC_EVENT_LOOP.md](BROWSER_ASYNC_EVENT_LOOP.md) | Historique à préserver |
| [docs/BROWSER_COMPATIBILITY_ROADMAP.md](BROWSER_COMPATIBILITY_ROADMAP.md) | Historique à préserver |
| [docs/BROWSER_ISOLATION.md](BROWSER_ISOLATION.md) | Historique à préserver |
| [docs/BROWSER_OS_MODERNIZATION.md](BROWSER_OS_MODERNIZATION.md) | Historique à préserver |
| [docs/BROWSER_RENDERER_PROTOCOL.md](BROWSER_RENDERER_PROTOCOL.md) | Historique à préserver |
| [docs/CI_LADYBIRD_PRODUCTION.md](CI_LADYBIRD_PRODUCTION.md) | Historique à préserver |
| [docs/CI_PALIERS.md](CI_PALIERS.md) | Historique à préserver |
| [docs/CI_PALIERS_MESURE.md](CI_PALIERS_MESURE.md) | Historique à préserver |
| [docs/CONTINUATION_SYNCHRONE.md](CONTINUATION_SYNCHRONE.md) | Historique à préserver |
| [docs/CYCLE_DE_VIE_TACHE.md](CYCLE_DE_VIE_TACHE.md) | Historique à préserver |
| [docs/ENDURANCE.md](ENDURANCE.md) | Historique à préserver |
| [docs/ETAT_DES_LIEUX.md](ETAT_DES_LIEUX.md) | Obsolète comme état courant |
| [docs/GUI_DAMAGE_AUDIT.md](GUI_DAMAGE_AUDIT.md) | Historique à préserver |
| [docs/GUI_USERLAND_PROTOCOL.md](GUI_USERLAND_PROTOCOL.md) | Historique à préserver |
| [docs/HANDOFF_SCHEDULER_NG_20261001.md](HANDOFF_SCHEDULER_NG_20261001.md) | Historique à préserver |
| [docs/MESURE_DEMARRAGE_A_FROID.md](MESURE_DEMARRAGE_A_FROID.md) | Historique à préserver |
| [docs/PORTABILITY_MATRIX.md](PORTABILITY_MATRIX.md) | Historique à préserver |
| [docs/README.md](README.md) | Actuel et exact |
| [docs/README_RESEAU.md](README_RESEAU.md) | Historique à préserver |
| [docs/README_TLS.md](README_TLS.md) | Historique à préserver |
| [docs/REMOTE_CONTROL.md](REMOTE_CONTROL.md) | Historique à préserver |
| [docs/RENDERER_PRIVILEGE_AUDIT.md](RENDERER_PRIVILEGE_AUDIT.md) | Historique à préserver |
| [docs/ROADMAP.md](ROADMAP.md) | Historique à préserver |
| [docs/RTL8168_PREMIER_BOUCLAGE.md](RTL8168_PREMIER_BOUCLAGE.md) | Historique à préserver |
| [docs/SCHEDULER_INPUT_DIAGNOSTICS.md](SCHEDULER_INPUT_DIAGNOSTICS.md) | Historique à préserver |
| [docs/SCHEDULER_NG.md](SCHEDULER_NG.md) | Historique à préserver |
| [docs/SCHEDULER_NG_BASELINE.md](SCHEDULER_NG_BASELINE.md) | Historique à préserver |
| [docs/SMP_GUARD_ACTIVATION_V2.md](SMP_GUARD_ACTIVATION_V2.md) | Historique à préserver |
| [docs/TRIGKEY-SMP-DOUBLE-FAULT-FIX.md](TRIGKEY-SMP-DOUBLE-FAULT-FIX.md) | Historique à préserver |
| [docs/TRIGKEY_AUDIT_2026-09-15.md](TRIGKEY_AUDIT_2026-09-15.md) | Historique à préserver |
| [docs/TRIGKEY_AUDIT_2026-09-16.md](TRIGKEY_AUDIT_2026-09-16.md) | Historique à préserver |
| [docs/TRIGKEY_FAULT_RENDER_2026-09-14.md](TRIGKEY_FAULT_RENDER_2026-09-14.md) | Historique à préserver |
| [docs/TRIGKEY_FLUIDITE_2026-09-13.md](TRIGKEY_FLUIDITE_2026-09-13.md) | Historique à préserver |
| [docs/TRIGKEY_REFERENCE_HARDWARE.md](TRIGKEY_REFERENCE_HARDWARE.md) | Redondant comme référence courante |
| [docs/VISION.md](VISION.md) | Historique à préserver |
| [docs/WEB_ENGINE_MODULES.md](WEB_ENGINE_MODULES.md) | Historique à préserver |
| [docs/p13-reprise-20261025.md](p13-reprise-20261025.md) | Historique à préserver |

</details>

<details>
<summary>docs/architecture (20)</summary>

| Fichier suivi | Classe |
|---|---|
| [docs/architecture/AARCH64_RASPBERRY.md](architecture/AARCH64_RASPBERRY.md) | Actuel mais incomplet |
| [docs/architecture/LADYBIRD_PERFORMANCE.md](architecture/LADYBIRD_PERFORMANCE.md) | Actuel mais incomplet |
| [docs/architecture/M11_SCROLL_AND_DAMAGE.md](architecture/M11_SCROLL_AND_DAMAGE.md) | Actuel mais incomplet |
| [docs/architecture/MEMORY_FABRIC.md](architecture/MEMORY_FABRIC.md) | Actuel mais incomplet |
| [docs/architecture/MULTIPLATFORM_FOUNDATION.md](architecture/MULTIPLATFORM_FOUNDATION.md) | Actuel mais incomplet |
| [docs/architecture/RESOURCE_CORE.md](architecture/RESOURCE_CORE.md) | Actuel mais incomplet |
| [docs/architecture/SMP_ACCOUNTING_INVARIANTS.md](architecture/SMP_ACCOUNTING_INVARIANTS.md) | Actuel mais incomplet |
| [docs/architecture/SMP_LOCK_ORDER.md](architecture/SMP_LOCK_ORDER.md) | Actuel mais incomplet |
| [docs/architecture/SMP_NG2_THREAD_BALANCER_TLB.md](architecture/SMP_NG2_THREAD_BALANCER_TLB.md) | Actuel mais incomplet |
| [docs/architecture/SMP_NG3.md](architecture/SMP_NG3.md) | Actuel mais incomplet |
| [docs/architecture/SMP_NG3_BASELINE.md](architecture/SMP_NG3_BASELINE.md) | Actuel mais incomplet |
| [docs/architecture/SMP_NG4.md](architecture/SMP_NG4.md) | Actuel mais incomplet |
| [docs/architecture/SMP_NG_FOUNDATION.md](architecture/SMP_NG_FOUNDATION.md) | Actuel mais incomplet |
| [docs/architecture/SMP_TELEMETRY.md](architecture/SMP_TELEMETRY.md) | Actuel mais incomplet |
| [docs/architecture/SMP_TEST_PLAN.md](architecture/SMP_TEST_PLAN.md) | Actuel mais incomplet |
| [docs/architecture/SYSTEM_HEALTH.md](architecture/SYSTEM_HEALTH.md) | Actuel mais incomplet |
| [docs/architecture/TIMEKEEPING.md](architecture/TIMEKEEPING.md) | Actuel mais incomplet |
| [docs/architecture/TLB_SHOOTDOWN.md](architecture/TLB_SHOOTDOWN.md) | Actuel mais incomplet |
| [docs/architecture/VMA_ENGINE.md](architecture/VMA_ENGINE.md) | Actuel mais incomplet |
| [docs/architecture/WHEEL_INPUT_PATH.md](architecture/WHEEL_INPUT_PATH.md) | Actuel mais incomplet |

</details>

<details>
<summary>docs/ci (1)</summary>

| Fichier suivi | Classe |
|---|---|
| [docs/ci/RUNNER_EPINGLE_UBUNTU_2404.md](ci/RUNNER_EPINGLE_UBUNTU_2404.md) | Historique à préserver |

</details>

<details>
<summary>docs/forensics (1)</summary>

| Fichier suivi | Classe |
|---|---|
| [docs/forensics/C22-VMA-OWNER-PROBE.md](forensics/C22-VMA-OWNER-PROBE.md) | Preuve expérimentale |

</details>

<details>
<summary>docs/handoffs (2)</summary>

| Fichier suivi | Classe |
|---|---|
| [docs/handoffs/2026-10-08-pending-memory.patch](handoffs/2026-10-08-pending-memory.patch) | Historique à préserver |
| [docs/handoffs/2026-10-08-scm-atomic-receive.md](handoffs/2026-10-08-scm-atomic-receive.md) | Historique à préserver |

</details>

<details>
<summary>docs/historique (121)</summary>

| Fichier suivi | Classe |
|---|---|
| [docs/historique/README.md](historique/README.md) | Historique à préserver |
| [docs/historique/lots/AUDIT-FINAL-FRAGMENTATION-V11C.md](historique/lots/AUDIT-FINAL-FRAGMENTATION-V11C.md) | Historique à préserver |
| [docs/historique/lots/AUDIT-FRAGMENTATION-2026-08-29.md](historique/lots/AUDIT-FRAGMENTATION-2026-08-29.md) | Historique à préserver |
| [docs/historique/lots/AUDIT-FRAGMENTATION-V13.md](historique/lots/AUDIT-FRAGMENTATION-V13.md) | Historique à préserver |
| [docs/historique/lots/AUDIT-GAMECHANGER-FRAGMENTATION-V11B.md](historique/lots/AUDIT-GAMECHANGER-FRAGMENTATION-V11B.md) | Historique à préserver |
| [docs/historique/lots/BOUCHAUD-BKL-HANDOFF-V10.md](historique/lots/BOUCHAUD-BKL-HANDOFF-V10.md) | Historique à préserver |
| [docs/historique/lots/BOUCHAUD-BKL-SCHEDULER-V5.md](historique/lots/BOUCHAUD-BKL-SCHEDULER-V5.md) | Historique à préserver |
| [docs/historique/lots/BOUCHAUD-DESKTOP-BKL-V9.1.md](historique/lots/BOUCHAUD-DESKTOP-BKL-V9.1.md) | Historique à préserver |
| [docs/historique/lots/BOUCHAUD-DESKTOP-BKL-V9.md](historique/lots/BOUCHAUD-DESKTOP-BKL-V9.md) | Historique à préserver |
| [docs/historique/lots/BOUCHAUD-EVENT-DRIVEN-CORE-V1.1.md](historique/lots/BOUCHAUD-EVENT-DRIVEN-CORE-V1.1.md) | Historique à préserver |
| [docs/historique/lots/BOUCHAUD-EVENT-DRIVEN-CORE.md](historique/lots/BOUCHAUD-EVENT-DRIVEN-CORE.md) | Historique à préserver |
| [docs/historique/lots/BOUCHAUD-FINAL-V11C.md](historique/lots/BOUCHAUD-FINAL-V11C.md) | Historique à préserver |
| [docs/historique/lots/BOUCHAUD-FINAL-V12.md](historique/lots/BOUCHAUD-FINAL-V12.md) | Historique à préserver |
| [docs/historique/lots/BOUCHAUD-IDLE-IRQ-V6.md](historique/lots/BOUCHAUD-IDLE-IRQ-V6.md) | Historique à préserver |
| [docs/historique/lots/BOUCHAUD-MOUSE-IRQ-V7.md](historique/lots/BOUCHAUD-MOUSE-IRQ-V7.md) | Historique à préserver |
| [docs/historique/lots/BOUCHAUD-NATIVE-CORE-V11B.md](historique/lots/BOUCHAUD-NATIVE-CORE-V11B.md) | Historique à préserver |
| [docs/historique/lots/BOUCHAUD-PERF-OBSERVATORY-V1.md](historique/lots/BOUCHAUD-PERF-OBSERVATORY-V1.md) | Historique à préserver |
| [docs/historique/lots/BOUCHAUD-PREEMPT-IRQ-V8.md](historique/lots/BOUCHAUD-PREEMPT-IRQ-V8.md) | Historique à préserver |
| [docs/historique/lots/BOUCHAUD-V13-GRAND-SAUT.md](historique/lots/BOUCHAUD-V13-GRAND-SAUT.md) | Historique à préserver |
| [docs/historique/lots/BOUCHAUD-V13.1-COMPILE-FIX.md](historique/lots/BOUCHAUD-V13.1-COMPILE-FIX.md) | Historique à préserver |
| [docs/historique/lots/BOUCHAUD-V13.2-COMPILE-FIX.md](historique/lots/BOUCHAUD-V13.2-COMPILE-FIX.md) | Historique à préserver |
| [docs/historique/lots/BOUCHAUD-V13.3-RUNNER-FIX.md](historique/lots/BOUCHAUD-V13.3-RUNNER-FIX.md) | Historique à préserver |
| [docs/historique/lots/BOUCHAUD-V13.3.1-RUNNER-FIX.md](historique/lots/BOUCHAUD-V13.3.1-RUNNER-FIX.md) | Historique à préserver |
| [docs/historique/lots/BOUCHAUD-V14-FLUIDITE.md](historique/lots/BOUCHAUD-V14-FLUIDITE.md) | Historique à préserver |
| [docs/historique/lots/BOUCHAUD-V14.1-FPS-HZ.md](historique/lots/BOUCHAUD-V14.1-FPS-HZ.md) | Historique à préserver |
| [docs/historique/lots/BOUCHAUD-V15-BROWSER-UI-FPS-SMP.md](historique/lots/BOUCHAUD-V15-BROWSER-UI-FPS-SMP.md) | Historique à préserver |
| [docs/historique/lots/BOUCHAUD-V15.1-RUNNER-FIX.md](historique/lots/BOUCHAUD-V15.1-RUNNER-FIX.md) | Historique à préserver |
| [docs/historique/lots/BOUCHAUD-V16-TYPOGRAPHY-FLUIDITY.md](historique/lots/BOUCHAUD-V16-TYPOGRAPHY-FLUIDITY.md) | Historique à préserver |
| [docs/historique/lots/BOUCHAUD-V16.1-HOTFIX.md](historique/lots/BOUCHAUD-V16.1-HOTFIX.md) | Historique à préserver |
| [docs/historique/lots/BOUCHAUD-V16.2-KERNEL-FLUIDITY.md](historique/lots/BOUCHAUD-V16.2-KERNEL-FLUIDITY.md) | Historique à préserver |
| [docs/historique/lots/CHANTIER-6-SECURITY.md](historique/lots/CHANTIER-6-SECURITY.md) | Historique à préserver |
| [docs/historique/lots/CODEX-P0-NG-BRIEF.md](historique/lots/CODEX-P0-NG-BRIEF.md) | Historique à préserver |
| [docs/historique/lots/CORRECTIF-C1-SMP-6C8CFB2.md](historique/lots/CORRECTIF-C1-SMP-6C8CFB2.md) | Historique à préserver |
| [docs/historique/lots/CORRECTIF-C1.1-ORDONNANCEUR-SANS-BKL.md](historique/lots/CORRECTIF-C1.1-ORDONNANCEUR-SANS-BKL.md) | Historique à préserver |
| [docs/historique/lots/CORRECTIF-C1.2-FLUIDITE-LADYBIRD.md](historique/lots/CORRECTIF-C1.2-FLUIDITE-LADYBIRD.md) | Historique à préserver |
| [docs/historique/lots/CORRECTIF-LADYBIRD-DESCRIPTEURS-PARTAGES.md](historique/lots/CORRECTIF-LADYBIRD-DESCRIPTEURS-PARTAGES.md) | Historique à préserver |
| [docs/historique/lots/README_CI_V2.md](historique/lots/README_CI_V2.md) | Historique à préserver |
| [docs/historique/manifestes/BKL-FRAGMENTATION-MANIFEST.json](historique/manifestes/BKL-FRAGMENTATION-MANIFEST.json) | Historique à préserver |
| [docs/historique/manifestes/BKL-HANDOFF-V10-MANIFEST.json](historique/manifestes/BKL-HANDOFF-V10-MANIFEST.json) | Historique à préserver |
| [docs/historique/manifestes/BKL-SCHEDULER-V5-MANIFEST.json](historique/manifestes/BKL-SCHEDULER-V5-MANIFEST.json) | Historique à préserver |
| [docs/historique/manifestes/BKL-V4-MANIFEST.json](historique/manifestes/BKL-V4-MANIFEST.json) | Historique à préserver |
| [docs/historique/manifestes/CHECKSUMS.sha256](historique/manifestes/CHECKSUMS.sha256) | Historique à préserver |
| [docs/historique/manifestes/DESKTOP-BKL-V9-MANIFEST.json](historique/manifestes/DESKTOP-BKL-V9-MANIFEST.json) | Historique à préserver |
| [docs/historique/manifestes/DESKTOP-BKL-V9.1-MANIFEST.json](historique/manifestes/DESKTOP-BKL-V9.1-MANIFEST.json) | Historique à préserver |
| [docs/historique/manifestes/EVENT-DRIVEN-CORE-MANIFEST.json](historique/manifestes/EVENT-DRIVEN-CORE-MANIFEST.json) | Historique à préserver |
| [docs/historique/manifestes/EVENT-DRIVEN-CORE-V1.1-MANIFEST.json](historique/manifestes/EVENT-DRIVEN-CORE-V1.1-MANIFEST.json) | Historique à préserver |
| [docs/historique/manifestes/IDLE-IRQ-V6-MANIFEST.json](historique/manifestes/IDLE-IRQ-V6-MANIFEST.json) | Historique à préserver |
| [docs/historique/manifestes/MOUSE-IRQ-V7-MANIFEST.json](historique/manifestes/MOUSE-IRQ-V7-MANIFEST.json) | Historique à préserver |
| [docs/historique/manifestes/PERF-OBSERVATORY-MANIFEST.json](historique/manifestes/PERF-OBSERVATORY-MANIFEST.json) | Historique à préserver |
| [docs/historique/manifestes/PREEMPT-IRQ-V8-MANIFEST.json](historique/manifestes/PREEMPT-IRQ-V8-MANIFEST.json) | Historique à préserver |
| [docs/historique/manifestes/SHA256SUMS.txt](historique/manifestes/SHA256SUMS.txt) | Historique à préserver |
| [docs/historique/manifestes/V11B-MANIFEST.json](historique/manifestes/V11B-MANIFEST.json) | Historique à préserver |
| [docs/historique/manifestes/V11C-MANIFEST.json](historique/manifestes/V11C-MANIFEST.json) | Historique à préserver |
| [docs/historique/manifestes/V12-MANIFEST.json](historique/manifestes/V12-MANIFEST.json) | Historique à préserver |
| [docs/historique/manifestes/V13-MANIFEST.json](historique/manifestes/V13-MANIFEST.json) | Historique à préserver |
| [docs/historique/manifestes/V13.1-MANIFEST.json](historique/manifestes/V13.1-MANIFEST.json) | Historique à préserver |
| [docs/historique/manifestes/V13.2-MANIFEST.json](historique/manifestes/V13.2-MANIFEST.json) | Historique à préserver |
| [docs/historique/manifestes/V13.3-MANIFEST.json](historique/manifestes/V13.3-MANIFEST.json) | Historique à préserver |
| [docs/historique/manifestes/V13.3.1-MANIFEST.json](historique/manifestes/V13.3.1-MANIFEST.json) | Historique à préserver |
| [docs/historique/manifestes/V14-MANIFEST.json](historique/manifestes/V14-MANIFEST.json) | Historique à préserver |
| [docs/historique/manifestes/V14.1-MANIFEST.json](historique/manifestes/V14.1-MANIFEST.json) | Historique à préserver |
| [docs/historique/manifestes/V15-MANIFEST.json](historique/manifestes/V15-MANIFEST.json) | Historique à préserver |
| [docs/historique/manifestes/V15.1-MANIFEST.json](historique/manifestes/V15.1-MANIFEST.json) | Historique à préserver |
| [docs/historique/manifestes/V16-MANIFEST.json](historique/manifestes/V16-MANIFEST.json) | Historique à préserver |
| [docs/historique/manifestes/V16.2-MANIFEST.json](historique/manifestes/V16.2-MANIFEST.json) | Historique à préserver |
| [docs/historique/notes/AUDIT_STABILITY_2026-10-13.md](historique/notes/AUDIT_STABILITY_2026-10-13.md) | Historique à préserver |
| [docs/historique/notes/AUDIT_STABILITY_2026-10-15.md](historique/notes/AUDIT_STABILITY_2026-10-15.md) | Historique à préserver |
| [docs/historique/notes/BKL-V4-DIAGNOSTIC.txt](historique/notes/BKL-V4-DIAGNOSTIC.txt) | Historique à préserver |
| [docs/historique/notes/BOUCHAUD-BKL-P0-V3.txt](historique/notes/BOUCHAUD-BKL-P0-V3.txt) | Historique à préserver |
| [docs/historique/notes/BOUCHAUD-P0-P1-DROPIN.txt](historique/notes/BOUCHAUD-P0-P1-DROPIN.txt) | Historique à préserver |
| [docs/historique/notes/C5_REVIEW_2026-11-03.md](historique/notes/C5_REVIEW_2026-11-03.md) | Historique à préserver |
| [docs/historique/notes/CI_AND_PROOFS_2026-11-02.md](historique/notes/CI_AND_PROOFS_2026-11-02.md) | Historique à préserver |
| [docs/historique/notes/CI_V2_MANIFEST.txt](historique/notes/CI_V2_MANIFEST.txt) | Historique à préserver |
| [docs/historique/notes/CLAUDE_NEXT_MISSION.md](historique/notes/CLAUDE_NEXT_MISSION.md) | Historique à préserver |
| [docs/historique/notes/COMMENTAIRE-COMMIT-LADYBIRD-DESCRIPTEURS.txt](historique/notes/COMMENTAIRE-COMMIT-LADYBIRD-DESCRIPTEURS.txt) | Historique à préserver |
| [docs/historique/notes/CONSOLIDATION_2026-11-08.md](historique/notes/CONSOLIDATION_2026-11-08.md) | Historique à préserver |
| [docs/historique/notes/FICHIERS-CORRECTIF-LADYBIRD-DESCRIPTEURS.txt](historique/notes/FICHIERS-CORRECTIF-LADYBIRD-DESCRIPTEURS.txt) | Historique à préserver |
| [docs/historique/notes/HANDOFF_CLAUDE_ACTIVE.md](historique/notes/HANDOFF_CLAUDE_ACTIVE.md) | Historique à préserver |
| [docs/historique/notes/HANDOFF_CLAUDE_P19_2026-10-12.md](historique/notes/HANDOFF_CLAUDE_P19_2026-10-12.md) | Historique à préserver |
| [docs/historique/notes/HANDOFF_CODEX_2026-10-08.md](historique/notes/HANDOFF_CODEX_2026-10-08.md) | Historique à préserver |
| [docs/historique/notes/P0-SCHED-IPI-TARGETED.patch.txt](historique/notes/P0-SCHED-IPI-TARGETED.patch.txt) | Historique à préserver |
| [docs/historique/notes/P10_GPU_MAINLINE_2026-11-09.md](historique/notes/P10_GPU_MAINLINE_2026-11-09.md) | Historique à préserver |
| [docs/historique/notes/P13_CLOSEOUT_2026-10-19.md](historique/notes/P13_CLOSEOUT_2026-10-19.md) | Historique à préserver |
| [docs/historique/notes/P13_CLOSEOUT_2026-10-20.md](historique/notes/P13_CLOSEOUT_2026-10-20.md) | Historique à préserver |
| [docs/historique/notes/P13_MEMORY_CLOSURE_2026-10-08.md](historique/notes/P13_MEMORY_CLOSURE_2026-10-08.md) | Historique à préserver |
| [docs/historique/notes/P1_P13_CURRENT.md](historique/notes/P1_P13_CURRENT.md) | Historique à préserver |
| [docs/historique/notes/PASSATION_2026-11-14.md](historique/notes/PASSATION_2026-11-14.md) | Historique à préserver |
| [docs/historique/notes/PRODUCT_M12_QUALIFICATION.md](historique/notes/PRODUCT_M12_QUALIFICATION.md) | Historique à préserver |
| [docs/historique/notes/P_LOTS_REGISTER.md](historique/notes/P_LOTS_REGISTER.md) | Historique à préserver |
| [docs/historique/notes/README-APPLY.txt](historique/notes/README-APPLY.txt) | Historique à préserver |
| [docs/historique/notes/README-GATE0-FINAL.txt](historique/notes/README-GATE0-FINAL.txt) | Historique à préserver |
| [docs/historique/notes/README-GATE0-RUNNER-V8.txt](historique/notes/README-GATE0-RUNNER-V8.txt) | Historique à préserver |
| [docs/historique/notes/README-GATE0-RUNTIME-V7.txt](historique/notes/README-GATE0-RUNTIME-V7.txt) | Historique à préserver |
| [docs/historique/notes/README-GATE1A.txt](historique/notes/README-GATE1A.txt) | Historique à préserver |
| [docs/historique/notes/README-NIGHT-CHECKPOINT-V2.txt](historique/notes/README-NIGHT-CHECKPOINT-V2.txt) | Historique à préserver |
| [docs/historique/notes/README-NIGHT-CHECKPOINT.txt](historique/notes/README-NIGHT-CHECKPOINT.txt) | Historique à préserver |
| [docs/historique/notes/README-P0-IDLE-WAKE-HANDSHAKE-V14.txt](historique/notes/README-P0-IDLE-WAKE-HANDSHAKE-V14.txt) | Historique à préserver |
| [docs/historique/notes/README-P0-SCHED-IPI-TARGETED.txt](historique/notes/README-P0-SCHED-IPI-TARGETED.txt) | Historique à préserver |
| [docs/historique/notes/README-P0-TARGETED-IPI-LIVENESS-V13.txt](historique/notes/README-P0-TARGETED-IPI-LIVENESS-V13.txt) | Historique à préserver |
| [docs/historique/notes/README-P0-V1.1-HOTFIX-UTF8.txt](historique/notes/README-P0-V1.1-HOTFIX-UTF8.txt) | Historique à préserver |
| [docs/historique/notes/README-P0-V12.txt](historique/notes/README-P0-V12.txt) | Historique à préserver |
| [docs/historique/notes/README-P1-KERNEL-CONCURRENCY-V1.txt](historique/notes/README-P1-KERNEL-CONCURRENCY-V1.txt) | Historique à préserver |
| [docs/historique/notes/REGISTRE_CONVERGENCE.md](historique/notes/REGISTRE_CONVERGENCE.md) | Historique à préserver |
| [docs/historique/notes/REMISE_EN_ORDRE_2026-11-02.md](historique/notes/REMISE_EN_ORDRE_2026-11-02.md) | Historique à préserver |
| [docs/historique/notes/SESSION_2026-11-10.md](historique/notes/SESSION_2026-11-10.md) | Historique à préserver |
| [docs/historique/notes/TECHNICAL-NOTES.txt](historique/notes/TECHNICAL-NOTES.txt) | Historique à préserver |
| [docs/historique/notes/TECHNICAL_AUDIT_2026-11-02.md](historique/notes/TECHNICAL_AUDIT_2026-11-02.md) | Historique à préserver |
| [docs/historique/notes/V14-SOURCE.patch](historique/notes/V14-SOURCE.patch) | Historique à préserver |
| [docs/historique/notes/WIP-BKL-P0-2026-08-28.patch](historique/notes/WIP-BKL-P0-2026-08-28.patch) | Historique à préserver |
| [docs/historique/notes/blackbox-utilisation.txt](historique/notes/blackbox-utilisation.txt) | Historique à préserver |
| [docs/historique/notes/panic-handler-inspect.txt](historique/notes/panic-handler-inspect.txt) | Historique à préserver |
| [docs/historique/notes/run.ps1.patch](historique/notes/run.ps1.patch) | Historique à préserver |
| [docs/historique/racine-2026-11/APPLY-PAGE-LIFECYCLE-A36B3E4.ps1](historique/racine-2026-11/APPLY-PAGE-LIFECYCLE-A36B3E4.ps1) | Historique à préserver |
| [docs/historique/racine-2026-11/DOCS_ADD_ONLY.json](historique/racine-2026-11/DOCS_ADD_ONLY.json) | Historique à préserver |
| [docs/historique/racine-2026-11/PATCH-README.txt](historique/racine-2026-11/PATCH-README.txt) | Historique à préserver |
| [docs/historique/racine-2026-11/README.md](historique/racine-2026-11/README.md) | Historique à préserver |
| [docs/historique/racine-2026-11/gate0-results/GATE0-PASSED.txt](historique/racine-2026-11/gate0-results/GATE0-PASSED.txt) | Historique à préserver |
| [docs/historique/racine-2026-11/gate1a/degats_sparse.rs](historique/racine-2026-11/gate1a/degats_sparse.rs) | Historique à préserver |
| [docs/historique/racine-2026-11/internal/apply-platform-smp4.py](historique/racine-2026-11/internal/apply-platform-smp4.py) | Historique à préserver |
| [docs/historique/racine-2026-11/internal/patch-repo.py](historique/racine-2026-11/internal/patch-repo.py) | Historique à préserver |
| [docs/historique/racine-2026-11/payload/patch_webcontent_liveness.py](historique/racine-2026-11/payload/patch_webcontent_liveness.py) | Historique à préserver |

</details>

<details>
<summary>docs/history (20)</summary>

| Fichier suivi | Classe |
|---|---|
| [docs/history/ARCHITECTURE_CIBLE.md](history/ARCHITECTURE_CIBLE.md) | Historique à préserver |
| [docs/history/AUDIT.md](history/AUDIT.md) | Historique à préserver |
| [docs/history/BOUCHAUD_AI_CONTEXT_2026-10.md](history/BOUCHAUD_AI_CONTEXT_2026-10.md) | Historique à préserver |
| [docs/history/BROWSER_COMPATIBILITY_AUDIT.md](history/BROWSER_COMPATIBILITY_AUDIT.md) | Historique à préserver |
| [docs/history/BROWSER_WORKERS_AUDIT.md](history/BROWSER_WORKERS_AUDIT.md) | Historique à préserver |
| [docs/history/CHECKPOINT_P0_BEFORE_P1.md](history/CHECKPOINT_P0_BEFORE_P1.md) | Historique à préserver |
| [docs/history/CODEX_BROWSER_AUDIT.md](history/CODEX_BROWSER_AUDIT.md) | Historique à préserver |
| [docs/history/PORTAGE_WEBKIT.md](history/PORTAGE_WEBKIT.md) | Historique à préserver |
| [docs/history/README.md](history/README.md) | Historique à préserver |
| [docs/history/README_PRE_MULTIPLATFORM.md](history/README_PRE_MULTIPLATFORM.md) | Historique à préserver |
| [docs/history/README_V0.13.2_DESKTOP_CHROMIUM.md](history/README_V0.13.2_DESKTOP_CHROMIUM.md) | Historique à préserver |
| [docs/history/README_V0.13.md](history/README_V0.13.md) | Historique à préserver |
| [docs/history/README_V0.13_GUI_TERMINAL.md](history/README_V0.13_GUI_TERMINAL.md) | Historique à préserver |
| [docs/history/README_V0.15_WINDOW_MANAGER.md](history/README_V0.15_WINDOW_MANAGER.md) | Historique à préserver |
| [docs/history/README_V0.5.md](history/README_V0.5.md) | Historique à préserver |
| [docs/history/README_V0.6.md](history/README_V0.6.md) | Historique à préserver |
| [docs/history/README_V0.8.md](history/README_V0.8.md) | Historique à préserver |
| [docs/history/README_V0.9.md](history/README_V0.9.md) | Historique à préserver |
| [docs/history/STATUS_2026-10-07.md](history/STATUS_2026-10-07.md) | Historique à préserver |
| [docs/history/WEB_ENGINE_MODULES.md](history/WEB_ENGINE_MODULES.md) | Historique à préserver |

</details>

<details>
<summary>docs/ladybird (39)</summary>

| Fichier suivi | Classe |
|---|---|
| [docs/ladybird/AUDIT_INTEGRATION.md](ladybird/AUDIT_INTEGRATION.md) | Historique à préserver |
| [docs/ladybird/AUDIT_PREPARATEURS.md](ladybird/AUDIT_PREPARATEURS.md) | Historique à préserver |
| [docs/ladybird/BOUCHAUD_PLATFORM.md](ladybird/BOUCHAUD_PLATFORM.md) | Actuel mais incomplet |
| [docs/ladybird/BROWSER_HOST_NEXT.md](ladybird/BROWSER_HOST_NEXT.md) | Historique à préserver |
| [docs/ladybird/CI_INCREMENTALE.md](ladybird/CI_INCREMENTALE.md) | Historique à préserver |
| [docs/ladybird/DEMARRAGE_A_FROID_RECIT.md](ladybird/DEMARRAGE_A_FROID_RECIT.md) | Historique à préserver |
| [docs/ladybird/DEPENDENCIES.md](ladybird/DEPENDENCIES.md) | Actuel mais incomplet |
| [docs/ladybird/FRONTEND_BOUCHAUD.md](ladybird/FRONTEND_BOUCHAUD.md) | Historique à préserver |
| [docs/ladybird/GRAPHICS_PORT.md](ladybird/GRAPHICS_PORT.md) | Actuel mais incomplet |
| [docs/ladybird/INTEGRATION_STATUS.md](ladybird/INTEGRATION_STATUS.md) | Obsolète comme état courant |
| [docs/ladybird/LADYBIRD_CONVERGENCE_P13.md](ladybird/LADYBIRD_CONVERGENCE_P13.md) | Historique à préserver |
| [docs/ladybird/LADYBIRD_FAST_BUILD_AUDIT.md](ladybird/LADYBIRD_FAST_BUILD_AUDIT.md) | Historique à préserver |
| [docs/ladybird/LADYBIRD_PLATFORM_SMP4.md](ladybird/LADYBIRD_PLATFORM_SMP4.md) | Actuel mais incomplet |
| [docs/ladybird/LIBIPC_PORT.md](ladybird/LIBIPC_PORT.md) | Actuel mais incomplet |
| [docs/ladybird/LIBJS_PORT.md](ladybird/LIBJS_PORT.md) | Actuel mais incomplet |
| [docs/ladybird/M11_NAVIGATEUR.md](ladybird/M11_NAVIGATEUR.md) | Historique à préserver |
| [docs/ladybird/M12_HTTPS.md](ladybird/M12_HTTPS.md) | Historique à préserver |
| [docs/ladybird/M13_DNS.md](ladybird/M13_DNS.md) | Historique à préserver |
| [docs/ladybird/M16_REPOS_ET_IDENTITE.md](ladybird/M16_REPOS_ET_IDENTITE.md) | Historique à préserver |
| [docs/ladybird/M5_CODEC_RING3.md](ladybird/M5_CODEC_RING3.md) | Historique à préserver |
| [docs/ladybird/M6_NATIVE_GFX.md](ladybird/M6_NATIVE_GFX.md) | Historique à préserver |
| [docs/ladybird/M8_LOCAL_HTML.md](ladybird/M8_LOCAL_HTML.md) | Historique à préserver |
| [docs/ladybird/M9_HTTP_NAVIGATION.md](ladybird/M9_HTTP_NAVIGATION.md) | Historique à préserver |
| [docs/ladybird/MASTER_PLAN.md](ladybird/MASTER_PLAN.md) | Historique à préserver |
| [docs/ladybird/NATIVE_BROWSER_FINAL.md](ladybird/NATIVE_BROWSER_FINAL.md) | Historique à préserver |
| [docs/ladybird/NETWORK_PORT.md](ladybird/NETWORK_PORT.md) | Actuel mais incomplet |
| [docs/ladybird/P10_GPU_AUDIT.md](ladybird/P10_GPU_AUDIT.md) | Historique à préserver |
| [docs/ladybird/P13_1_LAB_HOST_FIX.md](ladybird/P13_1_LAB_HOST_FIX.md) | Historique à préserver |
| [docs/ladybird/P13_1_V5_FINAL.md](ladybird/P13_1_V5_FINAL.md) | Historique à préserver |
| [docs/ladybird/P13_2_TLS_TRUST_SSL_COM_2022.md](ladybird/P13_2_TLS_TRUST_SSL_COM_2022.md) | Historique à préserver |
| [docs/ladybird/P13_3_TLS_CROSS_SIGNED_ANCHOR.md](ladybird/P13_3_TLS_CROSS_SIGNED_ANCHOR.md) | Historique à préserver |
| [docs/ladybird/PATCH_MATRIX.json](ladybird/PATCH_MATRIX.json) | Actuel mais incomplet |
| [docs/ladybird/PATCH_MATRIX.md](ladybird/PATCH_MATRIX.md) | Actuel mais incomplet |
| [docs/ladybird/SECURITE_ROLES.md](ladybird/SECURITE_ROLES.md) | Actuel mais incomplet |
| [docs/ladybird/TESTER_LOCALEMENT.md](ladybird/TESTER_LOCALEMENT.md) | Actuel mais incomplet |
| [docs/ladybird/TRIGKEY_2026-09-13_NAVIGATION.md](ladybird/TRIGKEY_2026-09-13_NAVIGATION.md) | Historique à préserver |
| [docs/ladybird/TRIGKEY_2026-09-14_SERVICES.md](ladybird/TRIGKEY_2026-09-14_SERVICES.md) | Historique à préserver |
| [docs/ladybird/UI_BOUCHAUD.md](ladybird/UI_BOUCHAUD.md) | Historique à préserver |
| [docs/ladybird/WEB_CONTENT_PORT.md](ladybird/WEB_CONTENT_PORT.md) | Actuel mais incomplet |

</details>

<details>
<summary>docs/linux-compat (4)</summary>

| Fichier suivi | Classe |
|---|---|
| [docs/linux-compat/ELF_ABI.md](linux-compat/ELF_ABI.md) | Actuel mais incomplet |
| [docs/linux-compat/FILESYSTEM_LAYOUT.md](linux-compat/FILESYSTEM_LAYOUT.md) | Actuel mais incomplet |
| [docs/linux-compat/MASTER_PLAN.md](linux-compat/MASTER_PLAN.md) | Actuel mais incomplet |
| [docs/linux-compat/SYSCALL_MATRIX.md](linux-compat/SYSCALL_MATRIX.md) | Actuel mais incomplet |

</details>

<details>
<summary>docs/p13 (75)</summary>

| Fichier suivi | Classe |
|---|---|
| [docs/p13/DECISIONS_2026-10-24.md](p13/DECISIONS_2026-10-24.md) | Historique à préserver |
| [docs/p13/HANDOFF_PREUVES_P13_2026-10-26.md](p13/HANDOFF_PREUVES_P13_2026-10-26.md) | Historique à préserver |
| [docs/p13/REVEIL_COEUR_MUET.md](p13/REVEIL_COEUR_MUET.md) | Historique à préserver |
| [docs/p13/SESSION_2026-10-27.md](p13/SESSION_2026-10-27.md) | Historique à préserver |
| [docs/p13/TIMER_LOCAL_2026-10-25.md](p13/TIMER_LOCAL_2026-10-25.md) | Historique à préserver |
| [docs/p13/TRAPPE_UTILISATEUR_2026-10-25.md](p13/TRAPPE_UTILISATEUR_2026-10-25.md) | Historique à préserver |
| [docs/p13/evidence-20261026/mesures-synthetiques.json](p13/evidence-20261026/mesures-synthetiques.json) | Preuve expérimentale |
| [docs/p13/preuves/20261025/7526efe6-kvm-smp1-annotations.txt](p13/preuves/20261025/7526efe6-kvm-smp1-annotations.txt) | Preuve expérimentale |
| [docs/p13/preuves/20261025/7526efe6-kvm-smp4-annotations.txt](p13/preuves/20261025/7526efe6-kvm-smp4-annotations.txt) | Preuve expérimentale |
| [docs/p13/preuves/20261025/C5-extraits.txt](p13/preuves/20261025/C5-extraits.txt) | Preuve expérimentale |
| [docs/p13/preuves/20261025/console-fatale.csv](p13/preuves/20261025/console-fatale.csv) | Preuve expérimentale |
| [docs/p13/preuves/20261025/quantiles-kvm.csv](p13/preuves/20261025/quantiles-kvm.csv) | Preuve expérimentale |
| [docs/p13/preuves/20261027-c5/C5-bancs.txt](p13/preuves/20261027-c5/C5-bancs.txt) | Preuve expérimentale |
| [docs/p13/preuves/20261027-candidat-tcg/RESUME-TCG.txt](p13/preuves/20261027-candidat-tcg/RESUME-TCG.txt) | Preuve expérimentale |
| [docs/p13/preuves/20261027-candidat-tcg/SHA256SUMS](p13/preuves/20261027-candidat-tcg/SHA256SUMS) | Preuve expérimentale |
| [docs/p13/preuves/20261027-candidat-tcg/production/c5-livree.txt](p13/preuves/20261027-candidat-tcg/production/c5-livree.txt) | Preuve expérimentale |
| [docs/p13/preuves/20261027-candidat-tcg/production/console-rafale-smp2.txt](p13/preuves/20261027-candidat-tcg/production/console-rafale-smp2.txt) | Preuve expérimentale |
| [docs/p13/preuves/20261027-candidat-tcg/production/console-rafale-smp4.txt](p13/preuves/20261027-candidat-tcg/production/console-rafale-smp4.txt) | Preuve expérimentale |
| [docs/p13/preuves/20261027-candidat-tcg/production/identite.txt](p13/preuves/20261027-candidat-tcg/production/identite.txt) | Preuve expérimentale |
| [docs/p13/preuves/20261027-candidat-tcg/production/reveil-smp2.txt](p13/preuves/20261027-candidat-tcg/production/reveil-smp2.txt) | Preuve expérimentale |
| [docs/p13/preuves/20261027-candidat-tcg/production/reveil-smp4.txt](p13/preuves/20261027-candidat-tcg/production/reveil-smp4.txt) | Preuve expérimentale |
| [docs/p13/preuves/20261027-candidat-tcg/temoin/console-rafale-coeur-du-fil-smp2.txt](p13/preuves/20261027-candidat-tcg/temoin/console-rafale-coeur-du-fil-smp2.txt) | Preuve expérimentale |
| [docs/p13/preuves/20261027-candidat-tcg/temoin/console-rafale-coeur-du-fil-smp4.txt](p13/preuves/20261027-candidat-tcg/temoin/console-rafale-coeur-du-fil-smp4.txt) | Preuve expérimentale |
| [docs/p13/preuves/20261027-candidat-tcg/temoin/identite.txt](p13/preuves/20261027-candidat-tcg/temoin/identite.txt) | Preuve expérimentale |
| [docs/p13/preuves/20261027-candidat-tcg/temoin/reveil-smp2.txt](p13/preuves/20261027-candidat-tcg/temoin/reveil-smp2.txt) | Preuve expérimentale |
| [docs/p13/preuves/20261027-candidat-tcg/temoin/reveil-smp4.txt](p13/preuves/20261027-candidat-tcg/temoin/reveil-smp4.txt) | Preuve expérimentale |
| [docs/p13/preuves/20261027-reveil-v2/RESUME-TCG.txt](p13/preuves/20261027-reveil-v2/RESUME-TCG.txt) | Preuve expérimentale |
| [docs/p13/preuves/20261027-reveil-v2/experience/kvm-40582472007/bilan.txt](p13/preuves/20261027-reveil-v2/experience/kvm-40582472007/bilan.txt) | Preuve expérimentale |
| [docs/p13/preuves/20261027-reveil-v2/experience/kvm-40582472007/identite.txt](p13/preuves/20261027-reveil-v2/experience/kvm-40582472007/identite.txt) | Preuve expérimentale |
| [docs/p13/preuves/20261027-reveil-v2/experience/kvm-40582472007/observateur-smp2-19-rouge.txt](p13/preuves/20261027-reveil-v2/experience/kvm-40582472007/observateur-smp2-19-rouge.txt) | Preuve expérimentale |
| [docs/p13/preuves/20261027-reveil-v2/experience/kvm-40582472007/observateur-smp2-4-vert-77ms.txt](p13/preuves/20261027-reveil-v2/experience/kvm-40582472007/observateur-smp2-4-vert-77ms.txt) | Preuve expérimentale |
| [docs/p13/preuves/20261027-reveil-v2/experience/kvm-40582472007/verdicts-et-ecarts.txt](p13/preuves/20261027-reveil-v2/experience/kvm-40582472007/verdicts-et-ecarts.txt) | Preuve expérimentale |
| [docs/p13/preuves/20261027-reveil-v2/experience/tcg-detecteur/avec-correctifs-smp4-x20.txt](p13/preuves/20261027-reveil-v2/experience/tcg-detecteur/avec-correctifs-smp4-x20.txt) | Preuve expérimentale |
| [docs/p13/preuves/20261027-reveil-v2/experience/tcg-detecteur/indices-taches.txt](p13/preuves/20261027-reveil-v2/experience/tcg-detecteur/indices-taches.txt) | Preuve expérimentale |
| [docs/p13/preuves/20261027-reveil-v2/experience/tcg-detecteur/sans-correctif-perte-phase6.txt](p13/preuves/20261027-reveil-v2/experience/tcg-detecteur/sans-correctif-perte-phase6.txt) | Preuve expérimentale |
| [docs/p13/preuves/20261027-reveil-v2/production-tcg/c5-identite.txt](p13/preuves/20261027-reveil-v2/production-tcg/c5-identite.txt) | Preuve expérimentale |
| [docs/p13/preuves/20261027-reveil-v2/production-tcg/c5-livree.txt](p13/preuves/20261027-reveil-v2/production-tcg/c5-livree.txt) | Preuve expérimentale |
| [docs/p13/preuves/20261027-reveil-v2/production-tcg/console-jeton-12s-smp2.txt](p13/preuves/20261027-reveil-v2/production-tcg/console-jeton-12s-smp2.txt) | Preuve expérimentale |
| [docs/p13/preuves/20261027-reveil-v2/production-tcg/console-rafale-smp2.txt](p13/preuves/20261027-reveil-v2/production-tcg/console-rafale-smp2.txt) | Preuve expérimentale |
| [docs/p13/preuves/20261027-reveil-v2/production-tcg/console-rafale-smp4.txt](p13/preuves/20261027-reveil-v2/production-tcg/console-rafale-smp4.txt) | Preuve expérimentale |
| [docs/p13/preuves/20261027-reveil-v2/production-tcg/console-verrou-12s-smp2.txt](p13/preuves/20261027-reveil-v2/production-tcg/console-verrou-12s-smp2.txt) | Preuve expérimentale |
| [docs/p13/preuves/20261027-reveil-v2/production-tcg/identite.txt](p13/preuves/20261027-reveil-v2/production-tcg/identite.txt) | Preuve expérimentale |
| [docs/p13/preuves/20261027-reveil-v2/production-tcg/reveil-prod-smp2.txt](p13/preuves/20261027-reveil-v2/production-tcg/reveil-prod-smp2.txt) | Preuve expérimentale |
| [docs/p13/preuves/20261027-reveil-v2/production-tcg/reveil-prod-smp4.txt](p13/preuves/20261027-reveil-v2/production-tcg/reveil-prod-smp4.txt) | Preuve expérimentale |
| [docs/p13/preuves/20261027-reveil-v2/temoin-tcg/coeur-du-fil-secours-off.txt](p13/preuves/20261027-reveil-v2/temoin-tcg/coeur-du-fil-secours-off.txt) | Preuve expérimentale |
| [docs/p13/preuves/20261027-reveil-v2/temoin-tcg/coeur-du-fil-secours-on.txt](p13/preuves/20261027-reveil-v2/temoin-tcg/coeur-du-fil-secours-on.txt) | Preuve expérimentale |
| [docs/p13/preuves/20261027-reveil-v2/temoin-tcg/console-coeur-du-fil-temoin-reveil-smp4.txt](p13/preuves/20261027-reveil-v2/temoin-tcg/console-coeur-du-fil-temoin-reveil-smp4.txt) | Preuve expérimentale |
| [docs/p13/preuves/20261027-reveil-v2/temoin-tcg/console-temoin-sans-cp-smp4.txt](p13/preuves/20261027-reveil-v2/temoin-tcg/console-temoin-sans-cp-smp4.txt) | Preuve expérimentale |
| [docs/p13/preuves/20261027-reveil-v2/temoin-tcg/identite.txt](p13/preuves/20261027-reveil-v2/temoin-tcg/identite.txt) | Preuve expérimentale |
| [docs/p13/preuves/20261027-reveil-v2/temoin-tcg/reveil-temoin-smp2.txt](p13/preuves/20261027-reveil-v2/temoin-tcg/reveil-temoin-smp2.txt) | Preuve expérimentale |
| [docs/p13/preuves/20261027-reveil-v2/temoin-tcg/reveil-temoin-smp4.txt](p13/preuves/20261027-reveil-v2/temoin-tcg/reveil-temoin-smp4.txt) | Preuve expérimentale |
| [docs/p13/preuves/20261027-reveil/RESUME-TCG.txt](p13/preuves/20261027-reveil/RESUME-TCG.txt) | Preuve expérimentale |
| [docs/p13/preuves/20261027-reveil/SHA256SUMS](p13/preuves/20261027-reveil/SHA256SUMS) | Preuve expérimentale |
| [docs/p13/preuves/20261027-reveil/production/console-rafale-smp2.txt](p13/preuves/20261027-reveil/production/console-rafale-smp2.txt) | Preuve expérimentale |
| [docs/p13/preuves/20261027-reveil/production/console-rafale-smp4.txt](p13/preuves/20261027-reveil/production/console-rafale-smp4.txt) | Preuve expérimentale |
| [docs/p13/preuves/20261027-reveil/production/console-verrou-smp2.txt](p13/preuves/20261027-reveil/production/console-verrou-smp2.txt) | Preuve expérimentale |
| [docs/p13/preuves/20261027-reveil/production/console-verrou-smp4.txt](p13/preuves/20261027-reveil/production/console-verrou-smp4.txt) | Preuve expérimentale |
| [docs/p13/preuves/20261027-reveil/production/identite.txt](p13/preuves/20261027-reveil/production/identite.txt) | Preuve expérimentale |
| [docs/p13/preuves/20261027-reveil/production/reveil-smp2-1.txt](p13/preuves/20261027-reveil/production/reveil-smp2-1.txt) | Preuve expérimentale |
| [docs/p13/preuves/20261027-reveil/production/reveil-smp2-2.txt](p13/preuves/20261027-reveil/production/reveil-smp2-2.txt) | Preuve expérimentale |
| [docs/p13/preuves/20261027-reveil/production/reveil-smp2-3.txt](p13/preuves/20261027-reveil/production/reveil-smp2-3.txt) | Preuve expérimentale |
| [docs/p13/preuves/20261027-reveil/production/reveil-smp4-1.txt](p13/preuves/20261027-reveil/production/reveil-smp4-1.txt) | Preuve expérimentale |
| [docs/p13/preuves/20261027-reveil/production/reveil-smp4-2.txt](p13/preuves/20261027-reveil/production/reveil-smp4-2.txt) | Preuve expérimentale |
| [docs/p13/preuves/20261027-reveil/production/reveil-smp4-3.txt](p13/preuves/20261027-reveil/production/reveil-smp4-3.txt) | Preuve expérimentale |
| [docs/p13/preuves/20261027-reveil/temoin/coeur-du-fil-secours-off-1.txt](p13/preuves/20261027-reveil/temoin/coeur-du-fil-secours-off-1.txt) | Preuve expérimentale |
| [docs/p13/preuves/20261027-reveil/temoin/coeur-du-fil-secours-off-2.txt](p13/preuves/20261027-reveil/temoin/coeur-du-fil-secours-off-2.txt) | Preuve expérimentale |
| [docs/p13/preuves/20261027-reveil/temoin/coeur-du-fil-secours-on-1.txt](p13/preuves/20261027-reveil/temoin/coeur-du-fil-secours-on-1.txt) | Preuve expérimentale |
| [docs/p13/preuves/20261027-reveil/temoin/coeur-du-fil-secours-on-2.txt](p13/preuves/20261027-reveil/temoin/coeur-du-fil-secours-on-2.txt) | Preuve expérimentale |
| [docs/p13/preuves/20261027-reveil/temoin/identite.txt](p13/preuves/20261027-reveil/temoin/identite.txt) | Preuve expérimentale |
| [docs/p13/preuves/20261027-reveil/temoin/reveil-smp2-1.txt](p13/preuves/20261027-reveil/temoin/reveil-smp2-1.txt) | Preuve expérimentale |
| [docs/p13/preuves/20261027-reveil/temoin/reveil-smp2-2.txt](p13/preuves/20261027-reveil/temoin/reveil-smp2-2.txt) | Preuve expérimentale |
| [docs/p13/preuves/20261027-reveil/temoin/reveil-smp2-3.txt](p13/preuves/20261027-reveil/temoin/reveil-smp2-3.txt) | Preuve expérimentale |
| [docs/p13/preuves/20261027-reveil/temoin/reveil-smp4-1.txt](p13/preuves/20261027-reveil/temoin/reveil-smp4-1.txt) | Preuve expérimentale |
| [docs/p13/preuves/20261027-reveil/temoin/reveil-smp4-2.txt](p13/preuves/20261027-reveil/temoin/reveil-smp4-2.txt) | Preuve expérimentale |
| [docs/p13/preuves/20261027-reveil/temoin/reveil-smp4-3.txt](p13/preuves/20261027-reveil/temoin/reveil-smp4-3.txt) | Preuve expérimentale |

</details>

<details>
<summary>docs/perf (11)</summary>

| Fichier suivi | Classe |
|---|---|
| [docs/perf/V14-ACCEPTANCE.md](perf/V14-ACCEPTANCE.md) | Preuve expérimentale |
| [docs/perf/V14-ARCHITECTURE.md](perf/V14-ARCHITECTURE.md) | Preuve expérimentale |
| [docs/perf/V14-RISKS.md](perf/V14-RISKS.md) | Preuve expérimentale |
| [docs/perf/V14.1-FPS-HZ.md](perf/V14.1-FPS-HZ.md) | Preuve expérimentale |
| [docs/perf/V15-FPS-SMP.md](perf/V15-FPS-SMP.md) | Preuve expérimentale |
| [docs/perf/campagnes/2026-11-24-tcg-io-c3.json](perf/campagnes/2026-11-24-tcg-io-c3.json) | Preuve expérimentale |
| [docs/perf/campagnes/2026-11-24-tcg-io-main.json](perf/campagnes/2026-11-24-tcg-io-main.json) | Preuve expérimentale |
| [docs/perf/campagnes/2026-11-24-tcg-main-c2b-c3.json](perf/campagnes/2026-11-24-tcg-main-c2b-c3.json) | Preuve expérimentale |
| [docs/perf/campagnes/2026-11-24-tcg-main-pr371-c4.json](perf/campagnes/2026-11-24-tcg-main-pr371-c4.json) | Preuve expérimentale |
| [docs/perf/campagnes/2026-11-24-tcg-main-pr372.json](perf/campagnes/2026-11-24-tcg-main-pr372.json) | Preuve expérimentale |
| [docs/perf/campagnes/2026-11-24-tcg-stabilite-main-c3.json](perf/campagnes/2026-11-24-tcg-stabilite-main-c3.json) | Preuve expérimentale |

</details>

<details>
<summary>docs/preuves (28)</summary>

| Fichier suivi | Classe |
|---|---|
| [docs/preuves/fchown-sans-effet-20261006/apres-qemu.txt](preuves/fchown-sans-effet-20261006/apres-qemu.txt) | Preuve expérimentale |
| [docs/preuves/fchown-sans-effet-20261006/avant-qemu.txt](preuves/fchown-sans-effet-20261006/avant-qemu.txt) | Preuve expérimentale |
| [docs/preuves/mkdir-eexist-20261006/apres-qemu.txt](preuves/mkdir-eexist-20261006/apres-qemu.txt) | Preuve expérimentale |
| [docs/preuves/mkdir-eexist-20261006/avant-qemu.txt](preuves/mkdir-eexist-20261006/avant-qemu.txt) | Preuve expérimentale |
| [docs/preuves/persist-cache-jetable-20261006/apres-qemu.txt](preuves/persist-cache-jetable-20261006/apres-qemu.txt) | Preuve expérimentale |
| [docs/preuves/persist-cache-jetable-20261006/avant-qemu.txt](preuves/persist-cache-jetable-20261006/avant-qemu.txt) | Preuve expérimentale |
| [docs/preuves/renommage-posix-20261006/apres-qemu.txt](preuves/renommage-posix-20261006/apres-qemu.txt) | Preuve expérimentale |
| [docs/preuves/renommage-posix-20261006/avant-qemu.txt](preuves/renommage-posix-20261006/avant-qemu.txt) | Preuve expérimentale |
| [docs/preuves/scheduler-ng-gel-20261001/MANIFESTE.md](preuves/scheduler-ng-gel-20261001/MANIFESTE.md) | Preuve expérimentale |
| [docs/preuves/scheduler-ng-gel-20261001/campagne2.sh.txt](preuves/scheduler-ng-gel-20261001/campagne2.sh.txt) | Preuve expérimentale |
| [docs/preuves/scheduler-ng-gel-20261001/gel1-extraits.txt.gz](preuves/scheduler-ng-gel-20261001/gel1-extraits.txt.gz) | Preuve expérimentale |
| [docs/preuves/scheduler-ng-gel-20261001/gel1-resume.txt](preuves/scheduler-ng-gel-20261001/gel1-resume.txt) | Preuve expérimentale |
| [docs/preuves/scheduler-ng-gel-20261001/imgA-campagne.txt](preuves/scheduler-ng-gel-20261001/imgA-campagne.txt) | Preuve expérimentale |
| [docs/preuves/scheduler-ng-gel-20261001/imgA-extraits.txt.gz](preuves/scheduler-ng-gel-20261001/imgA-extraits.txt.gz) | Preuve expérimentale |
| [docs/preuves/scheduler-ng-gel-20261001/imgA-resume.txt](preuves/scheduler-ng-gel-20261001/imgA-resume.txt) | Preuve expérimentale |
| [docs/preuves/scheduler-ng-gel-20261001/imgA-smp8-6-fin-du-journal.txt](preuves/scheduler-ng-gel-20261001/imgA-smp8-6-fin-du-journal.txt) | Preuve expérimentale |
| [docs/preuves/scheduler-ng-gel-20261001/imgA-smp8-6-soak.txt](preuves/scheduler-ng-gel-20261001/imgA-smp8-6-soak.txt) | Preuve expérimentale |
| [docs/preuves/scheduler-ng-gel-20261001/imgAB-campagne.txt](preuves/scheduler-ng-gel-20261001/imgAB-campagne.txt) | Preuve expérimentale |
| [docs/preuves/scheduler-ng-gel-20261001/imgAB-extraits.txt.gz](preuves/scheduler-ng-gel-20261001/imgAB-extraits.txt.gz) | Preuve expérimentale |
| [docs/preuves/scheduler-ng-gel-20261001/imgAB-resume.txt](preuves/scheduler-ng-gel-20261001/imgAB-resume.txt) | Preuve expérimentale |
| [docs/preuves/scheduler-ng-gel-20261001/imgAB-smp8-15-borne.txt](preuves/scheduler-ng-gel-20261001/imgAB-smp8-15-borne.txt) | Preuve expérimentale |
| [docs/preuves/scheduler-ng-gel-20261001/regc1-extraits.txt.gz](preuves/scheduler-ng-gel-20261001/regc1-extraits.txt.gz) | Preuve expérimentale |
| [docs/preuves/scheduler-ng-gel-20261001/regc1-resume.txt](preuves/scheduler-ng-gel-20261001/regc1-resume.txt) | Preuve expérimentale |
| [docs/preuves/scheduler-ng-gel-20261001/regc2-extraits.txt.gz](preuves/scheduler-ng-gel-20261001/regc2-extraits.txt.gz) | Preuve expérimentale |
| [docs/preuves/scheduler-ng-gel-20261001/regc2-resume.txt](preuves/scheduler-ng-gel-20261001/regc2-resume.txt) | Preuve expérimentale |
| [docs/preuves/scheduler-ng-gel-20261001/regc2i-campagne.txt](preuves/scheduler-ng-gel-20261001/regc2i-campagne.txt) | Preuve expérimentale |
| [docs/preuves/scheduler-ng-gel-20261001/regc2i-extraits.txt.gz](preuves/scheduler-ng-gel-20261001/regc2i-extraits.txt.gz) | Preuve expérimentale |
| [docs/preuves/scheduler-ng-gel-20261001/regc2i-resume.txt](preuves/scheduler-ng-gel-20261001/regc2i-resume.txt) | Preuve expérimentale |

</details>

<details>
<summary>docs/reference (1)</summary>

| Fichier suivi | Classe |
|---|---|
| [docs/reference/TRIGKEY_SPEED_S5.md](reference/TRIGKEY_SPEED_S5.md) | Historique à préserver |

</details>

<details>
<summary>src (1)</summary>

| Fichier suivi | Classe |
|---|---|
| [src/kernel/process/thread/README.md](../src/kernel/process/thread/README.md) | Actuel mais incomplet |

</details>

<details>
<summary>targets (1)</summary>

| Fichier suivi | Classe |
|---|---|
| [targets/README.md](../targets/README.md) | Actuel mais incomplet |

</details>

<details>
<summary>tests (1)</summary>

| Fichier suivi | Classe |
|---|---|
| [tests/README.md](../tests/README.md) | Actuel mais incomplet |

</details>

<details>
<summary>third_party (6)</summary>

| Fichier suivi | Classe |
|---|---|
| [third_party/UPSTREAM.md](../third_party/UPSTREAM.md) | Référence normative |
| [third_party/bootloader-0.9.34/Changelog.md](../third_party/bootloader-0.9.34/Changelog.md) | Historique à préserver |
| [third_party/bootloader-0.9.34/LICENSE-APACHE](../third_party/bootloader-0.9.34/LICENSE-APACHE) | Référence normative |
| [third_party/bootloader-0.9.34/LICENSE-MIT](../third_party/bootloader-0.9.34/LICENSE-MIT) | Référence normative |
| [third_party/bootloader-0.9.34/README.md](../third_party/bootloader-0.9.34/README.md) | Historique à préserver |
| [third_party/bootloader-0.9.34/doc/chainloading.md](../third_party/bootloader-0.9.34/doc/chainloading.md) | Historique à préserver |

</details>

<details>
<summary>tools (12)</summary>

| Fichier suivi | Classe |
|---|---|
| [tools/ci/README.md](../tools/ci/README.md) | Actuel mais incomplet |
| [tools/ci/sonde-gel/LISEZMOI.md](../tools/ci/sonde-gel/LISEZMOI.md) | Actuel mais incomplet |
| [tools/doom/README.md](../tools/doom/README.md) | Actuel mais incomplet |
| [tools/gui/vecteurs-png/paeth.txt](../tools/gui/vecteurs-png/paeth.txt) | Actuel mais incomplet |
| [tools/health/fixtures/browser-images/README.md](../tools/health/fixtures/browser-images/README.md) | Actuel mais incomplet |
| [tools/ladybird/certs/README-local.txt](../tools/ladybird/certs/README-local.txt) | Actuel mais incomplet |
| [tools/ladybird/certs/README.md](../tools/ladybird/certs/README.md) | Actuel mais incomplet |
| [tools/ladybird/patches/README.md](../tools/ladybird/patches/README.md) | Actuel mais incomplet |
| [tools/perf/README.md](../tools/perf/README.md) | Actuel mais incomplet |
| [tools/python-wasm/README.md](../tools/python-wasm/README.md) | Actuel mais incomplet |
| [tools/render-proxy/README.md](../tools/render-proxy/README.md) | Actuel mais incomplet |
| [tools/userland/README.md](../tools/userland/README.md) | Actuel mais incomplet |

</details>

<details>
<summary>userland (4)</summary>

| Fichier suivi | Classe |
|---|---|
| [userland/README.md](../userland/README.md) | Actuel mais incomplet |
| [userland/apps/calculatrice/README.md](../userland/apps/calculatrice/README.md) | Actuel mais incomplet |
| [userland/apps/moniteur/README.md](../userland/apps/moniteur/README.md) | Actuel mais incomplet |
| [userland/services/windowd/README.md](../userland/services/windowd/README.md) | Actuel mais incomplet |

</details>
