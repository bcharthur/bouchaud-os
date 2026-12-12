# Passation 2026-12-09 — consolidation, candidat physique

Branche `claude/atelier2-nocturne-20261209` (PR #416). Référence verte logicielle : `25a45db` (inchangée).

## Fait, avec le niveau de preuve réellement atteint (aucun niveau PHYSICAL)

| Sujet | Niveau | Preuve |
|---|---|---|
| CI Integration : `APT_SOURCE_UBUNTU_ABSENTE` | corrigé, **non rejoué sur le runner** | `tools/ci/apt-installe-ubuntu.sh` reconstruit des sources Ubuntu signées (archives officielles, `Signed-By` du trousseau) quand `ubuntu.sources` manque ; essayé ici avec `APT_UBUNTU_SOURCES=/nonexistent` |
| Partage CPU pondéré | **TCG** (sonde utilisateur) + HOST | `tools/ci/run_partage_cpu.sh` : un cœur, nice 0/5/10 → 69,2/23,0/7,8 % (attendu 69,7/22,8/7,5) ; image antérieure : 33/33/33 %. La sonde a révélé et fait corriger un vrai défaut (la courante était toujours évincée au tic). **Multi-cœur : conformité aux poids NON JUGÉE** (l'équilibrage entre cœurs ne pèse pas par poids) |
| `kreclaimd` | **TCG** (sonde utilisateur) | `tools/ci/run_pression_memoire.sh` : cache 96 Mio rempli, 176 Mio anonymes sur 192 Mio ; 2 campagnes, 12 855 pages rendues ; témoin retardé ≤ 28 ms ; mémoire rendue. `MemAvailable` compte désormais le cache récupérable |
| Navigateur avec le nouvel ordonnanceur | **TCG** | `run_ladybird_browser_host.sh` sur l'artefact CI (entrées `66bf0704`) : `LADYBIRD_BROWSER_HOST_OK`, HOST_SMOKE_OK à T+34 s contre T+31 s pour l'image antérieure (une passe chacune : écart non qualifié) |
| Curseur matériel virtio-gpu | **TCG** (VM seulement ; sans effet sur le GOP du Trigkey) | banc scanout vert avec passe curseur |
| Image Trigkey A/B | **BUILD_ONLY + QEMU/OVMF** | `build_trigkey_ab_image.sh` (profil production) à `84d1238e58ff` ; `TRIGKEY_QEMU_BOOT_OK` ; firmwares Wi-Fi/BT inclus ; **sans Ladybird** (artefact CI de ce commit absent) |
| Wi-Fi AX200 | compilé + HOST (firmware et AP **simulés**) | init → config → NVM/MAC → `wifi scan` → `wifi connecte SSID [mdp]` (ouvert / WPA2-PSK, CCMP) → données par la façade `e1000` (DHCP automatique à la montée du lien). Tailles des commandes vérifiées sur `if_iwxreg.h` compilé en C. Relevé des tables d'erreurs du firmware à chaque échec. **Jamais exécuté sur la carte** |
| Bluetooth | compilé + HOST | voir `WIFI_BT_QUALIFICATION.md` ; jamais exécuté sur matériel |

## Qualification physique unique

`tools/lab/candidat-wsl.sh [COMMIT] [--depose] [--repetition-qemu]` (WSL/Ubuntu) enchaîne paquets signés, firmwares, artefact Ladybird lié aux entrées de build, `bplab image`, dépôt optionnel. Sur le Trigkey : `source /etc/bouchaud/qualification-physique.sh`, puis `python3 tools/lab/lit_qualification.py fichier.txt` (PASS/FAIL/NOT_RUN ; sans trace = NOT_RUN).

## Blocages et prochaine action

- Le candidat LAB complet exige l'artefact Ladybird natif de CI **de ce commit** (job `ladybird-native-browser`, annulé par les pushs successifs) : laisser CI terminer sans nouveau push, puis lancer `candidat-wsl.sh`.
- Aucun dépôt `bplab file ajoute`, déploiement, redémarrage ni écriture de disque n'a été fait.
- Wi-Fi non écrit : WPA3/SAE, 802.11n/ac/ax (débits historiques seulement), économie d'énergie, itinérance, reconnexion automatique, interruptions (scrutation).
- Non fait : preuves KVM/physique des Fabrics (critères de `FABRIC_STATUS.md`), équilibrage multi-cœur pondéré, pages énormes, swap.
