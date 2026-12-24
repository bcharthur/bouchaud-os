#!/usr/bin/env python3
"""Check independent qualification runs for the exact commit under review."""
import argparse
from collections import Counter
import json
import os
import re
import hashlib
from pathlib import Path
import subprocess


REGISTRY = Path(__file__).with_name("fabric_contracts.json")
QUALIFICATION = json.loads(REGISTRY.read_text())["qualification"]
PROFILES = QUALIFICATION["profiles"]


def api(path, field):
    output = subprocess.check_output(
        ["gh", "api", "--paginate", path, "--jq", f".{field}[] | @json"], text=True,
    )
    return [json.loads(line) for line in output.splitlines()]


def latest_run(repo, sha, branch, workflow, any_branch=False):
    path = f"repos/{repo}/actions/workflows/{workflow}/runs"
    runs = api(f"{path}?head_sha={sha}&event=workflow_dispatch&per_page=100", "workflow_runs")
    matches = [
        run for run in runs
        if run["head_sha"] == sha and (any_branch or run["head_branch"] == branch)
        and run["event"] == "workflow_dispatch"
        and run["path"] == f".github/workflows/{workflow}"
        and (
            workflow != "ladybird-native-browser.yml"
            or (
                run["name"] == "ladybird-native-browser"
                and not (run.get("display_title") or "").startswith("ladybird-artefact ")
            )
        )
    ]
    return max(matches, key=lambda item: item["run_number"], default=None)


def evidence(repo, sha, branch, workflow, required, artifacts=()):
    run = latest_run(repo, sha, branch, workflow)
    if run is None:
        return {"status": "MISSING"}
    proof = {"run": run["id"], "attempt": run["run_attempt"], "status": "FAIL"}
    # BOUCHAUD_FABRIC_VERDICT_EN_ATTENTE_V1 : une campagne encore en file ou
    # en cours n'a pas echoue -- elle n'a pas fini. La classer FAIL rendait un
    # NO-GO definitif sur des preuves qui allaient passer (run 46962165883 :
    # Ladybird en cours, endurance en file). PENDING n'est jamais un succes.
    if run["status"] != "completed":
        return {**proof, "status": "PENDING", "conclusion": run["conclusion"], "run_status": run["status"]}
    if run["conclusion"] != "success":
        return {**proof, "conclusion": run["conclusion"], "run_status": run["status"]}
    jobs = api(
        f"repos/{repo}/actions/runs/{proof['run']}/jobs?filter=latest&per_page=100",
        "jobs",
    )
    counts = Counter(job["name"] for job in jobs)
    succeeded = {job["name"] for job in jobs if job["status"] == "completed" and job["conclusion"] == "success"}
    missing = [name for name in required if counts[name] != 1 or name not in succeeded]
    archives = artifact_report(repo, run, artifacts) if artifacts and not missing else {}
    return {
        **proof, "status": "FAIL" if missing or archives.get("status") == "FAIL" else "PASS",
        "missing_jobs": missing, "archives": archives,
    }


def local_evidence(repo, sha, context):
    """BOUCHAUD_ENDURANCE_PRECISION_SEPAREE_V1 : une preuve LOCALE sur le SHA exact.

    Publiee par `tools/ci/reliability/preuve_reveils_locale.py` : un paquet en
    asset de release et un statut de commit qui en annonce l'empreinte. Le
    statut seul ne prouve rien : le paquet est telecharge et reverifie
    (`reliability/preuve_locale.verifie_paquet` : SHA, image de la CI pour ce
    SHA, journal complet et non tronque, verdict, ressources). Elle est
    exigee, mais jamais confondue avec une campagne GitHub : `niveau`
    LOCAL_KVM, `independante` faux. Seul le DERNIER statut du contexte compte.
    """
    spec = QUALIFICATION["local_proofs"][context]
    proof = {"niveau": spec["niveau"], "independante": spec["independante"], "status": "MISSING"}
    statuses = [item for item in api(f"repos/{repo}/commits/{sha}/statuses?per_page=100", "")
                if item.get("context") == context]
    if not statuses:
        return proof
    latest = max(statuses, key=lambda item: (item["created_at"], item["id"]))
    creator = (latest.get("creator") or {}).get("login")
    description = latest.get("description") or ""
    proof.update({"id": latest["id"], "state": latest["state"], "creator": creator,
                  "description": description, "target_url": latest.get("target_url")})
    if creator not in spec["signataires"] or not description.startswith(spec["prefixe_description"]):
        proof["status"] = "FAIL"
        return proof
    if latest["state"] == "pending":
        proof["status"] = "PENDING"
        return proof
    if latest["state"] != "success":
        proof["status"] = "FAIL"
        return proof
    announced = re.search(r"paquet=([0-9a-f]{64})", description)
    url = latest.get("target_url") or ""
    if not announced or not re.fullmatch(rf"https://api\.github\.com/repos/{re.escape(repo)}/releases/assets/\d+", url):
        proof.update(status="FAIL", raisons=["statut sans paquet de preuve verifiable"])
        return proof
    import sys
    sys.path.insert(0, str(Path(__file__).with_name("reliability")))
    from preuve_locale import verifie_paquet
    bundle = subprocess.check_output(["gh", "api", "-H", "Accept: application/octet-stream", url])
    reasons = verifie_paquet(bundle, sha, announced.group(1), ci_image_sha256(repo, sha), spec["smp"])
    proof.update(status="FAIL" if reasons else "PASS", raisons=reasons, paquet=announced.group(1))
    return proof


def ci_image_sha256(repo, sha):
    """L'empreinte de l'image `endurance-bootimage` construite par la CI pour ce SHA."""
    import io
    import zipfile
    run = latest_run(repo, sha, None, "endurance.yml", any_branch=True)
    if run is None:
        return ""
    listed = api(f"repos/{repo}/actions/runs/{run['id']}/artifacts?per_page=100", "artifacts")
    matches = [item for item in listed if item["name"] == "endurance-bootimage" and not item.get("expired")]
    if len(matches) != 1:
        return ""
    archive = subprocess.check_output(["gh", "api", f"repos/{repo}/actions/artifacts/{matches[0]['id']}/zip"])
    with zipfile.ZipFile(io.BytesIO(archive)) as bundle:
        if bundle.read("endurance-revision.txt").decode().strip() != sha:
            return ""
        line = bundle.read("endurance-bootimage.sha256").decode().split()
    return line[0] if line else ""


def artifact_report(repo, run, required, scope_attempt=None):
    listed = api(f"repos/{repo}/actions/runs/{run['id']}/artifacts?per_page=100", "artifacts")
    checked = {}
    missing = []
    for template in required:
        name = template.format(sha=run["head_sha"], attempt=scope_attempt or run["run_attempt"])
        matches = [item for item in listed if item["name"] == name]
        if len(matches) != 1 or not valid_artifact(matches[0], run, since=run.get("created_at")) or not verify_download(repo, matches[0]):
            missing.append(name)
        else:
            checked[name] = {key: matches[0][key] for key in ("id", "digest")}
    return {"status": "FAIL" if missing else "PASS", "missing": missing, "checked": checked}


def valid_artifact(artifact, run, *, since=None):
    source = artifact.get("workflow_run") or {}
    return (
        not artifact.get("expired", True) and artifact.get("size_in_bytes", 0) > 0
        and source.get("id") == run["id"] and source.get("head_sha") == run["head_sha"]
        and re.fullmatch(r"sha256:[0-9a-f]{64}", artifact.get("digest") or "") is not None
        and artifact["created_at"] >= (since or run["run_started_at"])
    )


def verify_download(repo, artifact):
    path = f"repos/{repo}/actions/artifacts/{artifact['id']}/zip"
    with subprocess.Popen(["gh", "api", path], stdout=subprocess.PIPE) as download:
        digest = hashlib.file_digest(download.stdout, "sha256").hexdigest()
        return download.wait() == 0 and artifact["digest"] == f"sha256:{digest}"


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("profile", choices=PROFILES)
    args = parser.parse_args()
    sha = os.environ["GITHUB_SHA"]
    branch = os.environ.get("FABRIC_PROOF_BRANCH") or os.environ["GITHUB_REF_NAME"]
    repo = os.environ["GITHUB_REPOSITORY"]
    requirements = PROFILES[args.profile]
    results = {
        variable: {"status": "PASS" if os.environ.get(variable) == "success" else "FAIL"}
        for variable in requirements["current"]
    }
    if "FABRIC_RESULT" in results and os.environ.get("FABRIC_INPUT") != "all":
        results["FABRIC_RESULT"]["status"] = "FAIL"
    if all(proof["status"] == "PASS" for proof in results.values()):
        try:
            run_id = os.environ["GITHUB_RUN_ID"]
            run = json.loads(subprocess.check_output(
                ["gh", "api", f"repos/{repo}/actions/runs/{run_id}"], text=True,
            ))
            if run["head_sha"] != sha or str(run["run_attempt"]) != os.environ["GITHUB_RUN_ATTEMPT"]:
                raise ValueError("Identité du run courant incohérente")
            scope_attempt = os.environ.get("FABRIC_VERDICT_ATTEMPT")
            if "FABRIC_RESULT" in results and not (scope_attempt or "").isdigit():
                raise ValueError("Tentative du verdict Fabric absente")
            results["current-archives"] = artifact_report(
                repo, run, requirements["current_artifacts"], scope_attempt,
            )
        except (KeyError, ValueError, subprocess.CalledProcessError) as error:
            results["current-archives"] = {"status": "ERROR", "type": type(error).__name__}
    for workflow in requirements["campaigns"]:
        campaign = QUALIFICATION["campaigns"][workflow]
        try:
            results[workflow] = evidence(repo, sha, branch, workflow, campaign["jobs"], campaign["artifacts"])
        except (KeyError, ValueError, subprocess.CalledProcessError) as error:
            results[workflow] = {"status": "ERROR", "type": type(error).__name__}
    for context in requirements.get("local_proofs", []):
        try:
            results[context] = local_evidence(repo, sha, context)
        except (KeyError, ValueError, subprocess.CalledProcessError) as error:
            results[context] = {"status": "ERROR", "type": type(error).__name__}
    success = bool(results) and all(proof["status"] == "PASS" for proof in results.values())
    en_attente = not success and all(proof["status"] in ("PASS", "PENDING") for proof in results.values())
    result = {
        "sha": sha, "branch": branch, "profile": args.profile,
        "registry_sha256": hashlib.sha256(REGISTRY.read_bytes()).hexdigest(),
        "run_id": os.environ["GITHUB_RUN_ID"], "attempt": os.environ["GITHUB_RUN_ATTEMPT"],
        "decision": f"{args.profile}_PASS" if success else ("PENDING" if en_attente else "NO-GO"),
        "proofs": results,
    }
    output = json.dumps(result, ensure_ascii=False, indent=2) + "\n"
    print(output, end="")
    Path("fabric-merge-verdict.json").write_text(output)
    return 0 if success else 1


if __name__ == "__main__":
    raise SystemExit(main())
