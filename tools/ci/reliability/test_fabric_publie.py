"""Publications Fabric sur un dépôt local isolé, sans accès à GitHub."""
import os
from pathlib import Path
import sys
import tempfile
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from fabric_publie import git, publier


class Publication(unittest.TestCase):
    def setUp(self):
        dossier = tempfile.TemporaryDirectory()
        self.addCleanup(dossier.cleanup)
        self.addCleanup(os.chdir, os.getcwd())
        os.chdir(dossier.name)
        git("init", "-q", "--bare", "origin")
        git("init", "-q", "-b", "main", "travail")
        os.chdir("travail")
        git("config", "user.name", "Test")
        git("config", "user.email", "test@example.org")
        git("remote", "add", "origin", "../origin")
        git("commit", "--allow-empty", "-qm", "base")
        base = git("rev-parse", "HEAD")
        git("checkout", "-qb", "fix/test")
        git("push", "-q", "origin", "main", "fix/test")
        self.pr = dict(number=1, headRefName="fix/test", headRefOid=base,
                       baseRefOid=base, isCrossRepository=False, isDraft=False)
        Path("src/compat/linux").mkdir(parents=True)
        Path("src/compat/linux/file.rs").touch()
        git("add", ".")
        git("commit", "-qm", "test")
        self.sha = git("rev-parse", "HEAD")
        self.tag = f"refs/tags/ci-fabric/FULL/{self.sha}/fix/test"

    def test_atomique_et_idempotent(self):
        publier([self.pr])
        self.assertFalse(git("ls-remote", "origin", self.tag))
        publier([self.pr], True)
        self.assertEqual(git("ls-remote", "origin", self.tag).split()[0], self.sha)
        self.assertEqual(git("ls-remote", "origin", "refs/heads/fix/test").split()[0], self.sha)
        publier([dict(self.pr, headRefOid=self.sha)], True)

    def test_tag_manquant(self):
        git("push", "-q", "origin", "HEAD")
        publier([dict(self.pr, headRefOid=self.sha)], True)
        self.assertEqual(git("ls-remote", "origin", self.tag).split()[0], self.sha)

    def test_empilement(self):
        autre = dict(self.pr, number=2, headRefName="fix/base", headRefOid=self.sha)
        with self.assertRaisesRegex(SystemExit, "empilée"):
            publier([self.pr, autre], True)
        self.assertFalse(git("ls-remote", "origin", self.tag))

    def test_tete_distante_modifiee(self):
        git("push", "-q", "origin", "HEAD")
        with self.assertRaisesRegex(SystemExit, "distantes"):
            publier([self.pr], True)

    def test_tag_contradictoire(self):
        git("push", "-q", "origin", "main:" + self.tag)
        with self.assertRaisesRegex(SystemExit, "contradictoire"):
            publier([self.pr], True)
        self.assertEqual(git("ls-remote", "origin", self.tag).split()[0], self.pr["baseRefOid"])

    def test_brouillon(self):
        with self.assertRaisesRegex(SystemExit, "PR interne"):
            publier([dict(self.pr, isDraft=True)], True)
