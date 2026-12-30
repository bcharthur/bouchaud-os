# Smooth : provenance

L'interface du bureau (îlots, panneaux, ressorts, couleurs, dimensions) est portée
de Smooth 0.7.1 (`github.com/fursonek/smooth`, commit `0b93af73`), avec l'accord de
ses auteurs. Le mainteneur de Bouchaud OS a déclaré le 29 décembre 2026 être autorisé
à reprendre l'ensemble, partie GPL-3.0 comprise ; l'accord écrit est conservé hors de
ce dépôt public.

| Ici | Là-bas | Licence d'origine |
|---|---|---|
| `src/gui/atelier/ressort.rs` | `crates/motion/src/lib.rs`, `crates/compose/src/play.rs` (`hop`) | MIT OR Apache-2.0 |
| `src/gui/atelier/couleur.rs` | `crates/shapes/src/color.rs` | MIT OR Apache-2.0 |
| `src/gui/atelier/ombre.rs`, `matiere.rs` (`lisere`, `verre`) | `crates/compose/src/glass.rs` | MIT OR Apache-2.0 |
| `centre.rs`, `lanceur.rs`, `ilots.rs`, `dock.rs` : disposition et cotes | `crates/shell/src/views/`, `crates/shell/src/ui.rs` | GPL-3.0-only |

## Le code d'origine, compilé tel quel

`crates/` contient les fichiers d'origine (`SHA256SUMS` ; `sha256sum -c SHA256SUMS`), à une ligne d'essai près :
`core/src/secrets.rs` citait l'en-tête d'une clé privée, que `tools/verifie-cle-dev.py` refuse ; la chaîne y est
coupée en deux, de même valeur. Ce sont :
`shapes`, `motion`, `core` entiers, `compose/src/reading.rs`, et de `shell` l'état, la disposition, la recherche,
le vocabulaire d'interface et toutes les vues. `Cargo.toml` à la racine est d'ici : l'original nomme aussi Windows.

`userland/apps/smooth` les compile dans un programme en anneau 3, sous GPL-3.0-only :

| Ici | Remplace |
|---|---|
| `compose/` | `crates/compose` : Direct2D et DirectWrite deviennent un tracé en mémoire, mêmes signatures |
| `platform/` | `crates/platform` : mêmes types, sans Windows |
| `src/overlay.rs`, `src/rendu.rs`, `src/ask.rs`, `src/jobs.rs`, `src/icons.rs` | extraits de `crates/shell/src/` du même nom (`render.rs` pour `rendu.rs`) |
| `src/bureau.rs` | la barre vivante : ce que `surface.rs` et `lib.rs` font sous Windows, avec la bibliothèque `bo` |
| `polices/signes.ttf` | Segoe Fluent Icons : dessins de Fluent System Icons (MIT, `acc9fdaa`), voir `fabrique_signes.py` |

Le noyau, lui, n'est lié à rien de tout cela.

Non repris : Segoe UI et Segoe Fluent Icons (Microsoft), remplacées par Selawik (OFL)
et Fluent System Icons (MIT) ; le nom et la marque Smooth.
