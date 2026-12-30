# Observabilité et fiabilité

Pour la télémétrie de la machine et l’auditeur noyau, voir le [laboratoire](PHYSICAL_LAB.md) et les [huit contrôles](TRIGKEY_CAMPAIGN.md).

Bouchaud OS utilise :
- journal série ;
- blackbox ;
- télémétrie ;
- BRDP ;
- profiler RIP ;
- stats processus/syscalls ;
- RSS et objets Compositor ;
- compteurs disque ;
- métriques scheduler.

Principe : attribuer un symptôme avant de modifier un budget ou une architecture.

## Une application qui s'arrête toute seule (`BOUCHAUD_INCIDENT_V1`)

La personne lit « Carnet s'est arrêtée » et la rouvre d'un clic. `diagnostic incidents` dit pourquoi, avec des mots, et donne ses huit dernières lignes, message de panique compris ; l'Assistant reçoit la cause avec l'état de la machine. Une fermeture voulue, un arrêt demandé et le code de sortie d'un programme non natif ne sont pas des incidents ; le manque de mémoire en est un. Trente incidents sont gardés dans `/persist/.bouchaud/incidents` ; rien ne quitte la machine. Le navigateur garde sa propre reprise. Règles : `system/agent-core/src/incident.rs` ; constat : `src/kernel/incidents.rs`. Preuve : `tools/ci/banc_incident.py` (32 contrôles, KVM).

## L'ordinateur s'explique (`BOUCHAUD_DIAGNOSTIC_V1`)

Réglages > Système dit d'abord ce qui mérite l'attention, avec des mots, la mesure et un conseil, puis ce qui va bien. Quand une application règle le problème (Tâches, Stockage, Permissions), un bouton l'ouvre ; le système ne fait rien sans ce clic. Réglages > Matériel nomme ce qui a un pilote, ce qui n'en a pas, et ce qui n'a jamais été essayé. Les phrases sont celles de `diagnostic` au terminal : règles dans `system/agent-core/src/{diagnostic,materiel}.rs`, lignes `constat=`, `composant=` et `incident=` de `/proc/bouchaud/systeme`. Preuve : `tools/ci/banc_reglages.py` (7 contrôles, KVM).

## Contrat de preuve

Conserver le premier échec, le SHA source, le checkout exécuté, le scénario, l’accélérateur et les artefacts. Un rejeu vert n’attribue pas la cause du rouge. Distinguer CPU du fil console, coût global QEMU, attente producteur, délai de drainage et latence interactive. Voir [FABRIC_STATUS.md](FABRIC_STATUS.md) et [CI_AND_PROOFS.md](CI_AND_PROOFS.md).

## Console

Anneau global asynchrone de 65 536 octets (64 Kio), fil console, émission fractionnée par jeton, contre-pression et repli synchrone ; la borne de détection du fil muet est de 2 s (distincte du délai de confirmation). Les écritures synchrones restent utilisées au démarrage et pour certains contextes. Code : [`uart16550.rs`](../../src/drivers/serial/uart16550.rs).
