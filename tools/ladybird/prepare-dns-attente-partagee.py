#!/usr/bin/env python3
"""BOUCHAUD_DNS_ATTENTE_PARTAGEE_V1 -- plusieurs requetes, un seul nom.

Defaut amont (LibDNS/Resolver.h), observe sur le Trigkey le 2026-12-10 : sur un
navigateur neuf, N requetes simultanees vers un meme hote, UNE seule aboutit.

Quand une recherche est deja en cours, `lookup` rendait la MEME promesse au
demandeur suivant. Une `Core::Promise` n'a qu'un rappel : chaque demandeur
ecrasait celui du precedent. Le meme retour anticipe arretait aussi la
retransmission (le minuteur de repetition repartait avec sa propre promesse sans
rien emettre) : un datagramme perdu n'etait jamais renvoye.

Correction : le demandeur suivant tombe dans le chemin amont « join-pending »,
qui chaine une promesse par demandeur ; une repetition n'entre plus dans la
branche « deja en cache » et reemet la question.

Second defaut, observe le 2026-12-23 (Vimeo, CDN Akamai) : une reponse porte un
alias valable 45 s et une adresse valable quelques secondes. L'adresse expiree
partait seule ; l'entree reduite a l'alias passait pour une reponse sans
adresse, et le site restait « introuvable » jusqu'a la fin de l'alias. Une
reponse complete expire desormais d'un bloc, avec son premier enregistrement.

    prepare-dns-attente-partagee.py <ladybird-worktree>
"""
from pathlib import Path
import sys

if len(sys.argv) != 2:
    raise SystemExit("usage: prepare-dns-attente-partagee.py <ladybird-worktree>")

fichier = Path(sys.argv[1]) / "Libraries/LibDNS/Resolver.h"
data = fichier.read_text()
MARQUE = "BOUCHAUD_DNS_ATTENTE_PARTAGEE_V1"

REMPLACEMENTS = [
    ("        if (already_in_cache) {\n            auto id = result->id();\n",
     "        // " + MARQUE + "\n"
     "        if (already_in_cache && !options.repeating_lookup) {\n            auto id = result->id();\n"),
    ("            if (existing_promise)\n                return existing_promise.release_nonnull();\n",
     ""),
    ("            if (result->is_done()) {\n                promise->resolve(*result);\n",
     "            if (!existing_promise && result->is_done()) {\n                promise->resolve(*result);\n"),
]

if MARQUE not in data:
    for ancien, nouveau in REMPLACEMENTS:
        if data.count(ancien) != 1:
            raise SystemExit("DNS attente partagee : motif introuvable dans LibDNS/Resolver.h : " + ancien.strip())
        data = data.replace(ancien, nouveau)
    fichier.write_text(data)

MARQUE_BLOC = "BOUCHAUD_DNS_EXPIRE_D_UN_BLOC_V1"
ANCRE_BLOC = """                m_cached_records.remove(i);
            } else {"""
if MARQUE_BLOC not in data:
    if data.count(ANCRE_BLOC) != 1:
        raise SystemExit("DNS expiration : motif introuvable dans LibDNS/Resolver.h")
    data = data.replace(ANCRE_BLOC, """                // """ + MARQUE_BLOC + """
                if (m_request_done) {
                    m_cached_records.clear();
                    break;
                }
""" + ANCRE_BLOC)
    fichier.write_text(data)

print("DNS : un rappel par demandeur, retransmission rendue")
