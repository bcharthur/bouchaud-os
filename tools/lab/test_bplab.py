#!/usr/bin/env python3
"""Les jugements du laboratoire physique (BOUCHAUD_LAB_PHYSIQUE_V1).

Ce qui est defendu : un candidat n'est jamais declare sain, ni qualifie, sur
la foi d'un silence, d'une donnee absente ou d'un autre binaire que le sien.
Et l'hote du labo ne publie ni ne journalise jamais un secret.

Lance par `tools/ci/run_host_tests.sh` (aucun materiel, aucun reseau).
"""
import importlib.util
import json
import os
import stat
import subprocess
import tempfile
import unittest
from pathlib import Path

ICI = Path(__file__).resolve().parent
RACINE = ICI.parents[1]


def charge(conf: Path, donnees: Path):
    os.environ["BOUCHAUD_LAB_CONF"] = str(conf)
    os.environ["BOUCHAUD_LAB_DONNEES"] = str(donnees)
    spec = importlib.util.spec_from_file_location("bplab_sous_test", ICI / "bplab.py")
    m = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(m)
    return m


TMP = tempfile.TemporaryDirectory()
bplab = charge(Path(TMP.name, "conf"), Path(TMP.name, "donnees"))
SHA = "0123456789abcdef0123456789abcdef01234567"


class JugeBascule(unittest.TestCase):
    avant = {"boot_id": 7, "build_commit": "aaaaaaaaaaaa", "health_confirmed": True}

    def test_le_silence_n_est_jamais_un_succes(self):
        self.assertEqual(bplab.juge_bascule(self.avant, {}, SHA), "INJOIGNABLE")

    def test_meme_demarrage_rien_n_est_installe(self):
        self.assertEqual(bplab.juge_bascule(self.avant, dict(self.avant), SHA), "NON_INSTALLE")

    def test_un_autre_binaire_est_un_rollback(self):
        apres = {"boot_id": 8, "build_commit": "aaaaaaaaaaaa", "health_confirmed": True}
        self.assertEqual(bplab.juge_bascule(self.avant, apres, SHA), "ROLLBACK")

    def test_un_commit_inconnu_ou_trop_court_n_est_pas_le_candidat(self):
        for c in ("", "inconnu", "0123", None):
            apres = {"boot_id": 8, "build_commit": c, "health_confirmed": True}
            self.assertEqual(bplab.juge_bascule(self.avant, apres, SHA), "ROLLBACK", c)

    def test_le_candidat_sans_sante_n_est_pas_sain(self):
        apres = {"boot_id": 8, "build_commit": SHA[:12], "health_confirmed": False}
        self.assertEqual(bplab.juge_bascule(self.avant, apres, SHA), "SANS_SANTE")

    def test_recovery(self):
        apres = {"boot_id": 8, "build_commit": SHA[:12], "recovery": True}
        self.assertEqual(bplab.juge_bascule(self.avant, apres, SHA), "RECOVERY")

    def test_candidat_sain(self):
        apres = {"boot_id": 8, "build_commit": SHA[:12], "health_confirmed": True}
        self.assertEqual(bplab.juge_bascule(self.avant, apres, SHA), "CANDIDAT_SAIN")


def vu(boot=8, t=1_000, commit=SHA[:12], sante=True, morts=0, tour2=5, sain=True):
    return {
        "update-status": {"boot_id": boot, "build_commit": commit, "health_confirmed": sante},
        "status": {"t_ns": t, "service_deaths": morts, "process_abnormal_exits": 0,
                   "rx_packets": 900, "rx_rendus_tour2": tour2, "audit": {"sain": sain}},
        "memory": {"ok": True, "cmd": 17, "heap_used": 1},
    }


class JugeReprise(unittest.TestCase):
    """BOUCHAUD_LAB_CANDIDAT_DEFAILLANT_V1 : le seul succes est le retour du
    chargeur au slot qui tournait, sante confirmee."""
    AVANT = {"build_commit": "c53f754a511a", "slot": "A", "boot_id": 1, "health_confirmed": True, "recovery": False}

    def apres(self, **x):
        d = dict(self.AVANT, boot_id=2)
        d.update(x)
        return d

    def test_reprise_demontree(self):
        r = bplab.juge_reprise(self.AVANT, self.apres(), "ROLLBACK")
        self.assertEqual(r["verdict"], "REPRISE_DEMONTREE")

    def test_candidat_qui_tourne_est_un_echec(self):
        r = bplab.juge_reprise(self.AVANT, self.apres(build_commit="deadbeef1234", slot="B"), "CANDIDAT_SAIN")
        self.assertEqual(r["verdict"], "ECHEC")

    def test_autre_slot_est_un_echec(self):
        self.assertEqual(bplab.juge_reprise(self.AVANT, self.apres(slot="B"), "ROLLBACK")["verdict"], "ECHEC")

    def test_sante_non_confirmee_est_un_echec(self):
        self.assertEqual(bplab.juge_reprise(self.AVANT, self.apres(health_confirmed=False), "ROLLBACK")["verdict"], "ECHEC")

    def test_recovery_est_un_echec(self):
        self.assertEqual(bplab.juge_reprise(self.AVANT, self.apres(recovery=True), "ROLLBACK")["verdict"], "ECHEC")

    def test_meme_demarrage_est_un_echec(self):
        self.assertEqual(bplab.juge_reprise(self.AVANT, dict(self.AVANT), "ROLLBACK")["verdict"], "ECHEC")


class Qualification(unittest.TestCase):
    def verdict(self, a, b, serie="BOUCHAUD_BOOT ok\n"):
        return bplab.verdict_qualification(bplab.controles_materiels(a, b, serie, SHA))

    def test_tout_observe_et_bon(self):
        self.assertEqual(self.verdict(vu(), vu(t=2_000)), "QUALIFIE_PHYSIQUE")

    def test_une_donnee_absente_n_est_jamais_un_pass(self):
        self.assertEqual(self.verdict(vu(), {}), "INCOMPLET")
        self.assertEqual(self.verdict(vu(), vu(t=2_000), serie=""), "INCOMPLET")
        self.assertEqual(self.verdict({}, {}), "INCOMPLET")

    def test_chaque_defaut_fait_echouer(self):
        cas = {
            "autre binaire": (vu(commit="bbbbbbbbbbbb"), vu(t=2_000)),
            "sante non confirmee": (vu(sante=False), vu(t=2_000)),
            "service mort": (vu(morts=1), vu(t=2_000)),
            "reseau au premier tour": (vu(tour2=0), vu(t=2_000)),
            "auditeur malade": (vu(sain=False), vu(t=2_000)),
            "redemarrage pendant la fenetre": (vu(), vu(boot=9, t=2_000)),
            "horloge figee": (vu(), vu(t=1_000)),
        }
        for nom, (a, b) in cas.items():
            self.assertEqual(self.verdict(a, b), "ECHEC", nom)

    def test_une_panique_au_journal_fait_echouer(self):
        self.assertEqual(self.verdict(vu(), vu(t=2_000), serie="x\nKERNEL PANIC at foo\n"), "ECHEC")


class Secrets(unittest.TestCase):
    def test_init_ne_montre_aucun_secret_et_ferme_les_droits(self):
        with tempfile.TemporaryDirectory() as d:
            env = dict(os.environ, BOUCHAUD_LAB_CONF=f"{d}/conf", BOUCHAUD_LAB_DONNEES=f"{d}/donnees")
            r = subprocess.run(["python3", str(ICI / "bplab.py"), "init"], env=env, capture_output=True,
                               text=True, check=True)
            conf = Path(d, "conf")
            jeton = (conf / "jeton-brdp").read_text().strip()
            prive = (conf / "lab-ed25519.pem").read_text()
            self.assertEqual(len(jeton), 64)
            self.assertNotIn(jeton, r.stdout + r.stderr)
            self.assertNotIn(prive.splitlines()[1], r.stdout + r.stderr)
            self.assertEqual(stat.S_IMODE(conf.stat().st_mode), 0o700)
            for n in ("lab-ed25519.pem", "jeton-brdp", "media-guid"):
                self.assertEqual(stat.S_IMODE((conf / n).stat().st_mode), 0o600, n)
            # Ne jamais ecraser : un second init garde la meme cle.
            subprocess.run(["python3", str(ICI / "bplab.py"), "init"], env=env, capture_output=True, check=True)
            self.assertEqual((conf / "lab-ed25519.pem").read_text(), prive)
            self.assertEqual(json.loads((conf / "lab.json").read_text())["alimentation"], {"type": "manuel"})

    def test_un_secret_lisible_par_d_autres_est_refuse(self):
        with tempfile.TemporaryDirectory() as d:
            m = charge(Path(d), Path(d, "donnees"))
            Path(d, "jeton-brdp").write_text("x" * 64)
            os.chmod(Path(d, "jeton-brdp"), 0o644)
            with self.assertRaises(m.Refus):
                m.secret("jeton-brdp")


class CanalLab(unittest.TestCase):
    def test_la_signature_lab_n_existe_que_sur_le_canal_lab(self):
        fr = bplab.fabrique()
        with tempfile.TemporaryDirectory() as d:
            cle = Path(d, "k.pem")
            subprocess.run(["openssl", "genpkey", "-algorithm", "ed25519", "-out", str(cle)], check=True)
            img = Path(d, "slot.img")
            img.write_bytes(b"\x01" * 4096)
            base = ["--image", str(img), "--version", "lab-x", "--sequence", "5", "--commit", SHA]
            for canal, cle_args, attendu in (("lab", ["--cle-lab", str(cle)], 0),
                                             ("stable", ["--cle-lab", str(cle)], 2),
                                             ("testing", ["--cle-lab", str(cle)], 2),
                                             ("lab", ["--cle-dev", str(cle)], 2)):
                sortie = Path(d, f"r-{canal}-{cle_args[0]}")
                r = subprocess.run(["python3", str(RACINE / "tools/release/fabrique_release.py"), *base,
                                    "--canal", canal, "--sortie", str(sortie), *cle_args],
                                   capture_output=True, text=True)
                self.assertEqual(r.returncode != 0, attendu != 0, (canal, cle_args[0], r.stderr))
            rel = json.loads(Path(d, "r-lab---cle-lab", "release.json").read_text())
            self.assertEqual(rel["signature"], {"fichier": "manifest.sig", "algorithme": "ed25519",
                                                "cle": "lab", "developpement": True})
            self.assertTrue(fr.verifie(fr.publique_de(cle), Path(d, "r-lab---cle-lab", "manifest").read_bytes(),
                                       Path(d, "r-lab---cle-lab", "manifest.sig").read_bytes()))

    def test_publication_atomique(self):
        with tempfile.TemporaryDirectory() as d:
            m = charge(Path(d, "conf"), Path(d))
            for seq in ("10", "11"):
                Path(d, "releases", seq).mkdir(parents=True)
                Path(d, "releases", seq, "manifest").write_text(seq)
                m.publie(Path(d, "releases", seq))
                self.assertEqual(Path(d, "canal", "lab", "manifest").read_text(), seq)
            self.assertFalse(Path(d, "canal", ".lab.tmp").exists())


if __name__ == "__main__":
    unittest.main()
