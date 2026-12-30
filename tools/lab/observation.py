#!/usr/bin/env python3
"""Les yeux et les mains du laboratoire : ecran, souris, clavier, audio du
Trigkey, par BRDP authentifie. S'emploie par `bplab.py ecran|clic|glisse|
touche|texte|audio`, ou en bibliotheque pour ecrire un scenario.

Les entrees sont SYNTHETIQUES : elles prouvent le bureau et les applications,
pas les peripheriques USB. La vraie souris de l'utilisateur les coupe (10 s).
"""

from __future__ import annotations

import binascii
import struct
import time
import zlib
from pathlib import Path

TRANCHE = 1536


class UtilisateurActif(RuntimeError):
    """L'utilisateur se sert de la machine : le pilotage lui laisse la main."""


class MauvaiseFenetre(RuntimeError):
    """La fenetre qui recoit le clavier n'est pas celle qu'on vise."""


def exige_fenetre(client, attendue: str) -> None:
    """Rien ne part au clavier si `attendue` n'est pas dans le titre actif."""
    time.sleep(0.6)  # le bureau publie ses fenetres toutes les 500 ms
    etat = ordre(client, "ecran etat")
    if "fenetre" not in etat:
        raise MauvaiseFenetre("ce noyau ne dit pas quelle fenetre est active")
    if not attendue or attendue.lower() not in etat["fenetre"].lower():
        raise MauvaiseFenetre(f"active : {etat['fenetre']!r}, visee : {attendue!r}")


def ordre(client, nom: str, **champs) -> dict:
    if hasattr(client, "ordre"):  # le relais du direct (direct.py)
        r = client.ordre({"cmd": nom, **champs})
    else:
        client._envoie({"cmd": nom, **champs})
        r = client._lecteur.objet()
    if not r.get("ok"):
        raise RuntimeError(f"{nom} : {r.get('error')}")
    return r


# --- Ecran -------------------------------------------------------------------

def decode_qoi(d: bytes) -> tuple[int, int, bytearray]:
    """(largeur, hauteur, pixels RVB)."""
    if d[:4] != b"qoif":
        raise ValueError("pas une image QOI")
    l, h = struct.unpack(">II", d[4:12])
    total = l * h * 3
    sortie = bytearray(total)
    vus = [(0, 0, 0, 0)] * 64
    r = v = b = 0
    i, o = 14, 0
    while o < total:
        c = d[i]
        i += 1
        serie = 1
        if c == 0xFE:
            r, v, b = d[i], d[i + 1], d[i + 2]
            i += 3
        elif c >> 6 == 0:
            r, v, b, _ = vus[c]
        elif c >> 6 == 1:
            r = (r + ((c >> 4) & 3) - 2) & 255
            v = (v + ((c >> 2) & 3) - 2) & 255
            b = (b + (c & 3) - 2) & 255
        elif c >> 6 == 2:
            dv = (c & 63) - 32
            e = d[i]
            i += 1
            r = (r + dv + (e >> 4) - 8) & 255
            v = (v + dv) & 255
            b = (b + dv + (e & 15) - 8) & 255
        else:
            serie = (c & 63) + 1
        vus[(r * 3 + v * 5 + b * 7 + 255 * 11) % 64] = (r, v, b, 255)
        sortie[o:o + 3 * serie] = bytes((r, v, b)) * serie
        o += 3 * serie
    return l, h, sortie


def ecrit_png(chemin: Path, l: int, h: int, rvb: bytes) -> None:
    def bloc(nom: bytes, donnees: bytes) -> bytes:
        return struct.pack(">I", len(donnees)) + nom + donnees + struct.pack(">I", zlib.crc32(nom + donnees))

    lignes = b"".join(b"\x00" + bytes(rvb[y * l * 3:(y + 1) * l * 3]) for y in range(h))
    chemin.parent.mkdir(parents=True, exist_ok=True)
    chemin.write_bytes(b"\x89PNG\r\n\x1a\n" + bloc(b"IHDR", struct.pack(">IIBBBBB", l, h, 8, 2, 0, 0, 0))
                       + bloc(b"IDAT", zlib.compress(lignes, 6)) + bloc(b"IEND", b""))


def capture(client, chemin: Path, echelle: int = 2) -> dict:
    """Une capture du bureau en PNG ; rend ses mesures."""
    t0 = time.monotonic()
    # Un echec ne doit pas laisser l'image d'avant passer pour celle-ci.
    chemin.unlink(missing_ok=True)
    voulue = ordre(client, "ecran capture", echelle=echelle)["sequence"]
    while True:
        etat = ordre(client, "ecran etat")
        if etat["sequence"] >= voulue:
            break
        if time.monotonic() - t0 > 15:
            raise RuntimeError("capture jamais prete (bureau fige ?)")
        time.sleep(0.05)
    donnees = bytearray()
    while len(donnees) < etat["octets"]:
        r = ordre(client, "ecran lit", start=len(donnees), n=TRANCHE)
        morceau = binascii.unhexlify(r["data_hex"])
        if not morceau:
            raise RuntimeError("capture tronquee")
        donnees += morceau
    l, h, rvb = decode_qoi(bytes(donnees))
    ecrit_png(chemin, l, h, rvb)
    return {**etat, "fichier": str(chemin), "transfert_s": round(time.monotonic() - t0, 2)}


# --- Souris et clavier -------------------------------------------------------

def pointeur(client, x: int, y: int, boutons: int = 0, molette: int = 0) -> None:
    if not ordre(client, "souris", x=x, y=y, boutons=boutons, molette=128 + molette)["accepted"]:
        raise UtilisateurActif("la souris reelle a bouge il y a moins de 10 s")


def clic(client, x: int, y: int, bouton: int = 1, fois: int = 1) -> None:
    if fois == 1:
        pointeur(client, x, y)
        time.sleep(0.15)
        pointeur(client, x, y, bouton)
        time.sleep(0.08)
        pointeur(client, x, y)
        time.sleep(0.08)
        return
    # La machine joue elle-meme un double-clic : le reseau (~200 ms par ordre)
    # en separait trop les deux appuis.
    etapes = [(0, 100)] + [(bouton, 80), (0, 80)] * fois
    for boutons, ms in etapes:
        if not ordre(client, "geste", x=max(0, x), y=max(0, y), ms=ms, boutons=boutons, molette=128, courbe=128)["accepted"]:
            raise UtilisateurActif("la souris reelle a bouge il y a moins de 10 s")
    time.sleep(sum(ms for _, ms in etapes) / 1000)


def glisse(client, x1: int, y1: int, x2: int, y2: int, pas: int = 20, duree: float = 0.5) -> None:
    pointeur(client, x1, y1)
    time.sleep(0.1)
    for i in range(pas + 1):
        pointeur(client, x1 + (x2 - x1) * i // pas, y1 + (y2 - y1) * i // pas, 1)
        time.sleep(duree / pas)
    pointeur(client, x2, y2)


TOUCHES = {
    "echap": [0x01], "retour": [0x0E], "tab": [0x0F], "entree": [0x1C], "ctrl": [0x1D],
    "maj": [0x2A], "alt": [0x38], "espace": [0x39], "super": [0xE0, 0x5B],
    "haut": [0xE0, 0x48], "bas": [0xE0, 0x50], "gauche": [0xE0, 0x4B], "droite": [0xE0, 0x4D],
    "f5": [0x3F], "f11": [0x57],
}
# Disposition AZERTY : (scancode, avec Maj).
LETTRES = dict(zip("azertyuiop", range(0x10, 0x1A)))
LETTRES.update(zip("qsdfghjklm", range(0x1E, 0x28)))
LETTRES.update(zip("wxcvbn,;:", range(0x2C, 0x35)))
CARACTERES = {c: (sc, False) for c, sc in LETTRES.items()}
CARACTERES.update({c.upper(): (sc, True) for c, sc in LETTRES.items() if c.isalpha()})
CARACTERES.update({c: (sc, True) for c, sc in zip("1234567890", range(0x02, 0x0C))})
CARACTERES.update({" ": (0x39, False), "-": (0x07, False), "_": (0x09, False),
                   ".": (0x33, True), "/": (0x34, True), "\n": (0x1C, False),
                   "&": (0x02, False), '"': (0x04, False), "'": (0x05, False), "(": (0x06, False),
                   ")": (0x0C, False), "=": (0x0D, False), "+": (0x0D, True), "!": (0x35, False),
                   "?": (0x32, True), "%": (0x28, True), "$": (0x1B, False), "*": (0x2B, False),
                   "<": (0x56, False), ">": (0x56, True)})
# Avec AltGr (0xE0 0x38).
ALTGR = dict(zip("~#{[|`\\^@]}", range(0x03, 0x0E)))


def _octets(client, codes: list[int], relache: bool) -> None:
    for c in codes:
        code = c | 0x80 if relache and c != 0xE0 else c
        if not ordre(client, "touche", code=code)["accepted"]:
            raise UtilisateurActif("la souris reelle a bouge il y a moins de 10 s")


def combinaison(client, noms: str) -> None:
    """« ctrl+espace », « entree », « a »."""
    suite = []
    for nom in noms.split("+"):
        if nom in TOUCHES:
            suite.append(TOUCHES[nom])
        elif nom in CARACTERES:
            suite.append([CARACTERES[nom][0]])
        else:
            raise ValueError(f"touche inconnue : {nom}")
    try:
        for codes in suite:
            _octets(client, codes, False)
            time.sleep(0.03)
    finally:
        for codes in reversed(suite):
            _octets(client, codes, True)


def texte(client, chaine: str, fenetre: str | None = None) -> None:
    """Saisit `chaine` ; avec `fenetre`, seulement si elle est active. Une
    fenetre peut avoir plusieurs zones de saisie (editeur et terminal d'un
    IDE) : capturer avant d'envoyer « entree »."""
    # Verifier avant de taper : une ligne tronquee pourrait etre executee.
    for c in chaine:
        if c not in CARACTERES and c not in ALTGR:
            raise ValueError(f"caractere non saisissable : {c!r}")
    if fenetre is not None:
        exige_fenetre(client, fenetre)
    for c in chaine:
        sc, maj = CARACTERES.get(c) or (ALTGR[c], False)
        modificateur = [0xE0, 0x38] if c in ALTGR else [0x2A] if maj else None
        if modificateur:
            _octets(client, modificateur, False)
        _octets(client, [sc], False)
        _octets(client, [sc], True)
        if modificateur:
            _octets(client, modificateur, True)
        time.sleep(0.03)
