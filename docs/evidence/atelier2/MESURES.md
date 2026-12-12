# Atelier 2 — mesures et qualification (PR #416)

Niveau de preuve : **HOST** + **TCG** (QEMU sans KVM, 2 vCPU). Aucune mesure PHYSICAL. Référence « avant » = `origine/main` (5ad0333e), « après » = tête de la branche. Les deux comparent des bureaux différents (l'« après » ajoute flou, widget, thèmes) : le coût du verre est donc visible dans les phases actives.

## Bureau immobile (60 s, aucune interaction) — `[GUI-COMPOSITOR]`
| | avant | après |
|---|---|---|
| trames composées / 60 s | 55 | 3 (−95 %) |
| dont « horloge seule » | 54 | 2 |
| réveils / 60 s | 56 | 38 |
Cause : l'horloge à la seconde recomposait la barre alors qu'elle n'affiche que HH:MM. Le réveil suit désormais la minute et un contrôle du lien (1,5 s, sous le seuil de 2 s du chien de garde) qui ne compose que si la signature (minute, lien) change.

## Banc `tools/ci/banc_atelier.py` (TCG ; µs par trame composée)
| phase | avant p50 / p95 / moy | après p50 / p95 / moy |
|---|---|---|
| bureau_vide | 265 / 850 / 334 | 257 / 624 / 522 |
| ouverture | 994 / 21991 / 4669 | 8086 / 45774 / 11634 |
| fermeture | 997 / 19838 / 7017 | 4522 / 38909 / 10189 |
| survol | 625 / 6883 / 1156 | 660 / 12583 / 1624 |
| déplacement | 10220 / 12588 / 9432 | 11646 / 17464 / 11444 |
| redimensionnement | 299 / 6368 / 841 | 6959 / 15312 / 7719 |
Lecture honnête : tout dégât qui touche une plaque de verre recompose la plaque entière puis la floute (flou réduit 4×, `atelier/flou.rs`). Sous TCG c'est un surcoût net en ouverture/redimensionnement ; il n'est pas mesuré sur matériel. Pistes non faites : cache du flou quand l'arrière-plan est inchangé, marge de recomposition réduite.

## Navigateur
`BouchaudChrome.h` : l'indicateur de chargement ne repeint et ne publie plus que sa bande (2 lignes × largeur du champ ≈ 2 000 px) au lieu de la barre + onglets (≈ 84 000 px), à cadence inchangée (15 fps). **Le C++ de `BouchaudChrome.h` n'a PAS été compilé ni exécuté** (Navigateur non disponible ici) ; seul `BouchaudChargement.h` est compilé et testé sur l'hôte (`test_chargement.cpp`). Les 576 rendus n'ont pas été reproduits : le 15,6/s observé correspond exactement au tic de chargement actif (1/4 de 60 Hz), donc à un chargement resté actif ; la cause de cet état persistant (fin de chargement jamais notifiée ?) reste à établir sur Trigkey avec `[LB:LOAD]` et `M11_RENDER_STATS` (nouveau champ `chargement=`). Ce correctif réduit le coût, pas la cause.

## vibe-fs (branche `claude/vibe-fs`, non modifiée, non fusionnée ici)
HOST : suites amont 35 tests + banc d'adaptation 10 tests OK. TCG : `tools/ci/run_vibefs.sh` → `VIBEFS_QEMU_OK redemarrage=1 hors_partition=0 temoin_intact=1`. PHYSICAL : NOT_RUN.

## Tests exécutés
tous `tools/gui/test_*.rs` (test_atelier 95/95, test_degats, test_reveil 25/25, test_rendu, test_transitions, test_scene…), `flou.rs` 5/5, C++ `test_chargement`/`test_degat`/`test_calques`/`test_tampons`/`test_zoom`/`test_url`/`test_nom_fichier`, gardes d'architecture 218/218, `CI_POLICY_OK`, `cargo bootimage`, banc atelier `BANC_ATELIER_OK`.

## Réglages réels : volume et luminosité (centre de contrôle)
- Volume : amplificateur de sortie du codec HDA (mixeur maître pour l'AC'97), commande shell `volume`, curseur + sourdine dans le centre. Preuve TCG : `tools/ci/run_hda.sh` joue 880 Hz à 100 % puis 20 % ; la crête du WAV passe de 8191 à 1542 (×5,3). Clic sur le curseur dans le bureau : `BOUCHAUD_ATELIER_REGLAGE volume=25` (capture `centre_volume_luminosite.png`).
- Luminosité : **logicielle** (voile noir translucide 0–80 %, calque `Voile`) — aucun rétroéclairage ni DDC/CI n'est piloté. Ne couvre pas un contenu composé par le GPU virtio. Capture : même image.
- Wi-Fi, Bluetooth : **aucun pilote**, donc aucun interrupteur : le centre l'indique.

## Cache du flou (arrière-plans inchangés) — TCG, µs par trame composée
| phase | avant (main) p50 / moy | flou sans cache p50 / moy | **flou + cache** p50 / moy |
|---|---|---|---|
| ouverture | 994 / 4669 | 8086 / 11634 | **3532 / 8753** |
| fermeture | 997 / 7017 | 4522 / 10189 | **2308 / 9465** |
| redimensionnement | 299 / 841 | 6959 / 7719 | **5325 / 5931** |
| bureau_vide | 265 / 334 | 257 / 522 | 282 / 415 |
Le cache (empreinte de la grille réduite de l'arrière-plan, `atelier/flou.rs`) a servi 144 fois pour 32 recalculs sur la session du banc (`[GUI-FLOU]`). Le surcoût du verre sous TCG reste net face à `main` ; ces chiffres ne sont **pas** des gains physiques (Trigkey NOT_RUN).

## Corrections CI du commit 45ba588f
- Clippy `never_loop` : une boucle `for` sur un `Option` dans le clic du dock → `if let`.
- Bancs Trigkey A/B et Navigateur natif (« le menu Démarrer ne s'ouvre pas ») : le noyau journalisait la géométrie de la cellule Applications avec `wins.len()` alors que le dock compte les fenêtres **non épinglées** (le Terminal, DOOM-épinglé exclus) ; une fenêtre épinglée décalait donc la cible. La journalisation utilise maintenant `window::fenetres_autres`. Vérifié sous QEMU BIOS : avec Terminal et Calculatrice ouverts, le clic sur la cellule journalisée ouvre le menu (`BOUCHAUD_ATELIER_MENU_LIGNE`). Les deux jobs UEFI n'ont pas été rejoués localement (image A/B + OVMF).
- P13 `VIRTIO_GPU_IRQ_PANNES_BANC_ECHEC` : ce banc déclenche ses pannes au fil des présentations ; le bureau immobile n'en émet plus qu'une par minute (comportement voulu). Le banc demande désormais la cadence à la seconde (`BO_ATELIER_DIAGNOSTIC=1`) sans changer une assertion. Rejoué localement avec le noyau `banc-virtio-gpu-irq-pannes` : `VIRTIO_GPU_IRQ_PANNES_BANC_OK` (11 contrôles).
