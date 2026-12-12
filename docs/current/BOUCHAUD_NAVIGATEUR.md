# Bouchaud Navigateur

**4 décembre 2026.** GitHub 2/2 et Wikipédia 3/3 sur le Trigkey `0d1be736`. YouTube et le défaut LibJS multi-onglets restent ouverts. Cranelift a été exercé physiquement sur le lot `8b67d10b` et reste candidat dans #400. [Mesures et preuves](PERF_LADYBIRD.md)

Produit navigateur de Bouchaud OS.

Moteur dérivé du Navigateur :
`cdfe5f858eb5fc64a8d9d3fcc247d71b03fbd1f6`

## Processus
BrowserHost, WebContent, WebWorker, RequestServer, ImageDecoder, Compositor.

## Principes
- chrome hors renderer ;
- réseau séparé ;
- crash renderer isolé ;
- sandbox par rôle ;
- surfaces et damage natifs ;
- persistance ;
- observabilité ;
- process swaps et isolation de site.

## Reconnexion Compositor
Une course de ressources de fonts a provoqué un trap dans `DrawGlyphRun`.
Le protocole retient désormais les messages d'état jusqu'à reconnexion complète.

## Lifecycle
Une ancienne page cross-site pouvait survivre avec ses contextes Compositor.
Le discard direct a fortement réduit la rétention ; validation finale encore
nécessaire.
