"""Les limites réellement allouées protègent l’admission des campagnes SMP."""
from pathlib import Path
import tempfile
import unittest

from p13_kvm_host_preflight import compte_coeurs_physiques, controle, exigences, quota_cpus, quotas_parents


class QuotasHote(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.racine = Path(temp.name) / "cgroup"
        self.unite = self.racine / "system.slice" / "runner.service"
        self.unite.mkdir(parents=True)
        (self.racine / "cgroup.controllers").write_text("cpu cpuset")
        self.proc = Path(temp.name) / "proc"
        self.proc.mkdir()
        (self.proc / "cgroup").write_text("0::/system.slice/runner.service\n")
        self.montage = self.proc / "mountinfo"
        self.montage.write_text(f"1 0 0:1 / {self.racine} rw - cgroup2 cgroup2 rw\n")

    def minimum(self):
        limites = quotas_parents(self.proc, self.racine)
        return min((q for texte in limites.values() if (q := quota_cpus(texte)) is not None), default=None)

    def test_quota_parent_refuse_smp8(self):
        (self.racine / "cpu.max").write_text("max 100000")
        (self.unite.parent / "cpu.max").write_text("400000 100000")
        (self.unite / "cpu.max").write_text("800000 100000")
        self.assertEqual(self.minimum(), 4)
        self.assertTrue(controle(8, self.minimum(), 8, True, [], True, 0))
        self.assertEqual(controle(4, self.minimum(), 4, True, [], True, 0), [])

    def test_quota_racine_et_service(self):
        (self.racine / "cpu.max").write_text("1000000 100000")
        (self.unite / "cpu.max").write_text("800000 100000")
        self.assertEqual(self.minimum(), 8)
        self.assertEqual(controle(8, self.minimum(), 8, True, [], True, 0), [])

    def test_cgroup_incomplet_refuse(self):
        self.montage.write_text(f"1 0 0:1 /system.slice {self.racine} rw - cgroup2 cgroup2 rw\n")
        with self.assertRaises(ValueError):
            quotas_parents(self.proc, self.racine)

    def test_pas_de_quota_chiffre(self):
        (self.unite / "cpu.max").write_text("max 100000")
        self.assertIsNone(self.minimum())

    def test_quota_malforme_refuse(self):
        (self.unite / "cpu.max").write_text("max 0")
        self.assertEqual(self.minimum(), 0)
        self.assertTrue(controle(8, self.minimum(), 8, True, [], True, 0))

    def test_affinite_smp4_insuffisante_meme_sans_quota(self):
        self.assertTrue(controle(2, None, 4, True, [], True, 0))
        self.assertIsNone(compte_coeurs_physiques([0, 1], self.racine))


class Exigences(unittest.TestCase):
    def test_smp8_heberge_est_une_classe_nommee(self):
        e = exigences(True, 8, True)
        self.assertEqual(e, {"natif": False, "capacite_min": 4, "dedie": False, "classe": "SMP8_TCG_HEBERGE"})

    def test_dedie_inchange(self):
        d = exigences(True, 8, False)
        self.assertEqual((d["classe"], d["natif"], d["dedie"], d["capacite_min"]), ("SMP8_DEDIE", True, True, 8))
        self.assertTrue(exigences(False, 4, False)["natif"])
        self.assertFalse(exigences(True, 4, False)["natif"])

    def test_heberge_refuse_hors_endurance_smp8(self):
        for args in ((False, 8, True), (True, 4, True)):
            with self.assertRaises(ValueError):
                exigences(*args)
