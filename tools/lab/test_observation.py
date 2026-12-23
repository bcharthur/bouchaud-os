#!/usr/bin/env python3
"""Le pilotage du bureau n'ecrit pas dans la mauvaise fenetre."""
from pathlib import Path
import sys
import tempfile
import unittest

sys.path.insert(0, str(Path(__file__).parent))
import observation as obs


class Faux:
    """Un bureau dont `fenetre` est au premier plan ; note les touches recues."""

    def __init__(self, **etat):
        self.etat, self.touches = etat, []

    def ordre(self, o):
        if o["cmd"] == "touche":
            self.touches.append(o["code"])
            return {"ok": True, "accepted": True}
        if o["cmd"] == "ecran capture":
            return {"ok": False, "error": "panne"}
        return {"ok": True, **self.etat}


class Saisie(unittest.TestCase):
    def test_bonne_fenetre(self):
        c = Faux(fenetre="RustRover")
        obs.texte(c, "ls", "rustrover")
        self.assertEqual(len(c.touches), 4)

    def test_rien_ailleurs(self):
        for c, visee in ((Faux(fenetre="Cargo.toml"), "Terminal"), (Faux(fenetre=""), "Terminal"),
                         (Faux(), "Terminal"), (Faux(fenetre="Terminal"), "")):
            with self.assertRaises(obs.MauvaiseFenetre):
                obs.texte(c, "ls", visee)
            self.assertEqual(c.touches, [])

    def test_ancienne_capture_retiree(self):
        with tempfile.TemporaryDirectory() as d:
            p = Path(d) / "e.png"
            p.write_bytes(b"ancienne")
            with self.assertRaises(RuntimeError):
                obs.capture(Faux(), p)
            self.assertFalse(p.exists())


if __name__ == "__main__":
    unittest.main()
