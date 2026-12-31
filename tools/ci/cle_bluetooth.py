#!/usr/bin/env python3
"""BOUCHAUD_CLE_BLUETOOTH_V1 : une fausse cle Bluetooth USB pour QEMU, et ce
qu'elle entend autour d'elle.

QEMU branche au vrai pilote xHCI ce qui parle le protocole usbredir sur une prise
(`-chardev socket` + `-device usb-redir`). Au bout : un controleur HCI ordinaire, un
clavier Bluetooth LE qui s'apparie, se decouvre et tape, et une enceinte A2DP qui
retient les paquets recus. Tout est ecrit d'apres les specifications, pas d'apres
le code teste.
"""
import os
import socket
import struct
import threading
import time

LE = "<"
ADRESSE = bytes.fromhex("a1b2c3d4e5f6")          # poids fort d'abord
CLAVIER = bytes.fromhex("c0ffee001122")
ENCEINTE = bytes.fromhex("665544332211")
CLE_LIAISON = bytes([7] * 16)


# --- AES-128, un bloc (FIPS 197) -----------------------------------------------
def _boite():
    p = q = 1
    s = [0] * 256
    while True:
        p = p ^ ((p << 1) & 0xFF) ^ (0x1B if p & 0x80 else 0)
        for d in (1, 2, 4):
            q ^= (q << d) & 0xFF
        q ^= 0x09 if q & 0x80 else 0
        r = lambda n: ((q << n) | (q >> (8 - n))) & 0xFF
        s[p] = q ^ r(1) ^ r(2) ^ r(3) ^ r(4) ^ 0x63
        if p == 1:
            break
    s[0] = 0x63
    return s


S = _boite()
DOUBLE = [((x << 1) ^ (0x1B if x & 0x80 else 0)) & 0xFF for x in range(256)]


def aes(cle: bytes, bloc: bytes) -> bytes:
    mots, rc = [list(cle[i:i + 4]) for i in range(0, 16, 4)], 1
    for i in range(4, 44):
        t = list(mots[-1])
        if i % 4 == 0:
            t = [S[t[1]] ^ rc, S[t[2]], S[t[3]], S[t[0]]]
            rc = DOUBLE[rc]
        mots.append([a ^ b for a, b in zip(mots[i - 4], t)])
    tour = lambda e, n: [a ^ b for a, b in zip(e, sum(mots[4 * n:4 * n + 4], []))]
    e = tour(bloc, 0)
    for n in range(1, 11):
        e = [S[e[(i + 4 * (i % 4)) % 16]] for i in range(16)]
        if n < 10:
            m = []
            for c in range(0, 16, 4):
                a = e[c:c + 4]
                m += [DOUBLE[a[i]] ^ DOUBLE[a[(i + 1) % 4]] ^ a[(i + 1) % 4] ^ a[(i + 2) % 4] ^ a[(i + 3) % 4] for i in range(4)]
            e = m
        e = tour(e, n)
    return bytes(e)


def e_fil(k: bytes, d: bytes) -> bytes:
    """`e` de SMP : les octets voyagent poids faible d'abord."""
    return aes(k[::-1], d[::-1])[::-1]


def xor(a, b):
    return bytes(x ^ y for x, y in zip(a, b))


def c1(k, r, preq, pres, iat, ia, rat, ra):
    p1 = bytes([iat, rat]) + preq + pres
    return e_fil(k, xor(e_fil(k, xor(r, p1)), ra + ia + bytes(4)))


def s1(k, srand, mrand):
    return e_fil(k, mrand[:8] + srand[:8])


# --- Le controleur et ses voisins ----------------------------------------------
def evt(code, c=b""):
    return bytes([code, len(c)]) + bytes(c)


class Controleur:
    """Commandes HCI et trames ACL en entree ; evenements et ACL en sortie."""

    def __init__(self, frappes=(), hostile=None):
        self.evenement = self.donnees = None      # poses par `Cle`
        self.journal, self.frappes, self.hostile = [], list(frappes), hostile
        self.scan = False
        self.recu = {}                            # liaison -> (longueur attendue, octets)
        self.chiffre = self.notifie = self.tape = False
        self.cle_juste = None
        self.paquets, self.canaux, self.retenue = [], 0x80, None
        self.srand = os.urandom(16)
        threading.Thread(target=self.annonce, daemon=True).start()

    def annonce(self):
        while True:
            time.sleep(0.1)
            if self.scan:
                nom = b"Clavier du banc"
                ad = bytes([2, 1, 6, len(nom) + 1, 9]) + nom
                self.evenement(evt(0x3E, bytes([2, 1, 0, 1]) + CLAVIER[::-1] + bytes([len(ad)]) + ad + bytes([0xC8])))

    def fini(self, op, retour=b"", statut=0):
        self.evenement(evt(0x0E, struct.pack("<BHB", 1, op, statut) + retour))

    def accepte(self, op, statut=0):
        self.evenement(evt(0x0F, struct.pack("<BBH", statut, 1, op)))

    def commande(self, m):
        op, p = struct.unpack("<H", m[:2])[0], m[3:]
        self.journal.append(op)
        if op == 0x0C03:                          # reset
            self.scan = self.chiffre = self.notifie = self.tape = False
            self.recu.clear()
            self.fini(op)
        elif op == 0x1001:
            self.fini(op, struct.pack("<BHBHH", 9, 0, 9, 2279, 0))
        elif op == 0x1009:
            self.fini(op, ADRESSE[::-1])
        elif op == 0x1005:
            self.fini(op, struct.pack("<HBHH", 1021, 64, 8, 1))
        elif op >> 10 == 0x3F:                    # « Read Version » d'Intel : inconnue ici
            self.fini(op, statut=1)
        elif op == 0x200C:
            self.scan = p[0] == 1
            self.fini(op)
        elif op == 0x200D:                        # connexion LE
            assert p[6:12] == CLAVIER[::-1] and p[5] == 1, p.hex()
            self.accepte(op)
            self.evenement(evt(0x3E, struct.pack("<BBHBB", 1, 0, 0x40, 0, 1) + CLAVIER[::-1] + struct.pack("<HHHB", 24, 0, 200, 0)))
        elif op == 0x2019:                        # la cle, prouvee par le calcul
            self.cle_juste = p[12:28] == self.stk
            self.accepte(op)
            self.chiffre = self.cle_juste
            self.evenement(evt(0x08, struct.pack("<BHB", 0 if self.cle_juste else 6, 0x40, self.cle_juste)))
        elif op == 0x0406:
            self.accepte(op)
            self.tape = False
            self.evenement(evt(0x05, b"\0" + p[:2] + b"\x16"))
        elif op == 0x0401:                        # recherche classique : l'enceinte
            self.accepte(op)
            nom = "Enceinte du banc".encode()
            eir = (bytes([len(nom) + 1, 9]) + nom).ljust(240, b"\0")
            self.evenement(evt(0x2F, b"\1" + ENCEINTE[::-1] + b"\1\0" + bytes([0x04, 0x04, 0x24]) + b"\0\0" + b"\xD0" + eir))
            self.evenement(evt(0x01, b"\0"))
        else:
            self.enceinte_commande(op, p)

    # -- L'enceinte : appel, appairage simple, chiffrement
    def enceinte_commande(self, op, p):
        fil = ENCEINTE[::-1]
        lien = struct.pack("<H", 0x2A)
        if op == 0x0405:
            assert p[:6] == fil
            self.accepte(op)
            self.evenement(evt(0x03, b"\0" + lien + fil + b"\1\0"))
        elif op == 0x0411:
            self.accepte(op)
            self.evenement(evt(0x17, fil))
        elif op == 0x040B:
            self.fini(op, fil)
            self.evenement(evt(0x06, (b"\0" if p[6:22] == self.retenue else b"\6") + lien))
        elif op == 0x040C:
            self.fini(op, fil)
            self.evenement(evt(0x31, fil))
        elif op == 0x042B:
            self.fini(op, fil)
            self.evenement(evt(0x33, fil + bytes([1, 2, 3, 0])))
        elif op == 0x042C:
            self.fini(op, fil)
            self.retenue = CLE_LIAISON
            self.evenement(evt(0x36, b"\0" + fil))
            self.evenement(evt(0x18, fil + CLE_LIAISON + b"\4"))
            self.evenement(evt(0x06, b"\0" + lien))
        elif op == 0x0413:
            self.accepte(op)
            self.evenement(evt(0x08, b"\0" + lien + b"\1"))
        elif op == 0x1408:
            self.fini(op, lien + b"\x10")
        else:
            self.fini(op)

    # -- L2CAP
    def dit(self, lien, cid, c):
        t = struct.pack("<HH", len(c), cid) + c
        for i in range(0, len(t), 27 if lien == 0x40 else 48):
            m = t[i:i + (27 if lien == 0x40 else 48)]
            self.donnees(struct.pack("<HH", lien | (0x2000 if i == 0 else 0x1000), len(m)) + m)

    def acl(self, t):
        tete, n = struct.unpack("<HH", t[:4])
        lien, suite, c = tete & 0xFFF, (tete >> 12) & 3 == 1, t[4:4 + n]
        self.evenement(evt(0x13, struct.pack("<BHH", 1, lien, 1)))
        r = self.recu.get(lien, b"") + c if suite else c
        self.recu[lien] = r
        if len(r) >= 4 and len(r) >= 4 + struct.unpack("<H", r[:2])[0]:
            cid = struct.unpack("<H", r[2:4])[0]
            self.recu[lien] = b""
            (self.clavier if lien == 0x40 else self.enceinte)(cid, r[4:])

    # -- Le clavier : SMP « Just Works », puis HID sur GATT
    def clavier(self, cid, c):
        if self.hostile:
            for m in self.hostile(cid, c):
                self.dit(0x40, *m)
            return
        ia, ra, zero = ADRESSE[::-1], CLAVIER[::-1], bytes(16)
        if cid == 6 and c[0] == 1:
            self.preq, self.pres = c, bytes([2, 3, 0, 1, 16, 0, 1])
            self.dit(0x40, 6, self.pres)
        elif cid == 6 and c[0] == 3:
            self.mconfirm = c[1:]
            self.dit(0x40, 6, b"\3" + c1(zero, self.srand, self.preq, self.pres, 0, ia, 1, ra))
        elif cid == 6 and c[0] == 4:
            assert self.mconfirm == c1(zero, c[1:], self.preq, self.pres, 0, ia, 1, ra), "confirmation fausse"
            self.stk = s1(zero, self.srand, c[1:])
            self.dit(0x40, 6, b"\4" + self.srand)
        elif cid == 4:
            assert self.chiffre, "donnees avant le chiffrement"
            self.att(c)

    def att(self, c):
        table = {0x11: 0x2803, 0x12: 0x2A4E, 0x13: 0x2803, 0x14: 0x2A22, 0x15: 0x2902}
        op = c[0]
        debut = struct.unpack("<H", c[1:3])[0]
        absent = lambda: self.dit(0x40, 4, struct.pack("<BBHB", 1, op, debut, 0x0A))
        if op == 0x10:
            s = [x for x in ((1, 9, 0x1800), (0x10, 0x15, 0x1812)) if x[0] >= debut]
            self.dit(0x40, 4, b"\x11\6" + b"".join(struct.pack("<HHH", *x) for x in s)) if s else absent()
        elif op == 0x08:
            s = [(h, 0x12, h + 1, table[h + 1]) for h, u in table.items() if u == 0x2803 and h >= debut]
            self.dit(0x40, 4, b"\x09\7" + b"".join(struct.pack("<HBHH", *x) for x in s[:2])) if s else absent()
        elif op == 0x04:
            s = [(h, u) for h, u in table.items() if h >= debut][:5]
            self.dit(0x40, 4, b"\5\1" + b"".join(struct.pack("<HH", *x) for x in s)) if s else absent()
        elif op == 0x12:
            self.notifie = debut == 0x15 and c[3:5] == b"\1\0"
            self.dit(0x40, 4, b"\x13")
            if self.notifie and not self.tape:
                self.tape = True
                threading.Thread(target=self.frappe, daemon=True).start()

    def frappe(self):
        time.sleep(0.5)
        for maj, code in self.frappes:
            if not self.tape:
                return
            for r in (bytes([maj, 0, code, 0, 0, 0, 0, 0]), bytes(8)):
                self.dit(0x40, 4, b"\x1B\x14\0" + r)
                time.sleep(0.03)

    # -- L'enceinte : signalisation L2CAP, AVDTP, puis le son
    def enceinte(self, cid, c):
        signal = lambda code, i, x: self.dit(0x2A, 1, struct.pack("<BBH", code, i, len(x)) + x)
        if cid == 1:
            code, i, x = c[0], c[1], c[4:]
            if code == 2:
                assert x[:2] == b"\x19\0"
                self.canaux += 1
                signal(3, i, struct.pack("<H", self.canaux) + x[2:4] + bytes(4))
                signal(4, 90, x[2:4] + b"\0\0\1\2" + struct.pack("<H", 895))
            elif code == 4:
                signal(5, i, struct.pack("<H", 0x40 if x[:2] == b"\x81\0" else 0x41) + bytes(4))
        elif cid == 0x81:
            if c[0] & 3 == 0:
                corps = {1: b"\4\x08", 2: b"\1\0\7\6\0\0\xFF\xFF\2\x35\x08\0"}.get(c[1], b"")
                self.dit(0x2A, 0x40, bytes([c[0] | 2, c[1]]) + corps)
        elif cid == 0x82:
            self.paquets.append(c)


# --- La cle USB, par usbredir --------------------------------------------------
APPAREIL = bytes([18, 1, 0, 2, 0xE0, 1, 1, 64]) + struct.pack("<HHH", 0x0A12, 0x0001, 0x0100) + bytes([0, 0, 0, 1])
CONFIG = (bytes([9, 2, 39, 0, 1, 1, 0, 0xC0, 50]) + bytes([9, 4, 0, 0, 3, 0xE0, 1, 1, 0])
          + bytes([7, 5, 0x81, 3, 16, 0, 1]) + bytes([7, 5, 0x82, 2, 64, 0, 0]) + bytes([7, 5, 0x02, 2, 64, 0, 0]))
# Version de l'appareil, tailles des paquets, numeros de 64 bits, longueurs de 32 bits.
CAPACITES = 1 << 1 | 1 << 4 | 1 << 5 | 1 << 6


class Cle:
    def __init__(self, prise: str, controleur: Controleur):
        self.c = controleur
        controleur.evenement, controleur.donnees = self.evenement, self.donnees
        self.ecoute = socket.socket(socket.AF_UNIX)
        self.ecoute.bind(prise)
        self.ecoute.listen(1)
        self.verrou = threading.RLock()
        self.attendus, self.prets = [], []        # lectures en attente ; trames a lire
        self.erreur = None
        self.tete = "<III"
        threading.Thread(target=self.sert, daemon=True).start()

    def sert(self):
        try:
            self.p, _ = self.ecoute.accept()
            self.envoie(0, b"banc bouchaud".ljust(64, b"\0") + struct.pack("<I", CAPACITES))
            while True:
                # Les numeros passent a 64 bits apres les presentations.
                genre, n, i = struct.unpack(self.tete, self.lit(struct.calcsize(self.tete)))
                self.paquet(genre, i, self.lit(n))
        except (EOFError, OSError):
            pass
        except Exception as e:                    # noqa: BLE001 -- le banc le dit
            self.erreur = repr(e)

    def lit(self, n):
        o = b""
        while len(o) < n:
            m = self.p.recv(n - len(o))
            if not m:
                raise EOFError
            o += m
        return o

    def envoie(self, genre, c, i=0):
        with self.verrou:
            self.p.sendall(struct.pack(self.tete, genre, len(c), i) + c)

    def paquet(self, genre, i, c):
        if genre == 0:
            self.tete = "<IIQ"
            types, tailles = [255] * 32, [0] * 32
            for ep, t, m in ((0, 0, 64), (16, 0, 64), (17, 3, 16), (18, 2, 64), (2, 2, 64)):
                types[ep], tailles[ep] = t, m
            self.envoie(4, struct.pack("<I", 1) + bytes(32) + bytes([0xE0] + [0] * 31) + bytes([1] + [0] * 31) * 2)
            self.envoie(5, bytes(types) + bytes([1] * 32) + bytes(32) + struct.pack("<32H", *tailles))
            self.envoie(1, struct.pack("<BBBBHHH", 1, 0xE0, 1, 1, 0x0A12, 0x0001, 0x0100))
        elif genre == 6:
            self.envoie(8, b"\0" + c[:1], i)
        elif genre == 7:
            self.envoie(8, b"\0\1", i)
        elif genre == 9:
            self.envoie(11, b"\0" + c[:2], i)
        elif genre == 15:
            self.envoie(17, b"\0" + c[:1], i)
        elif genre == 100:
            self.controle(i, c)
        elif genre == 101:
            ep, _, n, flux, _ = struct.unpack("<BBHIH", c[:10])
            if ep & 0x80:
                with self.verrou:
                    self.attendus.append((i, n, flux))
                self.livre()
            else:
                self.envoie(101, struct.pack("<BBHIH", ep, 0, n, flux, 0), i)
                self.c.acl(c[10:])

    def controle(self, i, c):
        ep, req, genre, _, valeur, index, n = struct.unpack("<BBBBHHH", c[:10])
        r, statut = b"", 0
        if genre == 0x20 and req == 0:
            self.envoie(100, c[:3] + b"\0" + c[4:10], i)
            return self.c.commande(c[10:])
        if genre == 0x80 and req == 6:
            r = {1: APPAREIL, 2: CONFIG}.get(valeur >> 8, b"")[:n]
            statut = 0 if r else 4                # rien : refus (STALL)
        elif genre == 0x80 and req == 0:
            r = b"\0\0"[:n]
        self.envoie(100, struct.pack("<BBBBHHH", ep, req, genre, statut, valeur, index, len(r)) + r, i)

    def evenement(self, m):
        # Le point d'interruption porte seize octets : un evenement en prend plusieurs.
        with self.verrou:
            for k in range(0, len(m), 16):
                self.envoie(103, struct.pack("<BBH", 0x81, 0, len(m[k:k + 16])) + m[k:k + 16])

    def donnees(self, m):
        with self.verrou:
            self.prets.append(m)
        self.livre()

    def livre(self):
        with self.verrou:
            while self.attendus and self.prets:
                (i, n, flux), m = self.attendus.pop(0), self.prets.pop(0)
                if len(m) > n:
                    self.prets.insert(0, m[n:])
                    m = m[:n]
                self.envoie(101, struct.pack("<BBHIH", 0x82, 0, len(m), flux, 0) + m, i)


if __name__ == "__main__":
    assert aes(bytes(range(16)), bytes.fromhex("00112233445566778899aabbccddeeff")).hex() == "69c4e0d86a7b0430d8cdb78070b4c55a"
    print("CLE_BLUETOOTH_AES_OK")
