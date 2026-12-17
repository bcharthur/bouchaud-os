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

- Le Trigkey est devenu injoignable vers 00:05 sur `8fe27a41`, RustRover ouvert, pendant l'écriture de `~/.claude.json` dans le terminal de l'IDE. Cause inconnue : réseau seul ou système entier. Au retour, relire la boîte noire (`bouchaud-lab.py blackbox-relue`, puis `~/lab/q430/bbx.py`) et déployer `a7f2deb0`.
- `~/.claude.json` : sauvegarde `~/.claude.json.avant-onboarding` ; l'ajout de `hasCompletedOnboarding` n'est pas vérifié.
- Claude Code tourne en `--jitless` (W^X). Node 26 n'a pas de JIT compatible W^X. Accorder `JIT_RWX` à `/usr/lib/node/bin/node`, comme à Java, est une décision de sécurité laissée à Arthur (garde `verifie-wx.py`).
- #452 : seul `reveil-precis` est rouge (connu) ; fusion admin à autoriser. Ensuite : supprimer les 19 branches intégrées, rebaser #449, ouvrir la PR de cette branche. Branches non intégrées archivées en tags `archive/*`.
- Minecraft, 120 Hz : non commencés (voir le message de fin de nuit).
