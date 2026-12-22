# Reprendre Bouchaud OS : guide pour une IA

À lire en premier, avec les règles permanentes de [CLAUDE.md](CLAUDE.md). Ce guide dit **comment on travaille ici**. L'état du projet est ailleurs : [ce qui marche](docs/current/STATUS_CURRENT.md), [ce qui manque](docs/current/KNOWN_LIMITATIONS.md), [la suite](docs/current/ROADMAP_CURRENT.md).

## Le projet en cinq phrases

Bouchaud OS a son propre noyau Rust x86_64, son bureau (Atelier) et le navigateur Ladybird. Il est installé sur un mini-PC réel, le **Trigkey** (Ryzen 7 5800H, écran 1080p). On développe sur le PC d'Arthur, sous WSL2. Chaque version part au Trigkey par le réseau, dans l'emplacement A ou B inactif, et la précédente reste en secours. Arthur décide ; plusieurs IA (Claude, Codex) codent, testent et documentent.

## Les rôles

- **Arthur** fixe les objectifs, regarde l'écran, autorise les fusions dans `main` et tout ce qui touche un disque physique.
- **L'IA** mène le chantier seule, jusqu'au bout : lire, coder, tester, publier la branche, essayer sur la machine, écrire la PR.
- **Une autre IA peut travailler en même temps.** On ne modifie ni sa branche ni son worktree. On repart de ses commits au lieu de refaire son travail.

## La boucle d'un changement

1. **Regarder avant d'écrire** : `git fetch`, têtes des branches, PR ouvertes, `git worktree list`. GitHub fait foi, pas une copie locale ni un document.
2. **Un chantier, une branche, un worktree** : `git worktree add ~/lab/<sujet> -b fix/<sujet> origin/main`.
3. **Trouver la cause** avec les journaux et preuves déjà conservés, avant de rejouer quoi que ce soit.
4. **Coder petit**, dans le fichier existant. Les parties calculables se testent sur l'hôte, sans matériel (`rustc --test fichier.rs`).
5. **Vérifier vite** : `cargo check`, tests hôte du fichier touché, gardes `tools/verifie-*.py`.
6. **Commiter et pousser**, puis passer à autre chose pendant que la CI tourne. On ne l'attend pas, on ne la surveille pas en boucle : on lit le résultat une fois, au jalon.
7. **Essayer sur le Trigkey** si le changement touche le matériel ou la fluidité.
8. **PR vers `main`** : ce qui change, ce qui est prouvé et à quel niveau, ce qui ne l'est pas.

## Dire la vérité sur une preuve

| Niveau | Ce que ça prouve |
|---|---|
| compilé | rien d'autre que la compilation |
| HOST | la logique, sur le PC |
| TCG / KVM | le système, dans l'émulateur |
| PHYSICAL | le Trigkey réel |

- Un résultat vaut pour **un commit et un niveau**. Une étape non jouée s'écrit `NOT_RUN`.
- Un vert obtenu dans d'autres conditions n'efface pas un échec antérieur : il faut la cause.
- On ne desserre jamais un seuil, un test ou une garde. Si une garde rougit, on corrige le code ; si la garde se trompe, on le démontre avant d'y toucher.
- Un compteur logiciel ne prouve pas ce que fait le matériel : on lit le matériel (compteur de trames de l'écran, borne écrite par le GPU). Ce qu'on voit à l'écran, c'est Arthur ou une photo qui le confirme.

## Le Trigkey, à distance

```bash
python3 tools/lab/bplab.py candidat <commit>             # construire et signer l'image
python3 tools/lab/bplab.py deployer <commit>             # l'envoyer, redémarrer, qualifier
python3 tools/lab/bplab.py direct                        # voir et piloter le bureau
python3 tools/lab/bplab.py etat                          # résumé
```

- Le diagnostic distant (**BRDP**) n'accepte qu'une session : jamais deux commandes en parallèle. Le flux d'image a son propre port.
- Un candidat qui ne confirme pas sa santé est abandonné : la machine revient seule à la version précédente.
- **Un pilote risqué s'essaie par étapes**, sur commande du labo, jamais au démarrage : lecture seule, répétition à blanc, essai avec retour automatique, puis mise en service. `src/platform/pc/chien_fch.rs` arme le chien de garde du chipset, qui redémarre une machine figée. Exemples à suivre : `dcn_mode.rs` et `gpu/amd/sdma.rs`.
- Les secrets du labo vivent hors du dépôt, dans `~/.config/bouchaud-lab/`. On n'en affiche et n'en publie aucun.

Détail : [laboratoire physique](docs/current/PHYSICAL_LAB.md).

## Pièges connus

- `rustc` et `cargo` se lancent depuis le worktree : la version est épinglée par `rust-toolchain.toml`.
- La construction d'une image refuse un arbre non commité, et une partition A ou B a une taille fixe (107 Mio).
- `verifie-stability-hid-browser.py` rougit tant que `src/net/` a des changements non commités.
- La preuve locale des réveils SMP8 dépend de l'état de Windows : voir `regime_hote` dans [CI et preuves](docs/current/CI_AND_PROOFS.md).
- Le noyau est compilé sans flottants matériels. L'AVX2 passe par de l'assembleur explicite ; l'état étendu de chaque tâche est sauvegardé.

## Écrire et documenter

- Code, commits et documents en français simple. Un document par sujet, mis à jour dans la PR du code ; pas de rapport général de plus.
- Un code repris d'ailleurs garde sa source et sa licence. On peut lire un pilote GPL pour connaître un registre, pas en copier le code.
- En fin de session : ce qui est fait, les SHA, le niveau de preuve, ce qui bloque, la prochaine action. Dans la PR, ou dans `docs/handoffs/`.

## Avant de fermer

- Une branche fusionnée se supprime. Une branche non fusionnée se garde, ou se ferme avec l'accord d'Arthur.
- `main` ne reçoit rien sans l'accord d'Arthur et sans les quatre contrôles verts : `fast-gate`, `integration-gate`, `reliability-gate`, `non-regression-gate`.
- Le 22 décembre 2026, Arthur a autorisé à passer outre cette CI, trop longue pour donner un résultat complet et à retravailler. La PR dit alors ce qui n'a pas été joué. Cette autorisation se redemande à chaque nouveau chantier.
