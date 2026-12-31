"""Le titre et les dimensions seuls ne permettent pas d'identifier un client."""
import re
import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import banc_installation as banc


class Trame(unittest.TestCase):
    def test_identite(self):
        lancement = banc.LANCEMENT.search("BOUCHAUD_APP_LAUNCH chemin=/persist/Applications/Outil.bo pid=27")
        motif = re.compile(banc.motif_trame(lancement[1]))
        marque = "BOUCHAUD_ATELIER_CLIENT_PREMIERE_TRAME pid="
        for ligne in ("27 titre=Outil 700x480", "27 titre= 700x480"):
            self.assertRegex(marque + ligne, motif)
        for ligne in ("270 titre=Outil 700x480", "28 titre=Outil 700x480",
                      "27 titre=Autre 700x480", "27 titre=Outil 0x480", "27 titre=Outil 700x0"):
            self.assertNotRegex(marque + ligne, motif)


if __name__ == "__main__":
    unittest.main()
