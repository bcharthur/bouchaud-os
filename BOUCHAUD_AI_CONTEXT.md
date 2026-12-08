# Reprendre Bouchaud OS · 4 décembre 2026

**Point de départ pour mardi 8 décembre.** Main publié `9549e5f1`, image active du dernier relevé `0d1be736` (slot A), précédent sain `cdb228a4` (B). L’intégration #397 est encore en revue. Les huit contrôles de santé du labo et les campagnes de navigation portent sur une image composée. [État structuré](docs/current/status.json) · [Registre et runs](docs/current/PR_EVIDENCE_REGISTER.md)

## Priorité immédiate de Claude

Claude a été interrompu pendant la **préparation de la qualification renforcée mimalloc à 10 ms**. Le worktree voisin `bo-purge` est sur `claude/perf-purge-10ms`, base `9549e5f1`, avec trois modifications suivies non commitées :

- `.github/workflows/ladybird-native-browser.yml` prépare les bras 0 et 10 ms. Son bilan prévu à 10 ms exige 24/24 en mémoire normale et 6/6 sous pression (invité 3 Gio). Ces nombres sont des critères de la préparation locale.
- `tools/ci/run_ladybird_memoire.sh` introduit le paramétrage mémoire du banc.
- `tools/ci/reliability/test_verdict_convergence_paliers.py` adapte le nombre de jobs attendus.

Au relevé, le workflow local appelle `tools/ci/c22_purge_bilan.py`, absent de cet arbre. Reprendre par la lecture du diff et du contrat C22. Le produit est à **0 ms**. La tête publiée #402 `e8dcd54e` avait déjà obtenu 6/6 à 10 ms sur le checkout CI `e01dc116`. L’essai distinct `d4e2c207` est publié sur `claude/essai-purge-10ms` et a démarré sur le Trigkey. Aucun de ces résultats ne clôt la campagne prolongée. [Job C22](https://github.com/bcharthur/bouchaud-os/actions/runs/47171220940/job/144538127384) · [Séries physiques](docs/current/PERF_LADYBIRD.md)

## Architecture à garder en tête

Bouchaud OS est un système x86_64 bare-metal écrit principalement en Rust. L’objectif est une machine interactive dont l’ordonnancement, les droits et la récupération sont observables sous charge. L’entrée commune est `src/main.rs`. Le bureau UEFI emprunte `src/platform/pc/stage2.rs`. Le noyau assure processus, pilotes, espaces virtuels et ordonnanceur. L’ABI native 1.8 à handles/IPC et le SDK C coexistent avec la compatibilité Linux pour les ports ELF. Les processus Ladybird et les services de santé/mise à jour vivent en ring 3. La politique A/B est dans `system/update-core`, le mécanisme dans `src/kernel/update`, les services dans `userland/services`. [Carte des chemins](docs/current/ARCHITECTURE_CURRENT.md)

## Travaux acquis et décisions ouvertes

1. **Main** a intégré #396 (laboratoire, ABI), #403 (stabilité SMP8 et précision non jouée si non mesurable), #404 (épisode Ready du détecteur), #406 (VMA, IPI ciblés, ICR xAPIC). Post-fusion : 8/9 workflows réussis. P13 KVM SMP4, bras off tour 2, P3 en échec, cause non attribuée. Conserver la règle du rang d’insertion, les acquittements avant restitution et les seuils existants.
2. **#397**, tête `25f7fae2`, reprend quinze PR fermées, dont le portage des tables vides. Son Integration refuse la tête faute de FULL par tag exact. Conserver l’invalidation en cas de détachement de table lors de la réconciliation avec #406. #398 (LAN et OTA), #399 (Atelier), #400 (Cranelift) et #401 (fil UEFI) ciblent #397. #402 cible #401 et conserve le vDSO UEFI. [Fabric](docs/current/FABRIC_STATUS.md)
3. **#405** trace les pertes console. **#407** réduit le P95 moyen périodique en KVM mais garde un échec dans chaque bras. L’état du cœur au pire réveil reste à relever, avant activation physique. [Limites](docs/current/KNOWN_LIMITATIONS.md)
4. **Web.** Sur `0d1be736`, GitHub 2/2, Wikipédia 3/3 après ICR, YouTube bloqué. Le coût noyau de WebContent diminue sans gain global démontré. Le crash multi-onglets LibJS reste sans cause. Cranelift a déjà tourné sur `8b67d10b`, le patch CSS local ne montre aucun gain. [Mesures](docs/current/PERF_LADYBIRD.md)
5. **Travaux locaux.** Le worktree `bouchaud-os` de Codex contient des modifications GPU, scripts et captures sur `55d2727e`. La tête GPU publiée est `2cf13411`. `bo-integ` conserve des artefacts C22 et de convergence, `bo-orph-main` les deux bras du témoin d’élection. Les outils du labo sont dans `~/.local/share/bouchaud-lab/outils` à `cec67be4`. Préserver ces arbres et les journaux.

## Reprendre en lecture seule

```bash
gh api repos/bcharthur/bouchaud-os/commits/main --jq .sha
gh pr list --state open --json number,headRefOid,baseRefName
git worktree list
git -C ../bo-purge --no-optional-locks status --short --branch
git -C ../bo-purge --no-optional-locks diff --stat
```

Sous `~/.local/share/bouchaud-lab/`, lire `etat.json`, puis `runs/20261204-011722-0d1be736a2dc/qualification.json`. Les rapports bruts restent locaux. Le réseau domestique relie le Trigkey en Ethernet au PC en Wi-Fi. Une nouvelle OTA écraserait le slot du précédent sain. Les règles permanentes régissent les opérations sur le matériel et toute fusion. [Consignes](CLAUDE.md) · [Journal du labo](docs/current/TRIGKEY_CAMPAIGN.md) · [Jalons](docs/current/ROADMAP_CURRENT.md)
