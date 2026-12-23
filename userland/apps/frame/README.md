# Le fond d'écran, joué par frame-rust

Le fond du bureau est dessiné par [frame-rust](https://github.com/aliumutidiz/frame-rust) (GPL-3.0-only), au commit fixé dans `construit.sh`. `frame-fond` est le programme ring 3 qui le relie au bureau : il charge une scène au format Wallpaper Engine, la dessine par la carte graphique (OpenGL) et livre l'image dans la surface partagée que le bureau lui donne.

**Licence.** Ce dossier et le binaire `frame-fond` sont sous GPL-3.0-only, comme frame-rust. Ils forment un programme séparé, qui ne parle au reste de Bouchaud OS que par un canal et une mémoire partagée. Le reste du dépôt garde sa licence.

**Changements apportés à frame-rust** (`construit.sh`) : OpenGL au lieu de Vulkan, que Bouchaud OS n'a pas encore ; Pango retiré (il ne sert qu'au fond « Musique »).

**Les scènes.** `scene/` est originale. Pour jouer les vôtres, posez leurs dossiers (avec `project.json`) dans `/home/atelier/Fonds` : l'une d'elles est tirée à chaque démarrage. frame-rust ne livre aucune scène ; celles du Workshop appartiennent à leurs auteurs, et beaucoup demandent les fichiers de Wallpaper Engine.

Sans carte graphique, ou si ce programme s'arrête, le bureau garde le fond qu'il calcule lui-même.
