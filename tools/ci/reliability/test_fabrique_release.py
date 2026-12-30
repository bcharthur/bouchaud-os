"""BOUCHAUD_RELEASE_V1 : la fabrique de release refuse tout ce qu'elle doit refuser.

Cles generees au test (openssl), jamais stockees. La forme canonique produite
est la meme que celle que le noyau accepte : le banc A/B (run_ab_rollback.sh
mise-a-jour) installe un manifeste produit par CE script.
"""
import importlib.util
import json
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

RACINE = Path(__file__).resolve().parents[3]
spec = importlib.util.spec_from_file_location("fr", RACINE / "tools/release/fabrique_release.py")
fr = importlib.util.module_from_spec(spec)
sys.modules["fr"] = fr
spec.loader.exec_module(fr)


def cle(d: Path, nom: str) -> Path:
    p = d / f"{nom}.pem"
    subprocess.run(["openssl", "genpkey", "-algorithm", "ed25519", "-out", str(p)], check=True, capture_output=True)
    return p


class FabriqueReleaseTests(unittest.TestCase):
    def setUp(self):
        self.t = tempfile.TemporaryDirectory()
        self.d = Path(self.t.name)
        self.image = self.d / "system.img"
        self.image.write_bytes(b"\x55" * 8192)
        self.commit = "a" * 40
        # Revue #306 : AUCUN test ne lit la vraie liste de cles du depot. Elle
        # sera remplie le jour ou la cle de production est engagee ; les tests
        # ne doivent pas casser ce jour-la. Fixture vide par defaut.
        self.reel = fr.CLES_PRODUCTION
        self.cles = self.d / "cles_production.rs"
        self.cles.write_text("pub const CLES_PRODUCTION: &[(&str, &str)] = &[\n];\n")
        fr.CLES_PRODUCTION = self.cles

    def tearDown(self):
        fr.CLES_PRODUCTION = self.reel
        self.t.cleanup()

    def engage(self, nom, cle_pem):
        self.cles.write_text(f'pub const CLES_PRODUCTION: &[(&str, &str)] = &[\n    ("{nom}", "{fr.publique_de(cle_pem)}"),\n];\n')

    def lance(self, *args):
        return fr.main(["x", "--image", str(self.image), "--version", "2026.11.12-1", "--commit", self.commit,
                        "--canal", "testing", *args])

    def test_manifeste_canonique_v2(self):
        t = fr.manifeste_v2("v1.0", 7, "x86_64-uefi", "0" * 64, 4096, 3)
        self.assertEqual(t, b"bouchaud-manifeste-v2\nversion=v1.0\nsequence=7\nmateriel=x86_64-uefi\n"
                            b"image_sha256=" + b"0" * 64 + b"\nimage_octets=4096\nessais=3\n")
        for args in [("v 1", 7, "x86_64-uefi", "0" * 64, 1, 3), ("v", 0, "a", "0" * 64, 1, 3),
                     ("v", 1, "X86", "0" * 64, 1, 3), ("v", 1, "a", "0" * 63, 1, 3),
                     ("v", 1, "a", "0" * 64, 0, 3), ("v", 1, "a", "0" * 64, 1, 10)]:
            with self.assertRaises(fr.Refus, msg=str(args)):
                fr.manifeste_v2(*args)

    def test_release_dev_signee_et_verifiable(self):
        k = cle(self.d, "dev")
        s = self.d / "r"
        self.assertEqual(self.lance("--sequence", "5", "--sortie", str(s), "--cle-dev", str(k)), 0)
        d = json.loads((s / "release.json").read_text())
        self.assertTrue(d["signature"]["developpement"])
        self.assertEqual(d["sequence"], 5)
        self.assertEqual(d["image"]["octets"], 8192)
        self.assertTrue(fr.verifie(fr.publique_de(k), (s / "manifest").read_bytes(), (s / "manifest.sig").read_bytes()))
        sommes = (s / "SHA256SUMS").read_text()
        for f in ("manifest", "manifest.sig", "release.json", "system.img"):
            self.assertIn(f"  {f}\n", sommes)

    @unittest.skipUnless(fr.openssl_sait_mldsa(), "NOT_RUN : ML-DSA demande OpenSSL 3.5")
    def test_seconde_signature_post_quantique(self):
        k, pq, s = cle(self.d, "dev"), self.d / "pq.pem", self.d / "r"
        subprocess.run(["openssl", "genpkey", "-algorithm", "ML-DSA-65", "-out", str(pq)], check=True, capture_output=True)
        self.assertEqual(self.lance("--sequence", "5", "--sortie", str(s), "--cle-dev", str(k), "--cle-pq", str(pq)), 0)
        texte, signature = (s / "manifest").read_bytes(), (s / "manifest.sig-pq").read_bytes()
        self.assertTrue(fr.verifie_pq(fr.publique_pq_de(pq), texte, signature))
        self.assertFalse(fr.verifie_pq(fr.publique_pq_de(pq), texte + b" ", signature))
        self.assertIn("  manifest.sig-pq\n", (s / "SHA256SUMS").read_text())
        self.assertEqual(json.loads((s / "release.json").read_text())["signature_post_quantique"]["algorithme"], "ml-dsa-65")
        # Une cle qui n'est pas ML-DSA ne passe pas pour telle.
        self.assertEqual(self.lance("--sequence", "6", "--sortie", str(self.d / "r2"), "--cle-dev", str(k), "--cle-pq", str(k)), 2)

    def test_moitie_post_quantique_engagee(self):
        t = '    ("a", "' + "a" * 64 + '", Some(include_bytes!("a.mldsa65"))),\n    ("b", "' + "b" * 64 + '", None),\n'
        self.assertEqual(fr.cles_production(t), [("a", "a" * 64), ("b", "b" * 64)])
        self.assertEqual((fr.cle_pq_engagee(t, "a"), fr.cle_pq_engagee(t, "b"), fr.cle_pq_engagee(t, "c")), ("a.mldsa65", None, None))

    def test_sequence_non_croissante_refusee(self):
        k = cle(self.d, "dev")
        for prec in ("5", "6"):
            self.assertEqual(self.lance("--sequence", "5", "--sequence-precedente", prec,
                                        "--sortie", str(self.d / prec), "--cle-dev", str(k)), 2)
        self.assertEqual(self.lance("--sequence", "5", "--sequence-precedente", "4",
                                    "--sortie", str(self.d / "ok"), "--cle-dev", str(k)), 0)

    def test_sortie_jamais_reecrite(self):
        k = cle(self.d, "dev")
        s = self.d / "r"
        self.assertEqual(self.lance("--sequence", "5", "--sortie", str(s), "--cle-dev", str(k)), 0)
        avant = (s / "manifest.sig").read_bytes()
        self.assertEqual(self.lance("--sequence", "6", "--sortie", str(s), "--cle-dev", str(k)), 2)
        self.assertEqual((s / "manifest.sig").read_bytes(), avant)

    def test_sans_cle_refusee(self):
        self.assertEqual(self.lance("--sequence", "5", "--sortie", str(self.d / "r")), 2)

    def test_production_sans_cle_engagee_refusee(self):
        # Fixture vide (pas le depot) : refus.
        self.assertEqual(fr.cles_production(fr.CLES_PRODUCTION.read_text()), [])
        k = cle(self.d, "prod")
        self.assertEqual(self.lance("--sequence", "5", "--sortie", str(self.d / "r"), "--cle", str(k)), 2)
        self.assertFalse((self.d / "r").exists())

    def test_production_mauvais_secret_refuse(self):
        engagee = cle(self.d, "engagee")
        autre = cle(self.d, "autre")
        self.engage("release-test", engagee)
        self.assertEqual(self.lance("--sequence", "5", "--sortie", str(self.d / "ko"), "--cle", str(autre)), 2)
        self.assertEqual(self.lance("--sequence", "5", "--sortie", str(self.d / "ok"), "--cle", str(engagee)), 0)
        d = json.loads((self.d / "ok" / "release.json").read_text())
        self.assertEqual(d["signature"]["cle"], "release-test")
        self.assertFalse(d["signature"]["developpement"])

    def test_joints_couverts_par_sha256sums(self):
        k = cle(self.d, "dev")
        disque = self.d / "disque-ab.img"
        disque.write_bytes(b"\x01" * 4096)
        s = self.d / "r"
        self.assertEqual(self.lance("--sequence", "5", "--sortie", str(s), "--cle-dev", str(k),
                                    "--joint", str(disque)), 0)
        self.assertEqual((s / "disque-ab.img").read_bytes(), disque.read_bytes())
        self.assertIn("  disque-ab.img\n", (s / "SHA256SUMS").read_text())
        self.assertIn("disque-ab.img", json.loads((s / "release.json").read_text())["joints"])
        # Un joint qui ecraserait un fichier de la release est refuse.
        faux = self.d / "manifest"
        faux.write_bytes(b"x")
        self.assertEqual(self.lance("--sequence", "5", "--sortie", str(self.d / "r2"), "--cle-dev", str(k),
                                    "--joint", str(faux)), 2)

    def test_cles_commentees_ignorees(self):
        self.assertEqual(fr.cles_production('// ("x", "' + "a" * 64 + '"),\n'), [])


if __name__ == "__main__":
    unittest.main()
