# Listes du bloqueur de publicité

| Fichier | Source | Licence |
|---|---|---|
| `easylist.txt.gz` | <https://easylist.to/easylist/easylist.txt> | GPL-3.0+ ou CC BY-SA 3.0+ |
| `liste_fr.txt.gz` | <https://github.com/easylist/listefr> | CC BY-SA 3.0 |

Copies non modifiées du 22 décembre 2026, décompressées à la construction dans `/usr/share/ladybird/blocage/`. Le moteur est celui de Ladybird (`adblock`, Rust). Pour les renouveler : télécharger, `gzip -9n`, reconstruire Ladybird.

`youtube.js` est écrit pour Bouchaud OS : les annonces de YouTube arrivent dans la description de la vidéo, pas par une adresse filtrable.

Dailymotion refuse de lire une vidéo quand il détecte un bloqueur : ce site n'est pas filtré.
