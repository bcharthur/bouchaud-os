"""Préparer la publication d'une PR interne et de sa preuve FULL en un push."""
import argparse
import json
import subprocess

from fabric_pr_gate import required_profile


def git(*args):
    return subprocess.check_output(["git", *args], text=True).strip()


def contient(sha, tete):
    return subprocess.run(["git", "merge-base", "--is-ancestor", sha, tete],
                          stderr=subprocess.DEVNULL).returncode == 0


def publier(prs, appliquer=False):
    branche = git("branch", "--show-current")
    if not branche or branche == "main" or git("status", "--porcelain"):
        raise SystemExit("Une branche de travail propre est nécessaire.")
    tete = git("rev-parse", "HEAD")
    candidates = [p for p in prs if p["headRefName"] == branche and not p["isCrossRepository"]]
    if len(candidates) != 1 or candidates[0]["isDraft"]:
        raise SystemExit("PR interne ouverte et prête requise.")
    pr = candidates[0]
    dist = pr["headRefOid"]
    base = pr["baseRefOid"]
    if not contient(dist, tete) or not contient(base, tete):
        raise SystemExit("Intégrer la branche distante et main avant publication.")
    for autre in prs:
        if (autre["number"] != pr["number"] and not autre["isCrossRepository"]
                and contient(autre["headRefOid"], tete)
                and not contient(autre["headRefOid"], base)):
            raise SystemExit(f"PR empilée : fusionner #{autre['number']} dans main en premier.")

    profil = required_profile(base)
    ref = f"refs/heads/{branche}"
    tag = f"refs/tags/ci-fabric/FULL/{tete}/{branche}"
    refs = {nom: sha for sha, nom in (ligne.split() for ligne in
            git("ls-remote", "--refs", "origin", "refs/heads/main", ref, tag).splitlines())}
    if refs.get("refs/heads/main") != base or refs.get(ref) != dist:
        raise SystemExit("Références distantes modifiées, publication refusée.")
    specs = [f"{tete}:{ref}"] if tete != dist else []
    if profil == "FULL":
        if tag in refs and refs[tag] != tete:
            raise SystemExit("Tag contradictoire, aucune preuve remplacée.")
        if tag not in refs:
            specs.append(f"{tete}:{tag}")
    print(f"#{pr['number']} {profil} {tete}", *specs, sep="\n")
    if not specs:
        print("Déjà publié, aucune campagne à lancer.")
    elif appliquer:
        # Aucun push forcé. Une branche divergente fait échouer tout le lot.
        subprocess.run(["git", "push", "--atomic", "origin", *specs], check=True)
    else:
        print("Simulation, aucune écriture.")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--publier", action="store_true")
    args = parser.parse_args()
    lignes = subprocess.check_output([
        "gh", "api", "--paginate",
        "repos/bcharthur/bouchaud-os/pulls?base=main&state=open&per_page=100",
        "--jq", '.[] | {number,headRefName:.head.ref,headRefOid:.head.sha,'
        'baseRefOid:.base.sha,isCrossRepository:(.head.repo.id != .base.repo.id),'
        'isDraft:.draft} | @json',
    ], text=True)
    prs = [json.loads(ligne) for ligne in lignes.splitlines()]
    publier(prs, args.publier)


if __name__ == "__main__":
    main()
