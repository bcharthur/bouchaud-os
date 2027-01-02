import json
from pathlib import Path
import subprocess
import tarfile
import tempfile
import unittest
from unittest.mock import patch

import point_reprise as pr


class Point(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        base = Path(tmp.name)
        self.repo, self.out, self.plan = base / "travail", base / "preuves", base / "plan"
        self.repo.mkdir()
        self.plan.write_text(json.dumps({"worktrees": [str(self.repo)], "prochaine_action": "tester"}))
        self.git("init", "-q")
        self.f = self.repo / "source"
        self.f.write_text("base")
        self.git("add", "source")
        self.git("-c", "user.name=Test", "-c", "user.email=test@example.invalid",
                 "commit", "-qm", "base")
        self.f.write_text("index")
        self.git("add", "source")
        self.f.write_bytes(b"travail\x00")
        (self.repo / "nouveau fichier").write_bytes(b"abc\0")
        (self.repo / "lien").symlink_to("source")

    def git(self, *args):
        return pr.git(self.repo, *args)

    def test_relecture(self):
        path = pr.checkpoint(self.out, self.plan)
        self.assertEqual(pr.checkpoint(self.out, self.plan), path)
        self.assertEqual(self.git("show", ":source"), b"index")
        state = json.loads(path.read_text())["worktrees"][0]
        copie = self.out.parent / "copie"
        subprocess.run(["git", "clone", "-q", str(self.repo), str(copie)], check=True)
        for key in ["index", "travail", "non_suivis"]:
            objet = self.out / "objets" / state[key]
            self.assertEqual(pr.digest(objet), state[key])
            if key == "non_suivis":
                with tarfile.open(objet) as a:
                    a.extractall(copie, filter="data")
            else:
                pr.git(copie, "apply", *(["--index"] if key == "index" else []), str(objet))
        self.assertEqual(pr.git(copie, "show", ":source"), b"index")
        self.assertEqual((copie / "source").read_bytes(), self.f.read_bytes())
        self.assertEqual((copie / "nouveau fichier").read_bytes(), b"abc\0")
        self.assertTrue((copie / "lien").is_symlink())

    def test_relecture_configuration_locale(self):
        for cle, valeur in (("diff.noprefix", "true"), ("diff.mnemonicPrefix", "true"),
                            ("color.ui", "always"), ("diff.srcPrefix", "avant/source/"),
                            ("diff.dstPrefix", "apres/source/")):
            self.git("config", cle, valeur)
        self.test_relecture()

    def test_interruption(self):
        premier = pr.checkpoint(self.out, self.plan)
        self.f.write_text("changement")
        with patch.object(pr, "sync_dir", side_effect=OSError("coupure simulée")):
            with self.assertRaises(OSError):
                pr.checkpoint(self.out, self.plan)
        self.assertEqual((self.out / "dernier.json").resolve(), premier)
        self.assertNotEqual(pr.checkpoint(self.out, self.plan), premier)

    def test_corruption(self):
        point = pr.checkpoint(self.out, self.plan)
        objet = json.loads(point.read_text())["worktrees"][0]["travail"]
        (self.out / "objets" / objet).write_bytes(b"erreur")
        with self.assertRaises(ValueError):
            pr.checkpoint(self.out, self.plan)


if __name__ == "__main__":
    unittest.main()
