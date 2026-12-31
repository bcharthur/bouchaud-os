#!/usr/bin/env python3
"""BOUCHAUD_WIFID_V1 : le vrai programme `wifid`, devant un faux noyau, une fausse
carte et un point d'acces WPA2 ecrits ici, sans rien reprendre de son code.

    banc_wifid.py CHEMIN/wifid

Niveau HOST : la vraie carte est l'affaire du Physical Lab.
"""
import hashlib, hmac, os, random, re, select, struct, subprocess, sys
sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "ci"))
from cle_bluetooth import aes

STA, AP, AP2 = bytes.fromhex("102233445566"), bytes.fromhex("02aa00000001"), bytes.fromhex("02aa00000002")
NOM, SECRET = b"Reseau du banc", b"un mot de passe de banc"
RSN = bytes([48, 20, 1, 0, 0, 15, 0xAC, 4, 1, 0, 0, 15, 0xAC, 4, 1, 0, 0, 15, 0xAC, 2, 0, 0])
# noyau -> wifid
DEMARRE, BALAIE, CONNECTE, DERIVE, PERDS, RECU, ETH, TIC, MAC, PANNE = range(1, 11)
# wifid -> noyau
COMMANDE, FILE_TX, EMET, LIT_MAC, JOURNAL, TABLE, RESEAU, ADRESSE, LIAISON, D_ETH, ALIVE, RESULTAT = range(1, 13)
# La liste que le noyau tient, telle qu'il la tient.
SOURCE = open(os.path.join(os.path.dirname(os.path.abspath(__file__)), "../../src/drivers/network/iwx/service.rs"), encoding="utf-8").read()
PERMISES = {(int(a, 16), int(b, 16)) for a, b in re.findall(r"\((0x\w+), (0x\w+)\)", SOURCE.split("const COMMANDES")[1].split("];")[0])}


def enveloppe(kek, clair):
    """AES Key Wrap (RFC 3394)."""
    n, a = len(clair) // 8, b"\xA6" * 8
    r = [clair[8 * i:8 * i + 8] for i in range(n)]
    for j in range(6):
        for i in range(n):
            b = aes(kek, a + r[i])
            a, r[i] = (int.from_bytes(b[:8], "big") ^ (n * j + i + 1)).to_bytes(8, "big"), b[8:]
    return a + b"".join(r)


def eapol(info, rejeu, nonce, donnees, kck=None):
    m = bytearray(struct.pack(">BBHBHHQ", 2, 3, 95 + len(donnees), 2, info, 16, rejeu) + nonce + bytes(16 + 8 + 8 + 16) + struct.pack(">H", len(donnees)) + donnees)
    if kck: m[81:97] = hmac.new(kck, bytes(m), hashlib.sha1).digest()[:16]
    return bytes(m)


class Faux:
    """Le noyau, la carte et le point d'acces."""

    def __init__(self, programme):
        self.p = subprocess.Popen([programme], stdin=subprocess.PIPE, stdout=subprocess.PIPE, bufsize=0)
        self.tampon, self.cmd, self.tx, self.dites, self.trames, self.eth, self.liaisons, self.reseaux = b"", 0, 0, [], [], [], [], []
        self.balises, self.ptk, self.anonce, self.rejeu, self.cles, self.adresse, self.hostile = [], None, os.urandom(32), 0, [], None, False
        self.hasard = os.urandom(32)
        self.refuse = None

    def dit(self, genre, c=b""):
        self.p.stdin.write(bytes([genre]) + struct.pack("<H", len(c)) + c)

    def recu(self, code, charge=b"", idx=0, qid=0, reponse=False):
        self.dit(RECU, struct.pack("<HBBB", code, idx, qid, reponse) + charge)

    def mpdu(self, trame, chiffree=False):
        etat = 0b11 | (0x200 | 1 << 11 | 1 << 6 if chiffree else 0)
        d = bytearray(48)
        d[0:2], d[12:16], d[32], d[34] = struct.pack("<H", len(trame)), struct.pack("<I", etat), 40, 6
        self.recu(0x00C1, bytes(d) + trame)

    def donnee(self, corps, chiffree, source=AP, bssid=AP, type_=0x0800):
        t = bytes([8, 2 | (0x40 if chiffree else 0), 0, 0]) + STA + bssid + source + bytes(2) + (bytes(8) if chiffree else b"")
        self.mpdu(t + bytes([0xAA, 0xAA, 3, 0, 0, 0]) + struct.pack(">H", type_) + corps, chiffree)

    def message(self, delai=5.0):
        while True:
            if len(self.tampon) >= 3:
                n = struct.unpack("<H", self.tampon[1:3])[0]
                if len(self.tampon) >= 3 + n:
                    m, self.tampon = (self.tampon[0], self.tampon[3:3 + n]), self.tampon[3 + n:]
                    return m
            if not select.select([self.p.stdout], [], [], delai)[0]: return None
            o = os.read(self.p.stdout.fileno(), 65536)
            if not o: return None
            self.tampon += o

    def sert(self, jusqua, delai=5.0):
        """Fait ce que ferait le noyau, jusqu'au message attendu."""
        while (m := self.message(delai)) is not None:
            genre, c = m
            if genre == COMMANDE:
                idx, cle = c[0], (c[1], c[2])
                assert cle in PERMISES, f"commande hors liste : {cle}"
                assert idx == self.cmd, "commande hors de son tour"
                self.cmd = (self.cmd + 1) % 256
                self.dites.append(cle)
                self.repond(idx, cle, c[4:])
            elif genre == FILE_TX:
                assert c[0] == self.cmd
                self.cmd = (self.cmd + 1) % 256
                self.recu(0x0517, struct.pack("<HHH", 1, 0, 0), c[0], 0, True)
            elif genre == EMET:
                assert c[0] == self.tx, "emission hors de son tour"
                self.tx = (self.tx + 1) % 256
                assert c[1] <= 36 and len(c) - 10 >= c[1]
                self.trames.append(c[10:])
                self.recu(0x001C, bytes(16), c[0], 1, True)
                self.point_d_acces(c[10:])
            elif genre == LIT_MAC: self.dit(MAC, bytes([STA[3], STA[2], STA[1], STA[0], STA[5], STA[4], 0, 0]) + bytes(8))
            elif genre == RESEAU: self.reseaux.append((c[:6], c[6], c[7], c[9:]))
            elif genre == ADRESSE: self.adresse = c
            elif genre == LIAISON: self.liaisons.append(c[0])
            elif genre == D_ETH: self.eth.append(c)
            elif genre == JOURNAL: assert b"PANIQUE" not in c, c
            if genre == jusqua: return c
        return None

    def repond(self, idx, cle, charge):
        if cle == self.refuse:
            return self.recu(cle[1] | (cle[0] | 0x40) << 8, b"", idx, 0, True)
        if cle == (12, 2): c = bytes(8) + struct.pack("<III", 0b10011, 2, 2) + bytes(8 + 440)
        else: c = struct.pack("<I", 1 if cle == (1, 0x18) else 0)
        self.recu(cle[1] | cle[0] << 8, c, idx, 0, True)
        if cle == (12, 0): self.recu(0x0004)
        if cle == (1, 0x17): self.cles.append((charge[0], charge[1], charge[4:20]))
        if cle == (1, 0x0D):
            for b in self.balises: self.mpdu(b)
            self.recu(0x010F, bytes(16))

    def point_d_acces(self, t):
        if t[0] == 0xB0: return self.mpdu(bytes([0xB0, 0, 0, 0]) + STA + AP + AP + bytes(2) + struct.pack("<HHH", 0, 2, 0))
        if t[0] == 0x00:
            self.mpdu(bytes([0x10, 0, 0, 0]) + STA + AP + AP + bytes(2) + struct.pack("<HHH", 0x431, 0, 0xC001))
            if RSN[0:2] in t: self.a_l_association()
            return
        if t[0] & 0x0C == 8 and t[30:32] == b"\x88\x8e": self.recoit_eapol(t[32:])

    def a_l_association(self):
        self.rejeu += 1
        self.donnee(eapol(0x8A, self.rejeu, self.anonce, b""), False, type_=0x888E)

    def recoit_eapol(self, m):
        info, snonce, mic = struct.unpack(">H", m[5:7])[0], m[17:49], m[81:97]
        if not info & 0x200:
            d = min(AP, STA) + max(AP, STA) + min(self.anonce, snonce) + max(self.anonce, snonce)
            pmk = hashlib.pbkdf2_hmac("sha1", SECRET, NOM, 4096, 32)
            self.ptk = b"".join(hmac.new(pmk, b"Pairwise key expansion\0" + d + bytes([i]), hashlib.sha1).digest() for i in range(3))[:48]
        bonne = hmac.new(self.ptk[:16], m[:81] + bytes(16) + m[97:], hashlib.sha1).digest()[:16] == mic
        assert bonne or self.hostile, "signature d'un message EAPOL"
        if not bonne: return
        if info & 8 and not info & 0x200:
            assert m[99:] == RSN and snonce == self.hasard
            self.gtk = os.urandom(16)
            self.envoie_gtk(0x13CA, self.anonce, RSN)

    def envoie_gtk(self, info, nonce, devant, chiffree=False, falsifie=False):
        self.rejeu += 1
        kde = devant + bytes([0xDD, 22, 0, 15, 0xAC, 1, 1, 0]) + self.gtk
        kde += b"\xDD" + bytes(-(len(kde) + 1) % 8) if len(kde) % 8 else b""
        m = bytearray(eapol(info, self.rejeu, nonce, enveloppe(self.ptk[16:32], kde), self.ptk[:16]))
        if falsifie: m[90] ^= 1
        self.donnee(bytes(m), chiffree, type_=0x888E)

    # -- ordres --
    def ordre(self, genre, c=b"", delai=5.0):
        self.dit(genre, c)
        if genre == DEMARRE: self.recu(0x0001, struct.pack("<H", 0xCAFE) + bytes(26))
        r = self.sert(RESULTAT, delai)
        return (None, b"wifid est tombe") if r is None else (r[0], r[1:])

    def allume(self): return self.ordre(DEMARRE, bytes([0, 5, 15, 7]) + struct.pack("<II", 1, 0))

    def rejoint(self, nom=NOM, pmk=True):
        cle = hashlib.pbkdf2_hmac("sha1", SECRET, NOM, 4096, 32) if pmk else bytes(32)
        return self.ordre(CONNECTE, self.hasard + bytes([pmk]) + cle + nom)

    def fin(self):
        self.p.stdin.close()
        self.p.wait(5)


def balise(bssid, nom, protege=True, canal=6, rsn=RSN):
    return bytes([0x80, 0, 0, 0]) + b"\xff" * 6 + bssid + bssid + bytes(2) + bytes(8) + struct.pack("<HH", 100, 0x11 if protege else 1) + \
        bytes([0, len(nom)]) + nom + bytes([3, 1, canal]) + (rsn if protege else b"")


def main():
    programme, bilan = sys.argv[1], []

    def exige(vrai, quoi):
        bilan.append(bool(vrai))
        print(f"{'OK   ' if vrai else 'ECHEC'} {quoi}", flush=True)

    f = Faux(programme)
    exige(f.allume()[0] == 1 and f.adresse == STA, "la carte est initialisee, son adresse lue")
    exige(len(f.dites) == 10 and (5, 0) not in f.dites, "la configuration se deroule, sans la commande que ce firmware refuse")
    f.balises = [balise(AP, NOM), balise(AP2, b"Voisin", protege=False, canal=11), balise(AP, NOM)[:40]]
    r = f.ordre(BALAIE)
    exige(r[0] == 1 and sorted(f.reseaux) == [(AP, 6, 3, NOM), (AP2, 11, 0, b"Voisin")], "le balayage rend les deux reseaux, une balise tronquee ignoree")
    exige(f.ordre(DERIVE, bytes([len(NOM)]) + NOM + SECRET) == (1, hashlib.pbkdf2_hmac("sha1", SECRET, NOM, 4096, 32)), "la cle du mot de passe est celle de PBKDF2")
    r = f.rejoint(b"Voisin")
    exige(r[0] == 0 and "prot\u00e9g\u00e9".encode() in r[1], "un reseau ouvert qui devait etre protege est refuse")
    r = f.rejoint()
    exige(r[0] == 1 and f.liaisons == [1], "la poignee de main WPA2 aboutit")
    if not all(bilan): print(r, f.liaisons, f.dites[-4:]); return 1
    f.ordre(TIC, b"", 0.3)
    exige([c[2] for c in f.cles] == [f.ptk[32:48], f.gtk] and f.cles[1][1] == 1, "les deux cles installees sont celles du point d'acces")
    avant = len(f.trames)
    f.dit(ETH, AP + STA + b"\x08\x00" + b"bonjour"); f.dit(TIC); f.sert(EMET)
    t = f.trames[-1]
    exige(len(f.trames) == avant + 1 and t[1] & 0x40 and t.endswith(b"\xaa\xaa\x03\0\0\0\x08\x00bonjour"), "une trame part chiffree")
    f.donnee(b"reponse", True); f.donnee(b"en clair", False); f.donnee(b"encore", True)
    f.sert(D_ETH); f.sert(D_ETH)
    exige([e[14:] for e in f.eth] == [b"reponse", b"encore"], "une trame recue en clair est ignoree")
    ancienne, f.gtk = f.gtk, os.urandom(16)
    f.envoie_gtk(0x1382, bytes(32), b"", True, falsifie=True); f.sert(EMET, 0.4)
    exige(len(f.cles) == 2, "un renouvellement de cle falsifie est ignore")
    f.envoie_gtk(0x1382, bytes(32), b"", True); f.sert(EMET); f.sert(COMMANDE)
    exige(f.cles[-1][2] == f.gtk != ancienne, "la cle de groupe se renouvelle")
    for _ in range(1000): f.dit(ETH, AP + STA + b"\x08\x00" + bytes(1000)); f.sert(EMET)
    exige(len(f.trames) == avant + 1002, "mille trames : les emplacements tournent des deux cotes")
    f.mpdu(bytes([0xC0, 0, 0, 0]) + STA + AP2 + AP2 + bytes(2) + b"\x01\0"); f.sert(LIAISON, 0.3)
    exige(f.liaisons == [1], "la desauthentification d'un autre point d'acces ne compte pas")
    f.mpdu(bytes([0xC0, 0, 0, 0]) + STA + AP + AP + bytes(2) + b"\x01\0"); f.sert(LIAISON)
    exige(f.liaisons == [1, 0], "la sienne coupe la liaison")
    f.fin()

    f = Faux(programme); f.allume(); f.balises = [balise(AP, NOM)]
    f.dit(PANNE, b"erreur logicielle du firmware"); r = f.ordre(BALAIE)
    exige(r == (0, b"erreur logicielle du firmware"), "une carte en panne le dit")
    f.fin()
    f = Faux(programme); f.refuse = (0, 0x9B); r = f.allume()
    exige(r[0] == 0 and b"cmd=0x9b" in r[1], "une commande refusee est nommee")
    f.fin()

    # Tout ce qui vient des ondes ou de la carte peut mentir : le programme ne tombe pas.
    vivants = 0
    for graine in range(40):
        a = random.Random(graine)
        f = Faux(programme); f.allume(); f.hostile = True
        def ment(o): return bytes(b ^ (a.randrange(256) if a.random() < .04 else 0) for b in o[:a.randrange(len(o) + 1) if a.random() < .3 else len(o)])
        f.balises = [ment(balise(a.choice([AP, AP2]), NOM)) for _ in range(20)] + [balise(AP, NOM)]
        vrai = f.mpdu
        f.mpdu = lambda t, chiffree=False, vrai=vrai: vrai(ment(t), chiffree)
        f.dit(CONNECTE, f.hasard + b"\1" + hashlib.pbkdf2_hmac("sha1", SECRET, NOM, 4096, 32) + NOM)
        f.sert(RESULTAT, 0.05)
        for _ in range(200):
            c = a.choice([0xC1, 0x10F, 1, 4, 0x1C, 0x0C02, a.randrange(65536)])
            f.recu(c, a.randbytes(a.choice([0, 3, 12, 47, 48, 60, 300])), a.randrange(256), a.choice([0, 1, a.randrange(256)]), a.random() < .3)
            f.donnee(a.randbytes(a.randrange(200)), a.random() < .5, type_=a.choice([0x888E, 0x0800]))
        f.sert(0, 0.05)
        vivants += f.p.poll() is None
        f.fin()
    exige(vivants == 40, f"devant une radio hostile, le programme tient ({vivants}/40)")
    print(f"BILAN {sum(bilan)}/{len(bilan)}")
    return 0 if all(bilan) else 1


if __name__ == "__main__":
    sys.exit(main())
