#!/usr/bin/env python3
"""BOUCHAUD_TELECHARGEMENT_COURT_V1 -- un telechargement arrive entier, ou echoue.

Trois defauts, observes sur le Trigkey :

1. Un petit fichier tuait Nautile :
       VERIFICATION FAILED: may_defer || !called_from_inside_function (AK/Function.h)
   `handle_segment_finished` est appele DEPUIS un rappel de la requete et met
   `segment.request` a `nullptr`. Quand RequestServer annonce la fin avant que le
   corps soit lu, c'etait la derniere reference : la requete est detruite sous ses
   propres pieds. La boucle d'evenements la rend maintenant, le rappel termine.

2. Un fichier deja en cache arrivait avec ses 1445 premiers octets en double.
   Le corps vient alors d'un fichier transmis en entier, et la page ne doit pas y
   ajouter le debut qu'elle a lu. Elle le demande a la requete, que
   BOUCHAUD_C22_V29 a deja demontee : la reponse etait « non ». La requete s'en
   souvient maintenant au-dela de son demontage.

3. Rien ne comparait ce qui est ecrit a ce que RequestServer dit avoir livre :
   un fichier abime passait pour reussi. Il echoue, et la personne le sait.

L'amont a depuis refondu `Requests::Request` (`CallbackScope`) ; le point 1
disparait a la prochaine montee de version.

    prepare-telechargement-court.py <ladybird-worktree>
"""
from pathlib import Path
import sys

if len(sys.argv) != 2:
    raise SystemExit("usage: prepare-telechargement-court.py <ladybird-worktree>")

racine = Path(sys.argv[1])


def remplace(nom: str, ancien: str, nouveau: str) -> None:
    fichier = racine / nom
    data = fichier.read_text()
    if nouveau in data:
        return
    if data.count(ancien) != 1:
        raise SystemExit(f"Telechargement court : motif introuvable dans {nom}")
    fichier.write_text(data.replace(ancien, nouveau))


remplace(
    "Libraries/LibWebView/FileDownloader.cpp",
    "    active->segments[segment_index].request = nullptr;\n"
    "\n"
    "    if (!is_segmented) {\n"
    "        download->total_size = delivered_size;\n",
    "    // BOUCHAUD_TELECHARGEMENT_COURT_V1 : nous sommes dans un rappel de cette requete.\n"
    "    Core::deferred_invoke([request = move(active->segments[segment_index].request)] { });\n"
    "\n"
    "    if (!is_segmented) {\n"
    "        // BOUCHAUD_TELECHARGEMENT_ENTIER_V1 : ecrit == livre, sinon le fichier est abime.\n"
    "        if (auto ecrit = active->segments[segment_index].downloaded_size(); !network_error.has_value() && ecrit != delivered_size) {\n"
    "            warnln(\"[LB:DOWNLOAD] abime id={} ecrit={} livre={}\", download_id, ecrit, delivered_size);\n"
    "            fail_download(download_id, \"Le fichier reçu est incomplet. Relancez le téléchargement.\"_string);\n"
    "            return;\n"
    "        }\n"
    "        download->total_size = delivered_size;\n",
)
remplace(
    "Libraries/LibRequests/Request.h",
    "    [[nodiscard]] bool has_file_backed_response_body() const;\n",
    "    [[nodiscard]] bool has_file_backed_response_body() const;\n"
    "    bool m_corps_transmis_en_fichier { false }; // BOUCHAUD_TELECHARGEMENT_COURT_V1 : survit a defer_teardown()\n",
)
remplace(
    "Libraries/LibRequests/Request.cpp",
    "    return m_internal_stream_data && m_internal_stream_data->file_backed_payload.has_value();\n",
    "    return m_corps_transmis_en_fichier;\n",
)
remplace(
    "Libraries/LibRequests/Request.cpp",
    "    m_internal_stream_data->file_backed_payload = payload.release_value();\n",
    "    m_internal_stream_data->file_backed_payload = payload.release_value();\n"
    "    m_corps_transmis_en_fichier = true;\n",
)

print("Telechargements : entiers, ou en echec")
