# vibe-fs -- provenance

| | |
|---|---|
| Composant | `vibe-fs`, le systeme de fichiers persistant de vibeOS |
| Depot amont | <https://github.com/DimitriFourny/vibeOS> |
| Revision | `95012b38d239eb24bb902412b7308bf8873d0edc` |
| Chemin amont | `libs/fs` |
| Licence | MIT, Copyright (c) 2026 DimitriFourny (`LICENSE`, copie aussi dans `THIRD_PARTY_LICENSES/vibeos-MIT.txt`) |
| Importe le | 2026-12-08 (BOUCHAUD_VIBEFS_V1) |

## Ce qui est copie

`src/`, `tests/`, `examples/` et `Cargo.toml` de `libs/fs`, plus le `LICENSE` de
la racine du depot amont. Aucun fichier source n'est modifie :
`diff -r <vibeOS>/libs/fs third_party/vibeos/fs` ne montre que `Cargo.toml`,
`LICENSE` et ce fichier.

## Modifications

`Cargo.toml` seulement :

- `version.workspace = true` / `edition.workspace = true` remplaces par les
  valeurs du `[workspace.package]` amont (`0.1.0`, `2024`) : le crate n'est plus
  dans l'espace de travail de vibeOS ;
- `license = "MIT"` ajoute ;
- table `[workspace]` vide : le crate est un paquet autonome (tests hote).

## Ce que Bouchaud ajoute, hors de ce repertoire

- `src/fs/vibefs/borne.rs` : le volume borne a une partition (implemente
  `vibe_fs::BlockDevice`), la regle « pas de montage en ecriture sans vidange
  reelle », le choix de la partition par son type GPT ;
- `src/fs/vibefs/mod.rs` : disque de la couche bloc, horloge du noyau,
  commande `vibefs` du shell ;
- `tools/fs/vibefs-hote` : banc hote de l'adaptation ;
- `tools/ci/run_vibefs.sh` : banc QEMU (disque NVMe virtuel, redemarrage).

## Mettre a jour

Recopier `libs/fs` d'une nouvelle revision, reappliquer les trois changements de
`Cargo.toml`, mettre a jour la revision ci-dessus, puis rejouer
`tools/ci/run_host_tests.sh` (suites amont + banc hote) et `tools/ci/run_vibefs.sh`.
