#!/usr/bin/env python3
"""Relance le verdict d'un profil FULL/CERTIFICATION reste EN ATTENTE.

BOUCHAUD_FABRIC_VERDICT_EN_ATTENTE_V1 -- le job « Bouchaud profil » d'un tag
`ci-fabric/PROFIL/SHA/branche` juge des campagnes independantes qu'il vient
de demander ; il peut donc tourner avant leur fin et rendre PENDING. A la fin
de chaque campagne (workflow_run), ce script retrouve le run du tag pour le
meme SHA et la meme branche, verifie que son dernier verdict publie est bien
PENDING (jamais un NO-GO), et rejoue les deux verdicts lies sans relancer les campagnes. Le verdict
recalcule exige les memes preuves : rien n'est assoupli.
"""

import json
import os
import subprocess
import sys
import tempfile
from pathlib import Path


def gh(*args):
    return subprocess.check_output(["gh", *args], text=True)


def api(path, field):
    sortie = gh("api", "--paginate", path, "--jq", f".{field}[] | @json")
    return [json.loads(ligne) for ligne in sortie.splitlines()]


def run_du_tag(repo, sha, branche):
    runs = api(f"repos/{repo}/actions/workflows/bouchaud-ci.yml/runs?head_sha={sha}&event=push&per_page=100",
               "workflow_runs")
    tags = [r for r in runs if r["head_sha"] == sha
            and r["head_branch"].startswith("ci-fabric/")
            and r["head_branch"].endswith(f"/{sha}/{branche}")]
    return max(tags, key=lambda r: r["run_number"], default=None)


def verdict_publie(repo, run):
    nom = f"fabric-merge-verdict-{run['run_attempt']}"
    with tempfile.TemporaryDirectory() as d:
        try:
            gh("run", "download", str(run["id"]), "-R", repo, "-n", nom, "-D", d)
        except subprocess.CalledProcessError:
            return None
        chemin = Path(d) / "fabric-merge-verdict.json"
        return json.loads(chemin.read_text()) if chemin.is_file() else None


def main():
    repo = os.environ["GITHUB_REPOSITORY"]
    sha, branche = os.environ["CAMPAGNE_SHA"], os.environ["CAMPAGNE_BRANCHE"]
    run = run_du_tag(repo, sha, branche)
    if run is None:
        print(f"RELANCE_SANS_OBJET aucun tag ci-fabric pour {sha[:12]} {branche}")
        return 0
    if run["status"] != "completed" or run["conclusion"] == "success":
        print(f"RELANCE_SANS_OBJET run={run['id']} status={run['status']} conclusion={run['conclusion']}")
        return 0
    verdict = verdict_publie(repo, run)
    decision = (verdict or {}).get("decision")
    if decision != "PENDING" or verdict.get("sha") != sha:
        print(f"RELANCE_REFUSEE run={run['id']} decision={decision} (seul un verdict PENDING se relance)")
        return 0
    # GitHub recopie les jobs réussis dans la tentative suivante sans
    # republier leurs archives. Rejouer le verdict de périmètre et son
    # dépendant garantit que fabric-verdict-N et le profil portent le même N.
    jobs = api(f"repos/{repo}/actions/runs/{run['id']}/jobs?filter=latest&per_page=100", "jobs")
    scope = [j for j in jobs if j["name"] == "Bouchaud Fabric (périmètre migré)"]
    if (len(scope) != 1 or scope[0]["head_sha"] != sha
            or scope[0]["run_attempt"] != run["run_attempt"]
            or scope[0]["status"] != "completed" or scope[0]["conclusion"] != "success"):
        print(f"RELANCE_REFUSEE run={run['id']} périmètre absent, ambigu ou non validé")
        return 1
    gh("run", "rerun", "--job", str(scope[0]["id"]), "-R", repo)
    print(f"RELANCE_VERDICT run={run['id']} tentative_precedente={run['run_attempt']}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
