#!/usr/bin/env python3
"""Classe les fichiers modifies pour piloter la CI Bouchaud OS.

Le script n'utilise aucune action tierce. Il fonctionne pour pull_request,
push et workflow_dispatch. Les sorties sont ecrites dans GITHUB_OUTPUT.
"""
from __future__ import annotations

import argparse
import json
import os
import subprocess
from pathlib import Path

from fabric_plan import plan

ZERO = "0" * 40


def git(*args: str) -> str:
    out = subprocess.check_output(["git", *args], text=True)
    return out if "-z" in args else out.strip()


def base_de_branche(head: str) -> str | None:
    """Base d'une branche poussee pour la premiere fois : sa bifurcation de main.

    BOUCHAUD_CI_BASE_PREMIER_PUSH_V1 : au premier push d'une branche, GitHub
    donne `before = 000...0`. Le repli historique sur `head^` ne classait que le
    DERNIER commit : une serie dont le dernier commit ne touche que la
    documentation sautait la compilation et les garde-fous -- un vert qui ne
    disait rien des commits precedents. La base est donc la bifurcation de
    `main`, et a defaut (main absent, ou head sur main) `head^`.
    """
    for ref in ("origin/main", "main"):
        try:
            mb = git("merge-base", ref, head)
        except subprocess.CalledProcessError:
            continue
        if mb and mb != git("rev-parse", head):
            return mb
    return None


def dernier_vert(workflow: str, head: str) -> str | None:
    """Dernier ancetre de `head` dont la campagne `workflow` de main est verte.

    BOUCHAUD_CI_MAIN_SANS_TROU_V1 : une fusion annule la campagne en attente de
    la precedente. Classer contre le commit precedent laissait donc sans aucun
    essai les bancs des fusions rapprochees. Sont exclus les lancements manuels,
    qui peuvent ne jouer qu'une partie des bancs.
    """
    depot = os.environ.get("GITHUB_REPOSITORY", "")
    try:
        r = subprocess.run(
            ["gh", "api", f"repos/{depot}/actions/workflows/{workflow}/runs"
             "?branch=main&event=push&status=success&per_page=50"],
            check=True, capture_output=True, text=True, timeout=60)
        runs = json.loads(r.stdout)["workflow_runs"]
        shas = [str(run["head_sha"]) for run in runs if run["conclusion"] == "success"]
    except (OSError, subprocess.SubprocessError, ValueError, KeyError, TypeError) as erreur:
        print(f"dernier vert illisible : {type(erreur).__name__}")
        return None
    for sha in shas:
        if sha != head and subprocess.run(["git", "merge-base", "--is-ancestor", sha, head],
                                          capture_output=True).returncode == 0:
            return sha
    return None


def changed_files(base: str | None, head: str) -> list[str]:
    if not base or base == ZERO:
        base = base_de_branche(head)
    if not base:
        try:
            base = git("rev-parse", f"{head}^")
        except subprocess.CalledProcessError:
            return [p for p in git("ls-files").splitlines() if p]
    try:
        out = git("diff", "--no-renames", "--name-only", "-z", f"{base}...{head}")
    except subprocess.CalledProcessError:
        out = git("diff", "--no-renames", "--name-only", "-z", base, head)
    return [p for p in out.split("\0") if p]


def any_match(paths: list[str], prefixes: tuple[str, ...] = (), exact: tuple[str, ...] = (), suffixes: tuple[str, ...] = ()) -> bool:
    for path in paths:
        if path in exact:
            return True
        if prefixes and path.startswith(prefixes):
            return True
        if suffixes and path.endswith(suffixes):
            return True
    return False


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--base", default="")
    ap.add_argument("--head", default="HEAD")
    ap.add_argument("--all", action="store_true", help="force toutes les categories")
    ap.add_argument("--main-depuis-vert", metavar="WORKFLOW", default="",
                    help="push sur main : classer depuis la derniere campagne verte, sinon tout")
    args = ap.parse_args()

    if (args.main_depuis_vert and not args.all and os.environ.get("GITHUB_EVENT_NAME") == "push"
            and os.environ.get("GITHUB_REF") == "refs/heads/main"):
        args.base = dernier_vert(args.main_depuis_vert, git("rev-parse", args.head)) or ""
        args.all = not args.base
        print(f"main : base={args.base or 'aucune campagne verte, tout est joue'}")
    paths = changed_files(args.base or None, args.head)
    forced = args.all or not paths

    workflow = forced or any_match(paths, prefixes=(".github/", "tools/ci/"))
    kernel = forced or any_match(
        paths,
        prefixes=(
            "src/", "targets/", ".cargo/", "tools/gui/", "tools/smp/",
            "tools/exec/", "tools/net/",
        ),
        exact=("Cargo.toml", "Cargo.lock", "rust-toolchain.toml", "x86_64-bouchaud_os.json"),
    )
    browser_engine = forced or any_match(
        paths,
        prefixes=("tools/userland/navigateur/",),
        exact=("tools/userland/test-moteur.sh", "tools/userland/build-quickjs.sh", "tools/userland/verifie-hote.sh"),
    )
    ladybird = forced or any_match(paths, prefixes=("tools/ladybird/",), exact=("third_party/UPSTREAM.md",))
    userland = forced or any_match(
        paths,
        prefixes=("tools/userland/", "userland/", "assets/", "fonts/"),
    )
    windows = forced or any_match(paths, suffixes=(".ps1", ".psm1", ".cmd", ".bat"))
    health = forced or any_match(paths, prefixes=("tools/health/",))
    mm = forced or any_match(
        paths,
        prefixes=("src/kernel/memory/", "src/kernel/process/", "src/kernel/scheduler/"),
        exact=("src/fs/backing.rs", "src/drivers/ata.rs", "tools/userland/mmstress.c", "tools/userland/build-mmstress.sh"),
    )
    primitives = forced or any_match(
        paths,
        prefixes=("src/compat/linux/", "src/kernel/abi/", "src/fs/"),
        exact=("src/drivers/ata.rs",),
    ) or any("probe" in Path(p).name for p in paths if p.startswith("tools/userland/"))
    docs_only = bool(paths) and all(p.startswith(("docs/", ".github/ISSUE_TEMPLATE/")) or p in {"README.md", "STATUS.md"} for p in paths)

    # Les workflows eux-memes doivent pouvoir prouver leur nouvelle configuration.
    if workflow:
        kernel = browser_engine = windows = True
        health = mm = primitives = True

    outputs = {
        "workflow": workflow,
        "kernel": kernel,
        "browser_engine": browser_engine,
        "ladybird": ladybird,
        "userland": userland,
        "windows": windows,
        "health": health,
        "mm": mm,
        "primitives": primitives,
        "docs_only": docs_only,
        "any_runtime": kernel or browser_engine or ladybird or userland or health or mm or primitives,
    }

    fabric = plan(paths, exhaustive=forced)
    print("Plan Fabric:", json.dumps(fabric, ensure_ascii=False))
    print("Fichiers modifies:")
    for path in paths:
        print(f"  - {path}")
    print("\nClassification:")
    for key, value in outputs.items():
        print(f"  {key:16} = {str(value).lower()}")

    output_path = os.environ.get("GITHUB_OUTPUT")
    if output_path:
        with open(output_path, "a", encoding="utf-8") as f:
            for key, value in outputs.items():
                f.write(f"{key}={str(value).lower()}\n")
            f.write("fabric_plan=" + json.dumps(fabric, ensure_ascii=True) + "\n")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
