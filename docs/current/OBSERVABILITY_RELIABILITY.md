# Observabilité et fiabilité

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

## Contrat de preuve

Conserver le premier échec, le SHA source, le checkout exécuté, le scénario, l’accélérateur et les artefacts. Un rejeu vert n’attribue pas la cause du rouge. Distinguer CPU du fil console, coût global QEMU, attente producteur, délai de drainage et latence interactive. #389 réduit certaines attentes et le coût de vidange mais les essais sous latence injectée montrent aussi des retards d’émission accrus ; C22 reste non qualifié. #386 FULL reste non qualifié malgré des campagnes ciblées vertes. Voir [FABRIC_STATUS.md](FABRIC_STATUS.md) et [CI_AND_PROOFS.md](CI_AND_PROOFS.md).
