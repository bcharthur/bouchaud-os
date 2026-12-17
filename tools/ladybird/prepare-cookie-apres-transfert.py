#!/usr/bin/env python3
"""BOUCHAUD_COOKIE_APRES_TRANSFERT_V1 -- une requete adoptee ne perd plus son cookie.

Defaut amont (Services/RequestServer/Request.cpp), cause des arrets E2E-04G/05 :
RequestServer reste indefiniment en `RetrieveCookie` apres une navigation qui
change de processus WebContent.

`handle_retrieve_cookie_state` envoie au processus principal la demande de
cookie avec `(m_client->client_id(), m_request_id)`. Si la requete est adoptee
par une autre connexion pendant cette attente, `transfer_to_client` remplace
`m_client` et `m_request_id` ; la reponse revient avec les anciens
identifiants, `ConnectionFromClient::retrieved_http_cookie` ne retrouve plus la
requete (deja retiree de l'ancienne connexion par `adopt_request`) et l'ignore.
Rien ne la relance : la requete reste bloquee.

Correction :
 - apres un transfert en `RetrieveCookie`, la demande est reemise avec les
   nouveaux identifiants ;
 - `notify_retrieved_http_cookie` ignore toute reponse hors `RetrieveCookie`
   (reponse en double ou tardive), au lieu de relancer `Fetch` une seconde fois.

    prepare-cookie-apres-transfert.py <ladybird-worktree>
"""
from pathlib import Path
import sys

if len(sys.argv) != 2:
    raise SystemExit("usage: prepare-cookie-apres-transfert.py <ladybird-worktree>")

fichier = Path(sys.argv[1]) / "Services/RequestServer/Request.cpp"
data = fichier.read_text()
MARQUE = "BOUCHAUD_COOKIE_APRES_TRANSFERT_V1"

REMPLACEMENTS = [
    # (b) reponse hors etat : ignoree.
    ("void Request::notify_retrieved_http_cookie(Badge<ConnectionFromClient>, StringView cookie)\n{\n",
     "void Request::notify_retrieved_http_cookie(Badge<ConnectionFromClient>, StringView cookie)\n{\n"
     "    // " + MARQUE + " : reponse tardive ou en double, la requete a deja avance.\n"
     "    if (m_state != State::RetrieveCookie)\n"
     "        return;\n\n"),
    # (a) demande reemise avec les identifiants du nouveau client.
    ("    } else {\n        previous_client.async_request_transferred(previous_request_id);\n    }\n\n    return {};\n}\n",
     "    } else {\n        previous_client.async_request_transferred(previous_request_id);\n    }\n\n"
     "    // " + MARQUE + " : la demande de cookie en vol porte les anciens\n"
     "    // identifiants ; sa reponse serait ignoree. La reemettre.\n"
     "    if (m_state == State::RetrieveCookie)\n"
     "        handle_retrieve_cookie_state();\n\n"
     "    return {};\n}\n"),
]

if MARQUE not in data:
    for ancien, nouveau in REMPLACEMENTS:
        if data.count(ancien) != 1:
            raise SystemExit("Cookie apres transfert : motif introuvable dans RequestServer/Request.cpp : " + ancien.strip().splitlines()[0])
        data = data.replace(ancien, nouveau)
    fichier.write_text(data)

print("RequestServer : demande de cookie reemise apres transfert")
