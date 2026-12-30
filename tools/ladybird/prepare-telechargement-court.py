#!/usr/bin/env python3
"""BOUCHAUD_TELECHARGEMENT_COURT_V1 -- un petit telechargement ne tue plus Nautile.

Defaut amont (Libraries/LibWebView/FileDownloader.cpp), observe sur le Trigkey :
    VERIFICATION FAILED: may_defer || !called_from_inside_function (AK/Function.h)

`handle_segment_finished` est appele DEPUIS un rappel de la requete et met
`segment.request` a `nullptr`. Quand RequestServer annonce la fin avant que le
corps soit lu (petit fichier : le corps attend les en-tetes), RequestClient a
deja rendu la sienne : c'etait la derniere reference. La requete, et la
`Function` en cours d'execution, sont detruites sous leurs propres pieds.

Correction : la derniere reference est rendue par la boucle d'evenements, une
fois le rappel termine (comme `Requests::Request::defer_teardown`). L'amont a
depuis refondu `Requests::Request` (`CallbackScope`) ; ce script disparait a la
prochaine montee de version.

    prepare-telechargement-court.py <ladybird-worktree>
"""
from pathlib import Path
import sys

if len(sys.argv) != 2:
    raise SystemExit("usage: prepare-telechargement-court.py <ladybird-worktree>")

fichier = Path(sys.argv[1]) / "Libraries/LibWebView/FileDownloader.cpp"
data = fichier.read_text()
MARQUE = "BOUCHAUD_TELECHARGEMENT_COURT_V1"
ANCIEN = "    active->segments[segment_index].request = nullptr;\n"
NOUVEAU = (
    "    // " + MARQUE + " : nous sommes dans un rappel de cette requete.\n"
    "    Core::deferred_invoke([request = move(active->segments[segment_index].request)] { });\n"
)

if MARQUE not in data:
    if data.count(ANCIEN) != 1:
        raise SystemExit("Telechargement court : motif introuvable dans LibWebView/FileDownloader.cpp")
    fichier.write_text(data.replace(ANCIEN, NOUVEAU))

print("FileDownloader : la requete finie est rendue hors de son rappel")
