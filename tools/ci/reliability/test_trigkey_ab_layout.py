"""Image A/B : on ne valide jamais des services absents ou un faux commit."""
import importlib.util
import hashlib
import io
from pathlib import Path
import struct
import tarfile
import tempfile
import unittest
import zlib

path = Path(__file__).resolve().parents[2] / "release" / "verify_trigkey_ab_image.py"
spec = importlib.util.spec_from_file_location("trigkey_verifier", path)
check = importlib.util.module_from_spec(spec)
spec.loader.exec_module(check)

class TrigkeyAbLayoutTests(unittest.TestCase):
    def make_tar(self, file: Path, members: tuple[str, ...]):
        with tarfile.open(file, "w", format=tarfile.USTAR_FORMAT) as archive:
            for name in members:
                payload = b"ELFTEST"
                info = tarfile.TarInfo("bin/" + name)
                info.size = len(payload)
                info.mode = 0o755
                archive.addfile(info, io.BytesIO(payload))

    def test_quatre_services_exiges(self):
        with tempfile.TemporaryDirectory() as d:
            path = Path(d) / "ramdisk"
            self.make_tar(path, check.SERVICES)
            self.assertEqual(set(check.check_tar(path)), set(check.SERVICES))
            self.make_tar(path, check.SERVICES[:-1])
            with self.assertRaises(ValueError):
                check.check_tar(path)

    def disque(self, d: Path, etat_b: int = 2, altere: bool = False):
        a, b = b"A" * 1024, b"B" * 1024
        o = b"BOAB0001" + struct.pack("<QBB", 4, 0, 0) + bytes([2, 0, etat_b, 0, 0, 0])
        o += hashlib.sha256(a).digest() + hashlib.sha256(b).digest() + b"\0" * 4
        o += struct.pack("<I", zlib.crc32(o))
        (d / "disque-ab.img").write_bytes(o.ljust(512, b"\0") + a + (b"X" + b[1:] if altere else b))
        (d / "disposition.txt").write_text(
            "P nom=BOUCHAUD-META premier_lba=0 octets=512\n"
            "P nom=BOUCHAUD-SYS-A premier_lba=1 octets=1024\n"
            "P nom=BOUCHAUD-SYS-B premier_lba=3 octets=1024\n")

    def test_retour_possible_des_la_premiere_image(self):
        with tempfile.TemporaryDirectory() as d:
            self.disque(Path(d))
            check.verifie_retour(Path(d))
            for defaut in ({"etat_b": 0}, {"etat_b": 3}, {"altere": True}):
                self.disque(Path(d), **defaut)
                with self.assertRaises(ValueError):
                    check.verifie_retour(Path(d))

    def test_image_absente_refusee(self):
        with tempfile.TemporaryDirectory() as d:
            with self.assertRaises(ValueError):
                check.verify(Path(d), "a" * 40)

    def test_sha_invalide_refuse(self):
        with tempfile.TemporaryDirectory() as d:
            with self.assertRaises(ValueError):
                check.verify(Path(d), "main")

if __name__ == "__main__":
    unittest.main()
