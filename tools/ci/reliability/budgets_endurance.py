#!/usr/bin/env python3
"""Verdict d'une tranche d'endurance : ce qui a tourne, ce qui a ete mesure.

# Pourquoi ce module existe

L'etape des budgets du workflow cherchait `cycle-*/serial.log` quand
`qemu_matrix.run_one` ecrivait `smp{N}.log`. Le motif ne correspondait a
rien, l'etape ecrivait « aucune trace serie produite » et tombait -- sans
jamais avoir lu une seule trace. Une campagne de quatre fois quatre-vingt-dix
minutes rendait donc un rouge qui ne disait rien du noyau.

Ce module ne DEVINE plus aucun nom : il lit `summary.json`, que `soak.py`
ecrit, et suit le champ `log` de chaque cycle. Le nom de la trace n'est connu
qu'a un seul endroit (`qemu_matrix.journal_du_cycle`), et
`test_traces_endurance.py` verifie le contrat de bout en bout.

# Quatre questions, quatre reponses separees

Un seul « rouge » melangeait des choses qui n'appellent pas la meme reaction :

  1. CAMPAGNE -- a-t-elle tourne ? cycles executes, cycles reussis, cycles
     tronques evites, code QEMU ;
  2. BUDGETS -- ont-ils ete EVALUES, trace par trace, par
     `check_budgets.py --journal` ? et avec quel resultat ?
  3. METRIQUES ABSENTES -- ce que le noyau n'a pas emis. Une grandeur requise
     absente est une faute (c'est `check_budgets.py` qui le decide), une
     grandeur optionnelle absente est ANNONCEE, jamais tue ;
  4. NOYAU -- panique, faute fatale, marqueur de famille manquant (famille
     figee ou en echec), statut de l'autorun.

Aucune de ces reponses n'est fabriquee ici : chaque chiffre vient de la trace
serie du vrai noyau, ou du resume que `soak.py` a ecrit en la lisant.

# Fail-closed

Resume absent, zero cycle, trace absente ou vide, cycle en echec, budget
depasse ou requis absent : le verdict est ROUGE. Rien d'absent ne se
transforme en succes.

    budgets_endurance.py DOSSIER_TRANCHE [--check-budgets CHEMIN]
                         [--precision-reveils exigee|non-jouee]

# BOUCHAUD_ENDURANCE_PRECISION_SEPAREE_V1 -- deux proprietes, deux niveaux

Une tranche juge DEUX choses : la STABILITE (cycles au bout, aucune faute
fatale, marqueurs, budgets) et la PRECISION DES REVEILS (la sonde
d'ordonnanceur). Sur un runner heberge, SMP8 fait tourner huit coeurs invites
TCG sur quatre fils logiques, sans temps vole publie : la sonde y rend
NON_QUALIFIANT (endurance 47110712019 : 78 cycles sur 78). Ce n'est ni un
succes ni un echec du noyau : l'environnement ne sait pas mesurer.

`--precision-reveils non-jouee` (SMP8 heberge seulement, decision d'Arthur du
2026-12-03) separe les deux : la stabilite est jugee comme avant, et la
precision est publiee `NON_JOUEE` -- jamais OK. Ce qui ne change pas :
  * un cycle NON_QUALIFIANT n'est accepte que si TOUT le reste du cycle est
    sain (`etat_cycle`) : stabilite jugee entierement ;
  * un QUALIFIE_ECHEC (echec MESURE de la sonde) reste un ECHEC ;
  * les criteres et seuils de la sonde sont inchanges ;
  * la precision SMP8 se prouve ailleurs : KVM local sur le SHA exact
    (`preuve_reveils_locale.py`, introduit avec le Merge Gate par #397), exigee comme preuve
    LOCALE, distincte d'une certification GitHub.
"""

from __future__ import annotations

import argparse
import json
import os
import re
import subprocess
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from etat_cycle import ECHEC, NON_QUALIFIANT, OK, code_de_sortie  # noqa: E402

RACINE = Path(__file__).resolve().parents[3]
CHECK_BUDGETS = RACINE / "tools" / "ci" / "check_budgets.py"

# Ce que les familles de charge ecrivent. Relu ici pour le RAPPORT, jamais pour
# le verdict de campagne : celui-la est deja dans `summary.json`.
# BOUCHAUD_SONDE_ORDO_QUALIFICATION_V1 : une sonde qui n'a pas pu juger ecrit
# `RESULTAT : NON_QUALIFIANT n verification(s) en echec, q non
# qualifiante(s) (p passees)` -- jamais `RESULTAT : 0`, et ce n'est pas une
# reussite.
RESULTAT = re.compile(
    r"RESULTAT : (NON_QUALIFIANT )?(\d+) verification\(s\) en echec"
    r"(?:, (\d+) non qualifiante\(s\))? \((\d+)")
PIRE = re.compile(r"\[SCHED-NG-PIRE\][^\n]*")
FIN = re.compile(r"=== AUTORUN FIN === statut=(\d+)")
ABSENT_REQUIS = re.compile(r"^\s*(\S+) : REQUIS mais absent", re.M)
ABSENT_OPTIONNEL = re.compile(r"^\s*(\S+) : absent du journal", re.M)
MESUREES = re.compile(r"execution : (\d+)/(\d+) grandeur\(s\) mesuree\(s\)")
ANSI = re.compile(r"\x1b\[[0-9;]*[A-Za-z]")
# Le prefixe d'horodatage de la console (`[19:40:24][ 97%:  0%:  2%][FPS: --] `).
PREFIXE_CONSOLE = re.compile(r"^(?:\[[^\]]*\]){2}\[FPS:[^\]]*\] ")
# Ce qu'une sonde dit d'une verification ROUGE (`  - nom : detail`), et ses
# mesures de latence (ordonnanceur-probe).
LIGNE_ECHEC = re.compile(r"^\s+- \S")
LIGNE_LATENCE = re.compile(r"^\s+(au repos|sans charge|sous charge)[^\n]*median")
# BOUCHAUD_ATTRIBUTION_REVEIL_V1 : ce que le noyau dit du pire reveil de chaque
# phase (balayage tardif, attente d'election, tics perdus, qui tenait le
# coeur). Un echec de latence sans elle ne dit pas s'il vient du noyau ou de
# l'emulateur.
LIGNE_ATTRIBUTION = re.compile(r"^\s+attribution [^:]+ : reveils=")
# BOUCHAUD_ATTRIBUTION_REVEIL_V2 / BOUCHAUD_SONDE_ORDO_QUALIFICATION_V1 : la
# ventilation de chaque phase, la preuve chiffree de chaque comparaison, le
# verdict de chaque tentative.
LIGNE_QUALIFICATION = re.compile(
    r"^\s+(ventilation [^:]+ : seuil_us=|comptes [^:]+ : preuve_hote=|PREUVE |phase non jugeable|tentative \d+/\d+ : )"
    r"|^VERDICT_SONDE : ")


def details_sondes(texte: str) -> list[list[str]]:
    """Pour chaque ligne RESULTAT, les lignes d'echec et de latence qui la precedent.

    BOUCHAUD_ENDURANCE_ECHEC_NOMME_V1 -- Endurance hebdomadaire 38130602802 :
    « sonde : 1 echec(s), 3 passee(s) » sur les quatre topologies, et rien de
    plus dans le journal du job ; l'artefact, lui, n'est pas toujours lisible.
    Un echec qui ne dit pas QUELLE verification a rougi oblige a relancer la
    campagne pour l'apprendre.
    """
    blocs: list[list[str]] = []
    courant: list[str] = []
    for brute in texte.splitlines():
        ligne = PREFIXE_CONSOLE.sub("", brute.rstrip("\r"))
        if RESULTAT.search(ligne):
            blocs.append(courant[-40:])
            courant = []
        elif (LIGNE_ECHEC.match(ligne) or LIGNE_LATENCE.match(ligne) or LIGNE_ATTRIBUTION.match(ligne)
              or LIGNE_QUALIFICATION.match(ligne)):
            courant.append(ligne.strip())
    return blocs


def trace_du_cycle(resume: Path, cycle: dict) -> Path | None:
    """La trace publiee par `soak.py`, la ou elle se trouve MAINTENANT.

    `soak.py` ecrit le chemin tel qu'il l'a ouvert, souvent relatif au
    repertoire de travail du job. Apres un telechargement d'artefact, seul le
    suffixe `cycle-NNNN/<nom>` reste valable : on le cherche sous le dossier
    du resume. Le NOM n'est jamais reconstruit -- il vient du resume.
    """
    publie = cycle.get("log")
    if not publie:
        return None
    chemin = Path(publie)
    candidats = [chemin] if chemin.is_absolute() else [Path.cwd() / chemin]
    if len(chemin.parts) >= 2:
        candidats.append(resume.parent / chemin.parts[-2] / chemin.parts[-1])
    for candidat in candidats:
        if candidat.is_file():
            return candidat
    return None


def evalue_budgets(trace: Path, check_budgets: Path) -> dict:
    """Execute `check_budgets.py --journal` sur UNE trace et garde sa sortie."""
    fini = subprocess.run(
        [sys.executable, str(check_budgets), "--journal", str(trace)],
        capture_output=True, text=True, check=False,
    )
    sortie = fini.stdout + fini.stderr
    mesurees = MESUREES.search(sortie)
    return {
        "rc": fini.returncode,
        "requis_absents": ABSENT_REQUIS.findall(sortie),
        "optionnels_absents": ABSENT_OPTIONNEL.findall(sortie),
        "mesurees": int(mesurees.group(1)) if mesurees else None,
        "budgets": int(mesurees.group(2)) if mesurees else None,
        "sortie": sortie,
    }


def releve_noyau(trace: Path) -> dict:
    texte = ANSI.sub("", trace.read_text(encoding="utf-8", errors="replace"))
    fin = FIN.findall(texte)
    details = details_sondes(texte)
    resultats = [
        {"echecs": int(e), "passees": int(t), "non_qualifiant": bool(nq),
         "non_qualifiantes": int(q or 0)}
        for nq, e, q, t in RESULTAT.findall(texte)
    ]
    for r, d in zip(resultats, details):
        r["details"] = d
    return {
        "autorun_statut": int(fin[-1]) if fin else None,
        "resultats_sondes": resultats,
        "pire_attente": PIRE.findall(texte),
    }


PRECISION_EXIGEE = "exigee"
PRECISION_NON_JOUEE = "non-jouee"


def juge(dossier: Path, check_budgets: Path, precision_reveils: str = PRECISION_EXIGEE) -> dict:
    if precision_reveils not in (PRECISION_EXIGEE, PRECISION_NON_JOUEE):
        raise ValueError(f"precision_reveils inconnue : {precision_reveils!r}")
    resume = dossier / "summary.json"
    fautes: list[str] = []
    # Cycles stables dont la precision n'a pas pu etre jugee, en mode non-jouee.
    precision_non_jugee: list[str] = []
    # BOUCHAUD_ENDURANCE_NON_QUALIFIANT_V1 : ce qui n'a pas pu etre JUGE, a
    # part de ce qui a echoue. Jamais un succes ; jamais impute au noyau.
    non_qualifies: list[str] = []
    rapport: dict = {"dossier": str(dossier), "fautes": fautes, "non_qualifies": non_qualifies,
                     "precision_reveils_mode": precision_reveils}

    if not resume.is_file():
        fautes.append(f"campagne : {resume} absent -- soak.py n'a pas tourne jusqu'au bout")
        rapport["ok"] = False
        rapport["verdict"] = ECHEC
        return rapport
    donnees = json.loads(resume.read_text(encoding="utf-8"))
    cycles = donnees.get("cycles", [])
    reussis = sum(1 for c in cycles if c.get("ok"))
    rapport["campagne"] = {
        "cycles": len(cycles),
        "reussis": reussis,
        "non_qualifiants": sum(1 for c in cycles if c.get("etat") == NON_QUALIFIANT),
        "tronques_evites": donnees.get("cycles_tronques_evites"),
        "cpus": donnees.get("cpus"),
        "disque": donnees.get("disque"),
        "marqueurs_exiges": len(donnees.get("marqueurs_exiges", [])),
    }
    if not cycles:
        fautes.append("campagne : zero cycle execute -- rien n'a ete mesure")
    if donnees.get("disque") is None:
        # Sans disque de scenario, le noyau demarre et attend : aucun releve,
        # aucune charge. Ce n'est pas une endurance.
        fautes.append("campagne : aucun disque de scenario attache")

    rapport["cycles"] = []
    for index, cycle in enumerate(cycles, 1):
        # Un resume sans `etat` (avant V1) : tout cycle rate est un echec.
        etat = cycle.get("etat") or (OK if cycle.get("ok") else ECHEC)
        fiche: dict = {
            "index": index,
            "ok": bool(cycle.get("ok")),
            "etat": etat,
            "raison": cycle.get("raison", ""),
            "log_publie": cycle.get("log"),
            "qemu_rc": cycle.get("returncode"),
            "timeout": cycle.get("timed_out"),
            "fatals": cycle.get("fatal_findings", []),
            "marqueurs_absents": cycle.get("required_markers_missing", []),
        }
        rapport["cycles"].append(fiche)
        if etat == NON_QUALIFIANT and not fiche["ok"] and precision_reveils == PRECISION_NON_JOUEE:
            # Stabilite jugee saine par `etat_cycle` ; seule la sonde n'a pas su
            # juger. Ce n'est PAS un succes de la precision : NON_JOUEE.
            precision_non_jugee.append(
                f"precision : cycle {index} non jugee -- sonde : {fiche['raison']}")
        elif etat == NON_QUALIFIANT and not fiche["ok"]:
            non_qualifies.append(
                f"qualification : cycle {index} NON_QUALIFIANT -- sonde : {fiche['raison']} "
                f"(rien d'impute au noyau ; jamais une reussite)"
            )
        elif not fiche["ok"]:
            fautes.append(
                f"noyau : cycle {index} en echec "
                f"({len(fiche['fatals'])} faute(s) fatale(s), "
                f"{len(fiche['marqueurs_absents'])} marqueur(s) absent(s))"
            )
        trace = trace_du_cycle(resume, cycle)
        if trace is None or trace.stat().st_size == 0:
            fautes.append(
                f"campagne : trace du cycle {index} introuvable ou vide "
                f"(publiee : {cycle.get('log')!r})"
            )
            fiche["budgets"] = None
            continue
        fiche["trace"] = str(trace)
        fiche["noyau"] = releve_noyau(trace)
        budgets = evalue_budgets(trace, check_budgets)
        fiche["budgets"] = {k: v for k, v in budgets.items() if k != "sortie"}
        fiche["budgets_sortie"] = budgets["sortie"]
        if budgets["rc"] != 0:
            fautes.append(
                f"budgets : cycle {index} rc={budgets['rc']} "
                f"({len(budgets['requis_absents'])} requis absent(s))"
            )

    rapport["verdict"] = ECHEC if fautes else (NON_QUALIFIANT if non_qualifies else OK)
    rapport["ok"] = rapport["verdict"] == OK
    # La precision des reveils, publiee a part : en mode non-jouee elle n'est
    # JAMAIS « OK », meme si des cycles l'ont qualifiee -- l'environnement
    # n'est pas celui qui la certifie.
    if precision_reveils == PRECISION_NON_JOUEE:
        rapport["precision_reveils"] = "NON_JOUEE"
        rapport["precision_reveils_non_jugee"] = precision_non_jugee
        rapport["verdict_stabilite"] = rapport["verdict"]
    else:
        rapport["precision_reveils"] = rapport["verdict"]
    return rapport


def texte(rapport: dict) -> str:
    lignes = [f"== endurance : {rapport['dossier']} =="]
    campagne = rapport.get("campagne")
    if campagne:
        lignes.append(
            f"1. CAMPAGNE     : {campagne['cycles']} cycle(s) execute(s), "
            f"{campagne['reussis']} reussi(s), {campagne['non_qualifiants']} NON_QUALIFIANT(s), "
            f"SMP{campagne['cpus']}, "
            f"{campagne['marqueurs_exiges']} marqueur(s) exige(s), "
            f"tronques evites={campagne['tronques_evites']}"
        )
    for fiche in rapport.get("cycles", []):
        b = fiche.get("budgets")
        if b is None:
            lignes.append(f"2. BUDGETS c{fiche['index']:<3}: NON EVALUES (trace absente)")
        else:
            lignes.append(
                f"2. BUDGETS c{fiche['index']:<3}: evalues rc={b['rc']} "
                f"mesurees={b['mesurees']}/{b['budgets']}"
            )
            lignes.append(
                f"3. ABSENTES c{fiche['index']:<2}: requises="
                + (",".join(b["requis_absents"]) or "aucune")
                + " ; optionnelles (annoncees, non verifiees)="
                + (",".join(b["optionnels_absents"]) or "aucune")
            )
        noyau = fiche.get("noyau", {})
        lignes.append(
            f"4. NOYAU c{fiche['index']:<5}: etat={fiche['etat']} ok={fiche['ok']} fatals={len(fiche['fatals'])} "
            f"marqueurs_absents={fiche['marqueurs_absents']} "
            f"autorun_statut={noyau.get('autorun_statut')}"
        )
        for r in noyau.get("resultats_sondes", []):
            lignes.append(
                f"     sonde : {r['echecs']} echec(s), {r['passees']} passee(s)"
                + (f", NON_QUALIFIANT ({r['non_qualifiantes']} non qualifiante(s))"
                   if r.get("non_qualifiant") else ""))
            if r["echecs"] or r.get("non_qualifiant"):
                lignes.extend(f"       {d}" for d in r.get("details", []))
        for p in noyau.get("pire_attente", []):
            lignes.append(f"     {p}")
        if fiche.get("budgets_sortie") and fiche["budgets"]["rc"] != 0:
            lignes.extend("     | " + l for l in fiche["budgets_sortie"].rstrip().splitlines())
    lignes.append("VERDICT : " + rapport.get("verdict", OK if rapport["ok"] else ECHEC))
    if rapport.get("precision_reveils_mode") == PRECISION_NON_JOUEE:
        lignes.append(
            "  VERDICT porte sur la STABILITE seule. PRECISION_REVEILS : NON_JOUEE "
            f"({len(rapport.get('precision_reveils_non_jugee', []))} cycle(s) non jugeable(s) ici) "
            "-- preuve exigee ailleurs : KVM local sur le SHA exact (preuve LOCALE, "
            "pas une certification GitHub)")
    lignes.extend("  - " + f for f in rapport["fautes"])
    lignes.extend("  - " + f for f in rapport.get("non_qualifies", []))
    lignes.extend("  - " + f for f in rapport.get("precision_reveils_non_jugee", []))
    return "\n".join(lignes)


def main() -> int:
    parseur = argparse.ArgumentParser()
    parseur.add_argument("dossier", type=Path, help="dossier --out-dir de soak.py")
    parseur.add_argument("--check-budgets", type=Path, default=CHECK_BUDGETS)
    parseur.add_argument("--precision-reveils", choices=(PRECISION_EXIGEE, PRECISION_NON_JOUEE),
                         default=PRECISION_EXIGEE,
                         help="non-jouee : SMP8 heberge seulement (BOUCHAUD_ENDURANCE_PRECISION_SEPAREE_V1)")
    options = parseur.parse_args()

    rapport = juge(options.dossier, options.check_budgets, options.precision_reveils)
    options.dossier.mkdir(parents=True, exist_ok=True)
    (options.dossier / "verdict-endurance.json").write_text(
        json.dumps(rapport, indent=2) + "\n", encoding="utf-8")
    rendu = texte(rapport)
    print(rendu)
    resume_gh = os.environ.get("GITHUB_STEP_SUMMARY")
    if resume_gh:
        with open(resume_gh, "a", encoding="utf-8") as f:
            f.write("```\n" + rendu + "\n```\n")
    return code_de_sortie(rapport["verdict"])


if __name__ == "__main__":
    raise SystemExit(main())
