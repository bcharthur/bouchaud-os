#!/usr/bin/env python3
"""Le bureau suivi en texte : zones, lignes, journal et gestes (sans Trigkey)."""
import struct
import sys
import threading
import time
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import direct
import lecture


def tsv(*mots):
    tete = "level\tpage\tblock\tpar\tline\tword\tleft\ttop\twidth\theight\tconf\ttext\n"
    return tete + "".join(f"5\t1\t{b}\t1\t1\t1\t{x}\t{y}\t{l}\t{h}\t{c}\t{t}\n" for b, x, y, l, h, c, t in mots)


class Obs:
    """`decode_qoi` rend une tuile unie ; les clics sont notes."""
    def __init__(self):
        self.clics = []

    def decode_qoi(self, d):
        return 64, 64, bytes(d[:1]) * (64 * 64 * 3)

    def clic(self, _, x, y, bouton, fois):
        self.clics.append((x, y, bouton, fois))


class Lecture(unittest.TestCase):
    def setUp(self):
        self.bureau, self.obs, self.texte = direct.Bureau(), Obs(), tsv()
        self.lecteur = lecture.Lecteur(self.bureau, self.obs, lambda *_: self.texte)
        self.bureau.recoit(b"D", struct.pack("<HH", 256, 128))
        threading.Thread(target=self.lecteur.suit, daemon=True).start()

    def peint(self, x, y, couleur, texte):
        self.texte = texte
        self.bureau.recoit(b"T", bytes((x, y, couleur)))

    def attend(self, n):
        fin = time.monotonic() + 5
        while self.lecteur.numero < n and time.monotonic() < fin:
            time.sleep(0.02)
        self.assertEqual(self.lecteur.numero, n)

    def test_outils(self):
        self.assertEqual(sorted(lecture.groupe({(0, 0), (1, 1), (5, 0)})), [[0, 0, 2, 2], [5, 0, 6, 1]])
        self.assertEqual(lecture.elargit((64, 0, 64, 64), [(50, 10, 30, 10)]), (50, 0, 78, 64))
        self.assertEqual(lecture.double(b"abcd", 2), b"aabbaabbccddccdd")
        a = bytearray(8 * 4 * 3)
        b = bytearray(a)
        b[(2 * 8 + 5) * 3] = 1
        self.assertIsNone(lecture.ecart(bytes(a), bytes(a), 8))
        self.assertEqual(lecture.ecart(bytes(a), bytes(b), 8), (5, 2, 1, 1))
        self.assertEqual(lecture.ecart(b"", bytes(a), 8), (0, 0, 8, 4))

    def test_lignes(self):
        r = lecture.lignes_tsv(tsv((1, 20, 10, 40, 20, 90, "Ouvrir"), (1, 70, 10, 40, 20, 90, "tout"),
                                   (1, 400, 10, 60, 20, 90, "Annuler"), (2, 0, 60, 20, 20, 10, "bruit")), 100, 0)
        self.assertEqual(r, [(110, 5, 45, 10, "Ouvrir tout"), (300, 5, 30, 10, "Annuler")])

    def test_journal_et_geste(self):
        self.peint(0, 0, 1, tsv((1, 20, 20, 80, 20, 90, "Ouvrir")))
        self.attend(1)
        self.assertEqual(self.lecteur.ecran(), ["(30,15) Ouvrir"])
        self.peint(0, 0, 1, tsv((1, 20, 20, 80, 20, 90, "Autre")))  # memes pixels : rien n'est relu
        time.sleep(0.4)
        self.attend(1)
        threading.Timer(0.3, self.peint, (0, 0, 2, tsv((1, 20, 20, 80, 20, 90, "Fermer")))).start()
        r = self.lecteur.agit(["clic:ouvrir"], "ferm", 5)
        self.assertEqual(self.obs.clics, [(30, 15, 1, 1)])
        self.assertEqual(r, {"attendu": True, "changements": ["+ (30,15) Fermer", "- Ouvrir"]})
        self.assertFalse(self.lecteur.agit(["clic:1,2"], "jamais", 0.2)["attendu"])

    def test_refus(self):
        self.peint(0, 0, 1, tsv((1, 20, 20, 80, 20, 90, "Oui"), (2, 20, 70, 80, 20, 90, "Oui")))
        self.attend(2)
        for geste in ("clic:Oui", "clic:absent", "efface:tout"):
            with self.assertRaises(ValueError):
                self.lecteur.agit([geste])
        self.assertEqual(self.obs.clics, [])
        self.bureau.coupe("test")
        with self.assertRaises(ConnectionError):
            self.lecteur.ecran()


if __name__ == "__main__":
    unittest.main()
