# État au 4 décembre 2026

| Périmètre | Dernier constat vérifié |
|---|---|
| Code publié | `main@9549e5f17035a6b5d5e03f4826f2e5a9ae5e9f38` après #406. #396 a livré le laboratoire et l’ABI 1.8, #403 la politique SMP8 et #404 la confirmation d’une perte sur le même épisode prêt. |
| Candidats | #397 regroupe quinze anciennes PR fermées. #398–401 ciblent sa branche, #402 cible #401. #405 et #407 ciblent main. Les lignes du [registre](PR_EVIDENCE_REGISTER.md) donnent les têtes et checks. |
| Machine réelle | `0d1be736`, USB A/B, santé confirmée, précédent sain `cdb228a4`. La campagne de navigation sur cette image composée a son propre verdict. [Journal](TRIGKEY_CAMPAIGN.md) |
| Local | Qualification renforcée de mimalloc en préparation dans `bo-purge`, essai physique antérieur déjà tracé. Travaux GPU locaux à préserver. [Passation](../../BOUCHAUD_AI_CONTEXT.md) |
| Qualification globale | Les résultats post-fusion sont dans `current_observation.post_merge_runs`. La tête main n’a pas de qualification physique identifiée. [Instantané](status.json) |

Sur le push `9549e5f1`, **8 workflows sur 9 réussissent**. P13 échoue au banc `primitives / reveil-precis`. Au tour 2 du bras off, le P99 interactif est de 2977 µs contre 2797 µs en classe normale, le pire cas de 3081 contre 2822 µs. P3 est en `QUALIFIE_ECHEC`, 7 bras valides sur 8, verdict A/B `NON_CONVAINCANT`. La cause du retard reste ouverte. [Job P13 KVM SMP4](https://github.com/bcharthur/bouchaud-os/actions/runs/47293388253/job/144906997048)

Un verdict porte sur une propriété, un SHA, une plateforme et un protocole. Une mesure non qualifiante ou une étape non jouée conserve son statut. Les campagnes antérieures restent accessibles par SHA.

## Archive de diagnostic · SIGCHLD multi-fils (run 41648148378, `main@992e67e1`)

`p13-primitives-noyau / primitives / probes` : `SIGCHLD_MULTIFIL_ECHEC n=1` dans la passe TCG ; les trois passes KVM du même job sont 8/8.

- **Signature temporelle** : environ 14 s entre la sonde précédente et l'échec, contre environ 4 s pour une passe saine. Un cas a donc atteint sa borne de 10 s : un réveil SIGCHLD sans fils récoltable, ou aucun zombie publié.
- **Artefact** du run : illisible depuis la session (proxy 403 sur l'hôte de blobs).
- **Reproductions ciblées** sur le noyau exact `21fca026` : `tools/ci/run_sigchld_repetition.sh`. 30 exécutions isolées en SMP4, 30 sous `strace echecs` à chacun de SMP1, SMP2 et SMP4, et 5 rejeux du banc `run_os_primitives.sh` complet, soit **125 exécutions, 0 échec**.
- **Code relu** : zombie posé avant SIGCHLD sur les deux chemins (`exit_current`, `tue_processus`), récolte unique sous `PROCESS_TABLE`.
- **Hypothèse réfutée par l'occurrence 2** : un fil condamné qui mourrait sans décrémenter `threads`, et le processus ne deviendrait jamais zombie.
- **Occurrence 2** (`main@b3d4077`, job 131536326101, passe TCG ; les trois passes KVM sont vertes ; suivi dans **#311**) :
  - le cas fautif est `boucle` ;
  - le fil qui attend n'est réveillé qu'à 10 s, par la borne du test (`EINTR`), avec `sigchld_ms=-1` ;
  - l'enfant était pourtant **zombie et récoltable** (`waitpid=60`).
  - Ce qui manque est donc la **livraison de SIGCHLD au parent** quand l'un de ses fils tourne en boucle, sous TCG.
  - Même arbre vert au SHA 85cd1af. **Non résolu.**
- **Diagnostic ajouté** : `run_os_primitives.sh` publie désormais dans le journal du job le cas fautif, son réveil, et les sorties et morts des fils de la racine en échec. Une prochaine occurrence sera attribuable sans l'artefact.

Si ce même échec réapparaît sur la PR : **non prêt à fusionner** tant qu'il n'est pas classé.
