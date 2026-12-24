import os
from pathlib import Path
import sys
import unittest
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import fabric_relance_verdict as relance


class Relance(unittest.TestCase):
    job = dict(id=73, name="Bouchaud Fabric (périmètre migré)", status="completed",
               conclusion="success", head_sha="abc", run_attempt=2)

    def commande(self, jobs, decision="PENDING"):
        run = dict(id=12, status="completed", conclusion="failure", run_attempt=2)
        with patch.dict(os.environ, GITHUB_REPOSITORY="a/b", CAMPAGNE_SHA="abc",
                        CAMPAGNE_BRANCHE="fix"), patch.object(relance, "run_du_tag", return_value=run), \
                patch.object(relance, "verdict_publie", return_value=dict(sha="abc", decision=decision)), \
                patch.object(relance, "api", return_value=jobs), patch.object(relance, "gh") as gh:
            relance.main()
            return gh

    def test_rejoue_uniquement_le_perimetre_et_son_dependant(self):
        self.commande([self.job]).assert_called_once_with("run", "rerun", "--job", "73", "-R", "a/b")

    def test_refus_sans_perimetre_valide(self):
        for jobs in ([], [self.job, self.job], [dict(self.job, head_sha="autre")],
                     [dict(self.job, run_attempt=1)], [dict(self.job, conclusion="failure")]):
            self.commande(jobs).assert_not_called()

    def test_pas_de_relance_sur_un_refus(self):
        self.commande([self.job], "NO-GO").assert_not_called()
