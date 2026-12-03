#!/usr/bin/env python3
"""Stabilite jugee, precision des reveils NON_JOUEE : SMP8 sur runner heberge.

BOUCHAUD_ENDURANCE_PRECISION_SEPAREE_V1 (decision d'Arthur du 2026-12-03).

Une tranche d'endurance juge deux proprietes : la STABILITE (cycles au bout,
aucune faute fatale, marqueurs, budgets, autres familles) et la PRECISION DES
REVEILS (sonde d'ordonnanceur). Sur un runner heberge, SMP8 fait tourner huit
coeurs invites TCG sur quatre fils logiques, sans temps vole publie : la sonde
y rend NON_QUALIFIANT (endurance 47110712019 : 78 cycles sur 78). Ce n'est ni
un succes ni un echec du noyau : l'environnement ne sait pas mesurer.

Ce module NE JUGE RIEN A NOUVEAU. `budgets_endurance.py` (inchange, seuils et
budgets compris) a deja rendu son verdict dans `verdict-endurance.json`. On en
tire seulement la separation des niveaux de preuve :

  * verdict OK, ou NON_QUALIFIANT dont TOUTES les causes sont des cycles
    NON_QUALIFIANT de la sonde (`etat_cycle` n'en admet que si tout le reste
    du cycle est sain), sans aucune faute -> STABILITE OK, sortie 0 ;
  * la precision est publiee NON_JOUEE dans tous les cas -- jamais OK, meme
    si des cycles l'ont qualifiee : ce n'est pas l'environnement qui la
    certifie ;
  * ECHEC, faute presente, rapport absent ou illisible, autre nombre de
    coeurs que celui annonce -> sortie 1. Un QUALIFIE_ECHEC mesure reste un
    ECHEC (il est deja une faute du rapport).

La precision SMP8 se prouve sous KVM local sur le SHA exact
(`preuve_reveils_locale.py`), preuve LOCALE exigee a part par le Merge Gate.

    precision_reveils.py DOSSIER_TRANCHE --cpus 8
"""
from __future__ import annotations

import argparse
import json
import os
import sys
from pathlib import Path

PREFIXE_NON_QUALIFIE = "qualification : cycle "


def separe(rapport: dict, cpus: int) -> dict:
    """Le rapport de `budgets_endurance.juge`, separe en stabilite / precision."""
    fautes = list(rapport.get("fautes") or [])
    non_qualifies = list(rapport.get("non_qualifies") or [])
    verdict = rapport.get("verdict")
    campagne = rapport.get("campagne") or {}
    raisons: list[str] = []
    if campagne.get("cpus") != cpus:
        raisons.append(f"tranche SMP{campagne.get('cpus')} : ce mode ne vaut que pour SMP{cpus}")
    if verdict not in ("OK", "NON_QUALIFIANT"):
        raisons.append(f"verdict de la tranche {verdict!r}")
    if fautes:
        raisons.append(f"{len(fautes)} faute(s) de stabilite")
    autres = [n for n in non_qualifies if not n.startswith(PREFIXE_NON_QUALIFIE)]
    if autres:
        raisons.append(f"non qualifie hors sonde : {autres[0]}")
    if verdict == "NON_QUALIFIANT" and not non_qualifies:
        raisons.append("NON_QUALIFIANT sans cycle de sonde qui l'explique")
    stabilite = "ECHEC" if raisons else "OK"
    return {
        "mode": "BOUCHAUD_ENDURANCE_PRECISION_SEPAREE_V1",
        "verdict_tranche": verdict,
        "stabilite": stabilite,
        "precision_reveils": "NON_JOUEE",
        "precision_non_jugee": non_qualifies,
        "raisons": raisons,
        "ok": stabilite == "OK",
    }


def main() -> int:
    a = argparse.ArgumentParser()
    a.add_argument("dossier", type=Path)
    a.add_argument("--cpus", type=int, required=True)
    o = a.parse_args()
    source = o.dossier / "verdict-endurance.json"
    try:
        rapport = json.loads(source.read_text(encoding="utf-8"))
    except (OSError, ValueError) as erreur:
        print(f"PRECISION_SEPAREE_ECHEC rapport illisible {source} : {erreur}")
        return 1
    resultat = separe(rapport, o.cpus)
    (o.dossier / "precision-reveils.json").write_text(json.dumps(resultat, indent=2) + "\n", encoding="utf-8")
    lignes = [
        f"VERDICT de la tranche (budgets_endurance, inchange) : {resultat['verdict_tranche']}",
        f"STABILITE : {resultat['stabilite']}",
        f"PRECISION_REVEILS : NON_JOUEE ({len(resultat['precision_non_jugee'])} cycle(s) non jugeable(s) ici)"
        " -- preuve exigee ailleurs : KVM local sur le SHA exact (preuve LOCALE, pas une certification GitHub)",
    ] + [f"  - {r}" for r in resultat["raisons"]]
    rendu = "\n".join(lignes)
    print(rendu)
    resume_gh = os.environ.get("GITHUB_STEP_SUMMARY")
    if resume_gh:
        with open(resume_gh, "a", encoding="utf-8") as f:
            f.write("```\n" + rendu + "\n```\n")
    return 0 if resultat["ok"] else 1


if __name__ == "__main__":
    sys.exit(main())
