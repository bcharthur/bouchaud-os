#!/usr/bin/env python3
"""Endurance du Trigkey, applications ouvertes (BOUCHAUD_ENDURANCE_V1).

    endurance.py --heures 24 --programme .../Glmark2/programme --programme ladybird --sortie DOSSIER

N'ouvre rien et n'ecrit rien sur la machine : les applications sont deja a
l'ecran. Un releve BRDP par minute, 512 Kio de journal serie toutes les cinq
minutes, les compteurs cumules du rendu une fois par heure (rien ne leur echappe
entre deux journaux). Les criteres sont dans `juge`, fixes avant l'essai.
"""
import argparse
import fcntl
import math
import json
import re
import statistics
import sys
import time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import bplab  # noqa: E402

TROU_MAX_S = 600          # au-dela, personne n'a vu ce qui s'est passe
CADENCE_MIN = 50          # images/s du bureau, mediane d'un journal
CROISSANCE_MAX = 256 << 20  # memoire entre la 1re heure stabilisee et la fin
ANSI = re.compile(r"\x1b\[[0-9;]*m")
# Les lignes de `src/drivers/gpu/amd/clients.rs`.
PANNES_GPU = re.compile(r"BOUCHAUD_AMD_RENDU (bloque|relance|faute|morceau_perdu)")


def lit_journal(serie: str) -> dict:
    """PURE. Ce qu'un journal serie dit de la memoire, de l'ecran et des programmes."""
    s = ANSI.sub("", serie)
    entiers = lambda motif: [int(x) for x in re.findall(motif, s)]  # noqa: E731
    cadences, memoire = entiers(r"\]\[FPS: *(\d+)\]"), entiers(r"ram_used_bytes=(\d+)")
    fond = entiers(r"FRAME_FOND images=(\d+)")
    return {
        "cadence": statistics.median(cadences) if cadences else None,
        "memoire": memoire[-1] if memoire else None,
        "fond": fond[-1] if fond else None,
        "programmes": {nom: int(pid) for pid, nom in re.findall(r"\[PROC-SAMPLE\][^\n]*? pid=(\d+) name=(\S+)", s)},
        "panique": any(p in s for p in bplab.SIGNES_DE_PANIQUE),
        "pannes_gpu": len(PANNES_GPU.findall(s)),
    }


def juge(releves: list[dict], journaux: list[dict], rendus: list[dict], programmes: list[str], duree_s: float) -> dict:
    """PURE. `releves` : {t, status, update}. `journaux` : lit_journal + t.
    `rendus` : {t, travaux, fautes, generation} de `gpu gfx`.
    Une donnee absente est un echec : un silence n'est pas une preuve."""
    vus = [r for r in releves if r.get("status") and r.get("update")]
    if len(vus) < 2 or len(journaux) < 2:
        return {"verdict": "INCOMPLET", "echecs": ["pas_assez_de_releves"], "couvert_s": 0}
    a, z = vus[0], vus[-1]
    couvert = z["t"] - a["t"]
    trou = max(y["t"] - x["t"] for x, y in zip(vus, vus[1:]))
    egal = lambda cle: z["status"].get(cle) is not None and z["status"].get(cle) == a["status"].get(cle)  # noqa: E731
    noyau = (z["status"].get("t_ns", 0) - a["status"].get("t_ns", 0)) / 1e9

    def pids(motif):
        """Le pid du programme dans chaque journal ; None s'il n'y est pas."""
        return [next((p for n, p in j["programmes"].items() if motif in n), None) for j in journaux]

    memoire = [(j["t"], j["memoire"]) for j in journaux if j["memoire"]]
    # La premiere heure remplit les caches : elle ne sert pas de reference.
    marge = min(3600, couvert / 4)
    debut = [m for t, m in memoire if marge <= t - a["t"] <= 2 * marge]
    fin = [m for t, m in memoire if z["t"] - t <= marge]
    croissance = statistics.median(fin) - statistics.median(debut) if debut and fin else None
    fonds = [j["fond"] for j in journaux]
    cadences = [j["cadence"] for j in journaux]
    controles = {
        "meme_demarrage": all(r["update"].get("boot_id") == a["update"].get("boot_id") is not None for r in vus),
        "sante_confirmee": all(r["update"].get("health_confirmed") is True for r in vus),
        "aucun_service_mort": egal("service_deaths") and egal("service_restarts"),
        "aucune_sortie_anormale": egal("process_abnormal_exits"),
        "auditeur_sain": all((r["status"].get("audit") or {}).get("sain") is True for r in vus),
        "horloge_noyau": noyau >= 0.99 * couvert,
        "jamais_perdu_de_vue": trou <= TROU_MAX_S,
        "sans_panique": not any(j["panique"] for j in journaux),
        "sans_panne_gpu": not any(j["pannes_gpu"] for j in journaux) and len(rendus) >= 2
            and all(r[c] is not None and r[c] == rendus[0][c] for r in rendus for c in ("fautes", "generation"))
            and rendus[-1]["t"] >= z["t"] - 3600 - TROU_MAX_S,
        "rendu_au_travail": len(rendus) >= 2 and None not in [r["travaux"] for r in rendus]
            and all(x["travaux"] < y["travaux"] for x, y in zip(rendus, rendus[1:])),
        "bureau_fluide": None not in cadences and min(cadences) >= CADENCE_MIN,
        "fond_anime": None not in fonds and all(x < y for x, y in zip(fonds, fonds[1:])),
        "memoire_stable": croissance is not None and croissance <= CROISSANCE_MAX,
    }
    for motif in programmes:
        p = pids(motif)
        controles[f"vivant:{motif}"] = p[0] is not None and set(p) == {p[0]}
    echecs = [n for n, ok in controles.items() if not ok]
    return {
        "verdict": "FAIL" if echecs else ("PASS" if couvert >= duree_s else "INCOMPLET"),
        "echecs": echecs, "couvert_s": round(couvert), "demande_s": round(duree_s), "releves": len(vus),
        "journaux": len(journaux), "trou_max_s": round(trou), "croissance_octets": croissance,
        "cadence_min": min((c for c in cadences if c is not None), default=None),
    }


def journal_serie(fichier: Path) -> str:
    lab = bplab.brdp()
    try:
        with bplab.client_brdp(30.0) as client:
            lab.capture_serial_snapshot(client, fichier, 512 * 1024)
    except (lab.ErreurLab, OSError, bplab.CibleIntrouvable) as e:
        print("JOURNAL_ABSENT", str(e)[:120], flush=True)
        return ""
    return fichier.read_text(errors="replace")


def lit_rendu() -> dict:
    """Etape 0 : lecture seule."""
    lab = bplab.brdp()
    try:
        with bplab.client_brdp(30.0) as client:
            return client.commande("gpu-gfx", etape=0)
    except (lab.ErreurLab, OSError, bplab.CibleIntrouvable) as e:
        print("RENDU_ABSENT", str(e)[:120], flush=True)
        return {}


def main() -> int:
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("--heures", type=float, default=24.0)
    p.add_argument("--programme", action="append", default=[], help="morceau du chemin d'un programme qui doit rester vivant")
    p.add_argument("--sortie", type=Path, required=True)
    p.add_argument("--reprendre", action="store_true", help="reprendre le dernier point atomique du meme essai")
    a = p.parse_args()
    if not math.isfinite(a.heures) or a.heures <= 0:
        p.error("duree invalide")
    a.sortie.mkdir(parents=True, exist_ok=True)
    with (a.sortie / "endurance.lock").open("a") as verrou:
        fcntl.flock(verrou, fcntl.LOCK_EX | fcntl.LOCK_NB)
        return mesure(a)


def publie_rapport(sortie, etat):
    # Le point de reprise fait foi si la machine s'arrête entre les deux écritures.
    bplab.ecrit_json(sortie / "rapport.json", {
        "build": etat["build"], "niveau": "PHYSICAL",
        "programmes": etat["contrat"]["programmes"], "termine": etat["termine"],
        **etat["verdict"],
    })


def mesure(a) -> int:
    point = a.sortie / "etat.json"
    contrat = {"heures": a.heures, "programmes": a.programme}
    if not a.reprendre:
        (a.sortie / "serie").mkdir()
    duree = a.heures * 3600
    releves, journaux, rendus, debut, prochain, perdu = [], [], [], time.time(), 0.0, 0
    build = None
    if a.reprendre:
        etat = json.loads(point.read_text())
        if etat["contrat"] != contrat:
            raise ValueError("duree ou programmes modifies")
        if etat["termine"]:
            publie_rapport(a.sortie, etat)
            print("ENDURANCE", json.dumps(etat["verdict"]), flush=True)
            return 0 if etat["verdict"]["verdict"] == "PASS" else 1
        releves, journaux, rendus = etat["releves"], etat["journaux"], etat["rendus"]
        debut, prochain, perdu, build = (etat[k] for k in ("debut", "prochain", "perdu", "build"))
        if time.time() < releves[-1]["t"]:
            raise ValueError("horloge revenue en arriere")
    # Un releve de plus que la duree : la couverture se mesure entre releves.
    while True:
        t = time.time()
        vu = bplab.interroge("update-status", "status")
        r = {"t": t, "update": vu.get("update-status"), "status": vu.get("status")}
        releves.append(r)
        build = build or (r["update"] or {}).get("build_commit")
        with (a.sortie / "releves.jsonl").open("a") as f:
            f.write(json.dumps(r) + "\n")
        if vu and t >= prochain:
            serie = journal_serie(a.sortie / "serie" / f"{int(t)}.log")
            if serie:
                journaux.append({"t": t, **lit_journal(serie)})
                prochain = t + 300
        if vu and (not rendus or t - rendus[-1]["t"] >= 3600 or t - debut >= duree):
            gfx = lit_rendu()
            if gfx:
                rendu = gfx.get("rendu") or {}
                rendus.append({"t": t, **{c: rendu.get(c) for c in ("travaux", "fautes", "generation")}})
                with (a.sortie / "rendus.jsonl").open("a") as f:
                    f.write(json.dumps({"t": t, **gfx}) + "\n")
        v = juge(releves, journaux, rendus, a.programme, duree)

        # Une machine muette depuis une heure ne reviendra pas seule.
        perdu = 0 if vu else perdu + 1
        demarrages = {x["update"].get("boot_id") for x in releves if x.get("update")}
        versions = {x["update"].get("build_commit") for x in releves if x.get("update")}
        motifs = []
        if len(versions) > 1 or (versions and not all(versions)):
            motifs.append("version_absente_ou_modifiee")
        if len(demarrages) > 1:
            motifs.append("redemarrage")
        if perdu >= 60:
            motifs.append("machine_muette")
        if len(releves) > 1 and t - releves[-2]["t"] > TROU_MAX_S:
            motifs.append("interruption")
        termine = bool(motifs) or t - debut >= duree + 60
        if termine and (motifs or v["verdict"] == "INCOMPLET"):
            v["verdict"] = "FAIL"
            v["echecs"].extend(motifs or ["couverture_insuffisante"])
        etat = dict(contrat=contrat, termine=termine, verdict=v, debut=debut,
                    prochain=prochain, perdu=perdu, build=build, releves=releves,
                    journaux=journaux, rendus=rendus)
        bplab.ecrit_json(point, etat)
        publie_rapport(a.sortie, etat)
        if termine:
            break
        time.sleep(max(0.0, 60 - (time.time() - t)))
    print("ENDURANCE", json.dumps(v, ensure_ascii=False), flush=True)
    return 0 if v["verdict"] == "PASS" else 1


if __name__ == "__main__":
    sys.exit(main())
