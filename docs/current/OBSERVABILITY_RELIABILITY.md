# Observabilité et fiabilité

**4 décembre.** #397 reprend les anciennes expériences #389 et #386 détaillées ci-dessous. #405 ajoute le comptage et la publication ordonnée des pertes du tampon différé. Pour la télémétrie de la machine en Ethernet et l’auditeur noyau, voir le [laboratoire](PHYSICAL_LAB.md) et les [huit contrôles](TRIGKEY_CAMPAIGN.md).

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

## Console intégrée et candidat
Main : anneau global asynchrone de 65 536 octets (64 Kio), fil console, émission fractionnée par jeton, contre-pression et repli synchrone ; la borne de détection du fil muet est de 2 s (distincte du délai de confirmation). Les écritures synchrones restent utilisées au démarrage et pour certains contextes. #389 augmente l'anneau à 512 Kio et modifie les sections critiques et le drainage, sans qualification C22 acquise. Les deux capacités sont des constantes du code, non des mesures de débit. Sources : [`src/drivers/serial/uart16550.rs`](https://github.com/bcharthur/bouchaud-os/blob/11c5b17ebc2d1e9ee0cf3d1851452e938bb2ea6f/src/drivers/serial/uart16550.rs), [UART candidat #389](https://github.com/bcharthur/bouchaud-os/blob/348446ab61b341aafd35b5a239e9f16e0939d5d1/src/drivers/serial/uart16550.rs).
