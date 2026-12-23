"""BOUCHAUD_CI_BASE_PREMIER_PUSH_V1 : le premier push d'une branche classe TOUTE la serie.

GitHub donne `before = 000...0` au premier push d'une branche. Le classificateur
retombait sur `head^` : une serie [noyau, documentation] etait classee
« documentation seule » et la compilation sautee. Ce test rejoue ce cas dans un
depot git temporaire.
"""
import json
import os
import shutil
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

CLASSE = Path(__file__).resolve().parents[1] / "classify_changes.py"
ZERO = "0" * 40


def git(depot, *args):
    env = dict(os.environ, GIT_AUTHOR_NAME="t", GIT_AUTHOR_EMAIL="t@t", GIT_COMMITTER_NAME="t",
               GIT_COMMITTER_EMAIL="t@t")
    return subprocess.run(["git", "-C", str(depot), *args], check=True, capture_output=True, text=True,
                          env=env).stdout.strip()


def ecrit(depot, chemin, texte):
    p = Path(depot) / chemin
    p.parent.mkdir(parents=True, exist_ok=True)
    p.write_text(texte, encoding="utf-8")


class PremierPush(unittest.TestCase):
    def setUp(self):
        self.d = tempfile.mkdtemp(prefix="classe-")
        git(self.d, "init", "-q", "-b", "main")
        ecrit(self.d, "README.md", "x\n")
        git(self.d, "add", "-A")
        git(self.d, "commit", "-qm", "base")
        git(self.d, "checkout", "-qb", "claude/serie")
        ecrit(self.d, "src/kernel/x.rs", "fn f() {}\n")
        git(self.d, "add", "-A")
        git(self.d, "commit", "-qm", "noyau")
        ecrit(self.d, "docs/note.md", "doc\n")
        git(self.d, "add", "-A")
        git(self.d, "commit", "-qm", "doc")

    def classe(self, base):
        sortie = Path(self.d) / "sortie"
        sortie.write_text("")
        subprocess.run([sys.executable, str(CLASSE), "--base", base, "--head", "HEAD"], cwd=self.d, check=True,
                       capture_output=True, text=True, env=dict(os.environ, GITHUB_OUTPUT=str(sortie)))
        return dict(l.split("=", 1) for l in sortie.read_text().split("\n") if "=" in l)

    def test_premier_push_classe_toute_la_serie(self):
        r = self.classe(ZERO)
        self.assertEqual(r["kernel"], "true", r)
        self.assertEqual(r["docs_only"], "false", r)

    def test_push_suivant_classe_son_delta(self):
        # Push suivant : `before` est l'ancienne tete, seul le commit doc change.
        r = self.classe(git(self.d, "rev-parse", "HEAD^"))
        self.assertEqual(r["docs_only"], "true", r)


class MainSansTrou(unittest.TestCase):
    """BOUCHAUD_CI_MAIN_SANS_TROU_V1 : deux fusions rapprochees, la premiere annulee."""

    setUp = PremierPush.setUp

    def classe(self, vert=None, conclusion="success", panne=False, evenement="push"):
        git(self.d, "checkout", "-q", "-B", "main", "claude/serie")
        outils = Path(self.d) / "outils"
        outils.mkdir()
        reponse = outils / "reponse.json"
        runs = [{"head_sha": vert, "conclusion": conclusion}] if vert else []
        reponse.write_text(json.dumps({"workflow_runs": runs}))
        gh = outils / "gh"
        gh.write_text("#!/bin/sh\nexit 1\n" if panne else f"#!/bin/sh\ncat '{reponse}'\n")
        gh.chmod(0o755)
        sortie = Path(self.d) / "sortie"
        sortie.write_text("")
        env = dict(os.environ, GITHUB_OUTPUT=str(sortie), GITHUB_EVENT_NAME=evenement, GITHUB_REF="refs/heads/main",
                   GITHUB_REPOSITORY="a/b", PATH=f"{outils}:{os.environ['PATH']}")
        subprocess.run([sys.executable, str(CLASSE), "--base", git(self.d, "rev-parse", "HEAD^"), "--head", "HEAD",
                        "--main-depuis-vert", "x.yml"], cwd=self.d, check=True, capture_output=True, env=env)
        return dict(l.split("=", 1) for l in sortie.read_text().split("\n") if "=" in l)

    def test_la_fusion_annulee_est_rattrapee(self):
        r = self.classe(vert=git(self.d, "rev-parse", "HEAD~2"))
        self.assertEqual((r["kernel"], r["userland"]), ("true", "false"), r)

    def test_le_delta_seul_si_le_precedent_est_vert(self):
        r = self.classe(vert=git(self.d, "rev-parse", "HEAD^"))
        self.assertEqual((r["kernel"], r["docs_only"]), ("false", "true"), r)

    def test_sans_vert_connu_tout_est_joue(self):
        for cas in ({}, {"panne": True}, {"vert": "1" * 40},
                    {"vert": git(self.d, "rev-parse", "HEAD^"), "conclusion": "cancelled"}):
            with self.subTest(cas=cas):
                r = self.classe(**cas)
                self.assertEqual((r["kernel"], r["userland"]), ("true", "true"), r)
                shutil.rmtree(Path(self.d) / "outils")

    def test_une_pr_garde_sa_base(self):
        r = self.classe(panne=True, evenement="pull_request")
        self.assertEqual(r["docs_only"], "true", r)


if __name__ == "__main__":
    unittest.main()
