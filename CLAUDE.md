# Bouchaud OS — consignes permanentes

GitHub (`bcharthur/bouchaud-os`) est la Golden Source : têtes, PR et checks font foi, pas une copie locale ni un document.

## Priorités
- Priorité absolue au développement fonctionnel et à la livraison. Simplicité architecturale et maintenabilité humaine avant tout.
- Refactoriser l'existant plutôt que créer des générations `vN`/`-v2` parallèles de fichiers ou d'infrastructures.
- Sortir progressivement du ring 0 tout composant qui n'exige pas de privilège noyau.
- Pas d'infrastructure documentaire disproportionnée : un document par sujet, mis à jour plutôt que dupliqué.

## CI et quotas
- Ne jamais attendre passivement une CI longue, ni boucler en polling sur un workflow (`gh run watch`, `sleep` + `gh run view` répétés…).
- Valider localement et vite avant commit/push (tests hôte ciblés, `cargo check`, gardes `tools/verifie-*.py` touchées), puis pousser et passer à un autre chantier.
- Pendant une qualification, avancer sur un chantier indépendant dans un worktree séparé (`git worktree add`).
- Regrouper les qualifications longues (QEMU complet, Trigkey) aux vrais jalons d'intégration ; lire le résultat une fois, au jalon.

## Interdits
- Ne jamais fusionner sur `main` sans autorisation explicite d'Arthur. Travailler sur branche + PR.
- Ne jamais force-push, `reset --hard` partagé, `clean -fdx`, ni supprimer des branches ou artefacts d'autrui.
- Ne jamais affaiblir une assertion, un test, une garde ou un mécanisme de sécurité pour obtenir du vert.
- Ne jamais publier un secret : clés de signature (production ou LAB), `BOUCHAUD_DEBUG_TOKEN`. Les secrets LAB vivent hors dépôt (`~/.config/bouchaud-lab/`, mode 0600) ; seules les moitiés publiques entrent dans le dépôt.
- Ne jamais écrire sur un disque physique (clé USB, NVMe, `dd`, `installe_ssd.py --execute`) sans autorisation explicite. Le NVMe interne du Trigkey est intouchable ; `installer --go --ecrase` ne sert jamais sur le Trigkey.

## Niveaux de preuve
Ne jamais confondre : **implémenté** → **compilé** → **HOST** (tests hôte) → **TCG/KVM** (QEMU) → **PHYSICAL** (Trigkey réel). Une fonctionnalité n'est annoncée qu'au niveau réellement obtenu, au SHA exact ; une étape non jouée est `NOT_RUN`, jamais `PASS`.

## Passation
En fin de session ou de jalon : une passation courte dans la PR ou `docs/handoffs/` — ce qui est réellement fait, SHA publiés, niveau de preuve atteint, blocages et prochaine action. Pas de récit.

## Repères non évidents
- Toolchain épinglée par `rust-toolchain.toml` (nightly + `rust-src`, cibles `x86_64-unknown-uefi` et JSON de `targets/`).
- `tools/release/build_trigkey_ab_image.sh` refuse un arbre sale : committer avant de construire une image.
- Mise à jour A/B : politique dans `system/update-core` (no_std), mécanisme dans `src/kernel/update`, installation par `updated` (ring 3), téléchargement par `bo-ota` (ring 3). Conception : `docs/current/UPDATE_RECOVERY.md`.
- Laboratoire physique (Trigkey) : `tools/lab/` et `docs/current/PHYSICAL_LAB.md`.
