# Passation — nuit du 17 au 18 décembre 2026

Branche `fix/nuit-reseau-fond-vivant` (basée sur #452, PR vers `main` après sa fusion).

| SHA | Contenu | Niveau |
|---|---|---|
| `3140d787` | memfd creux (WebAssembly de Ladybird compilé, captcha 5–20 s au lieu de 1–4 min) | PHYSICAL |
| `1b57baba` | `F_GETFL` rend le mode d'ouverture | TCG (shm-probe 36/36) |
| `66e9416c`, `db92ac4e` | RTL8168h : FIFO réglées comme Linux, anneau TX 64, `TxPoll` reposé, DMA figé relevé (MAC seul) ; BRDP `blackbox lit` | PHYSICAL `db92ac4e` (qualifié, lien 1 Gb/s) ; reprise jamais déclenchée en réel |
| `9a312bb3`, `bcbe22d8`, `8fe27a41` | Fond vivant (Soie ondule, suit la souris), sans couture de grille | PHYSICAL `8fe27a41` ; 15 im/s au calme, ~13 ms/image |
| `ff8f89ba` | `docs/current/FONCTIONNEMENT.md` (OSI, pilotes, services, entrées/sorties) | — |
| `a7f2deb0` | Réception figée par `RxFIFOOver` relevée sans trafic sortant ; `NODE_COMPILE_CACHE` dans le lanceur `claude` | compilé + gardes ; `NOT_RUN` sur le Trigkey |

## Cause de la coupure réseau du 17 (boîte noire relue par `blackbox lit`)

À t=386,2 s, émission et réception s'arrêtent au même instant ; `RxFIFOOver` en continu, 64 descripteurs RX libres, rien jusqu'au redémarrage. Aucun verrou ne manquait.

## Ouvert

- « Injoignable » depuis 00:05 : boîte noire relue au redémarrage de 08:27 (démarrage `20261217235626368`, 8 h 31, aucun fatal). Jusqu'à la dernière seconde, lien 1 Gb/s, RX et TX progressent (≈185 trames/s reçues, ≈370 émises, 16,8 Go émis depuis le boot), `isr_rx_fifo_over=0`, aucune réparation : la carte n'était pas figée. Le Trigkey ne répond pas au ping alors que BRDP répond (constaté le 18 à 08:30) : la veille par ping n'était pas une preuve. Ce qui a coupé l'accès de 00:05 reste à établir (veiller par connexion TCP 2222, pas par ping).
- `~/.claude.json` : sauvegarde `~/.claude.json.avant-onboarding` ; l'ajout de `hasCompletedOnboarding` n'est pas vérifié.
- Claude Code tourne en `--jitless` (W^X). Node 26 n'a pas de JIT compatible W^X. Accorder `JIT_RWX` à `/usr/lib/node/bin/node`, comme à Java, est une décision de sécurité laissée à Arthur (garde `verifie-wx.py`).
- #452 : seul `reveil-precis` est rouge (connu) ; fusion admin à autoriser. Ensuite : supprimer les 19 branches intégrées, rebaser #449, ouvrir la PR de cette branche. Branches non intégrées archivées en tags `archive/*`.
- Minecraft, 120 Hz : non commencés (voir le message de fin de nuit).
