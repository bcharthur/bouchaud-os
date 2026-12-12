# Divergences Bouchaud par rapport a Navigateur upstream

Un patch par sujet, numerote, applique dans l'ordre par `../fetch.sh`.

## Regles

1. **Un patch n'existe que s'il est specifique a Bouchaud.** Tout ce qui
   corrige un defaut ou ameliore la portabilite en general se propose en amont,
   pas ici. Un patch garde localement est une dette a chaque montee de SHA.
2. **Un fichier de patch, un sujet.** Le nom dit lequel :
   `0001-libcore-plateforme-bouchaud.patch`.
3. **L'en-tete du patch explique pourquoi**, et si une proposition amont existe,
   son numero.
4. Un patch qui cesse de s'appliquer est le signal d'une divergence a examiner.
   `fetch.sh` s'arrete alors : il ne force jamais.

Aujourd'hui, deux patchs : `0001-intrinsics-embed-clang18.patch` (la chaine
Bouchaud utilise Clang 18, qui ne connait pas `#embed`) et
`0002-retroportage-60deaecc-royaume-evenements-window.patch`, retroportage
TEMPORAIRE et inchange du correctif amont 60deaecc (PR #11653), a retirer a la
prochaine montee de l'epingle. L'essentiel de
l'adaptation du Navigateur a Bouchaud passe par les scripts
`tools/ladybird/prepare-*.py`, appliques sur l'arbre amont epingle ; leur dette
est decrite dans `docs/current/ARCHITECTURE_CURRENT.md` (« Dette du port
Navigateur »).
