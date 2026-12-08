# Dépendances et licences

Inventaire à jour (crates Rust, Ladybird et ses dépendances, userland, assets Atelier) : [`THIRD_PARTY_NOTICES.md`](../../THIRD_PARTY_NOTICES.md). Textes intégraux : [`THIRD_PARTY_LICENSES/`](../../THIRD_PARTY_LICENSES/). Licence du code du dépôt : MIT OR Apache-2.0 ([`LICENSE`](../../LICENSE)).

Le système de fichiers `vibefs` est le crate `vibe-fs` de vibeOS (MIT,
Copyright (c) 2026 DimitriFourny), importé sans modification de code dans
`third_party/vibeos/fs` : dépôt, révision, chemin et modifications dans
[`third_party/vibeos/fs/PROVENANCE.md`](../../third_party/vibeos/fs/PROVENANCE.md) ;
l'adaptation Bouchaud est dans `src/fs/vibefs/`.

Bouchaud Navigateur dérive de Ladybird, sous BSD 2-Clause au snapshot concerné.
D'autres dépendances peuvent inclure Skia, ICU, OpenSSL, HarfBuzz, FreeType et
d'autres bibliothèques.

Règles :
- conserver notices et copyrights ;
- documenter les dépendances ;
- épingler les versions importantes ;
- distinguer build et runtime ;
- ne pas présenter un moteur tiers comme from scratch.
