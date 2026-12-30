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

Rien n'est lié à Smooth ni compilé depuis ses sources : le code d'origine pilote
Windows, celui d'ici est réécrit pour ce noyau. Une ligne reprise du dossier
`crates/shell` garde sa licence ; elle doit alors être nommée dans ce tableau.

Non repris : Segoe UI et Segoe Fluent Icons (Microsoft), remplacées par Selawik (OFL)
et Fluent System Icons (MIT) ; le nom et la marque Smooth.
