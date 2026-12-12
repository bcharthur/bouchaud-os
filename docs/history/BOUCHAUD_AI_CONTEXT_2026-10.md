> **ARCHIVE.** Version deplacee depuis la racine le 2026-11-04. Elle decrit le projet a sa date ; l'etat courant est dans [`docs/current/`](../current/README.md).

# Bouchaud OS — contexte de référence pour humain ou IA

> **ETAT ACTUEL, 19 OCTOBRE 2026 :** lire [P13_CLOSEOUT_2026-10-19.md](../historique/notes/P13_CLOSEOUT_2026-10-19.md), puis [STATUS_CURRENT](../current/STATUS_CURRENT.md). Les tableaux du 8 octobre ci-dessous sont historiques. Cinq workflows verts sur `f5692b7`, mais P13 STRICT KVM **NON_QUALIFIANT** / **NON_CONCLUANT**; gel global SMP8 deja diagnostique/corrige en QEMU, pas de nouveau travail a faire sur ces sondes. `main` intact, PR #226 en brouillon.



> **Mise à jour du 13 octobre 2026 : lire d'abord
> [le handoff actif](../historique/notes/HANDOFF_CLAUDE_ACTIVE.md)**, puis
> [l'audit de stabilité](../historique/notes/AUDIT_STABILITY_2026-10-13.md) et
> [le registre P1→P19](../historique/notes/P_LOTS_REGISTER.md). Le reste de ce
> fichier décrit le HEAD `3658af04` du 8 octobre.


**Branche :** `claude/ladybird-observability-performance`  
**HEAD technique testé :** `3658af04f05e04edf732cc086ddc890faaf88c52`  
**Navigateur upstream :** `cdfe5f858eb5fc64a8d9d3fcc247d71b03fbd1f6`  
**Référence physique :** TRIGKEY Speed S5  
**Date :** 2026-10-08

Ce fichier est le point d'entrée recommandé.

**Reprise du 8 octobre 2026 : lire d'abord [le handoff Codex](../historique/notes/HANDOFF_CODEX_2026-10-08.md).**
Le commit ajoutant ce handoff est documentaire. La campagne du HEAD technique ci-dessus est terminée et rouge :
Compositor réellement remplacé sur le bras KVM A, croissance RSS du WebContent principal, et preuve de pile
os-primitives corrompue par l'entrelacement série. Les deux répétitions mémoire prouvent chacune 20/20 swaps.
P2/P9 et P13 restent ouverts. P10 est inchangé. Aucun essai physique.
Les diagnostics mémoire préparés mais non publiés comme code sont conservés dans le patch joint au handoff.

## Hiérarchie de vérité

1. code du HEAD courant ;
2. logs et CI du même HEAD ;
3. `docs/current/STATUS_CURRENT.md` ;
4. `docs/historique/notes/P1_P13_CURRENT.md` ;
5. documentation détaillée existante ;
6. notes historiques.

Les anciennes documentations de plateforme non utilisées ne sont pas des
sources autoritatives de la trajectoire actuelle.

## État global

```text
CI Fast                     SUCCESS
Reliability V3              SUCCESS
Integration                 SUCCESS
os-primitives               FAILURE (preuve de pile série corrompue)

Ladybird build              SUCCESS
BrowserHost smoke           SUCCESS
cache + SQL                 SUCCESS
WPT                         SUCCESS
sites réels                 SUCCESS
robustesse                  SUCCESS
crash services              SUCCESS
ordre Worker                SUCCESS
piège Compositor            SUCCESS
performance                 SUCCESS
endurance TCG 10 min        SUCCESS
endurance KVM 20 min        SUCCESS

mémoire onglets             FAILURE (20/20 swaps x2, RSS WebContent en croissance)
endurance KVM A/B           FAILURE (Compositor PID 18 remplacé par PID 28)
convergence P13             FAILURE
```

## Matériel

La référence physique actuelle est la **TRIGKEY Speed S5 mesurée par Bouchaud
OS**.

## Navigateur

Le produit peut être appelé **Bouchaud Navigateur**. Son moteur dérive de
Ladybird. Les notices et licences du moteur restent explicites.

## Lire ensuite

1. `docs/current/STATUS_CURRENT.md`
2. `docs/historique/notes/P1_P13_CURRENT.md`
3. `docs/current/ARCHITECTURE_CURRENT.md`
4. `docs/current/TRIGKEY_REFERENCE.md`
5. `docs/current/BOUCHAUD_NAVIGATEUR.md`
6. `docs/current/CI_AND_PROOFS.md`
7. `docs/current/HISTORY_AND_DECISIONS.md`
8. `docs/current/ROADMAP_CURRENT.md`
9. `docs/current/KNOWN_LIMITATIONS.md`

## Règles de reprise

- pas de reset/clean destructif ;
- préférer un worktree séparé ;
- toujours relever branche, HEAD et état Git ;
- STATIC ≠ HOST ≠ QEMU-TCG ≠ QEMU-KVM ≠ PHYSICAL ;
- pas de faux vert ;
- pas de relâchement de budget sans preuve ;
- pas de confusion entre périphérique virtuel et matériel physique.
