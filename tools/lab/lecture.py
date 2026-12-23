#!/usr/bin/env python3
"""Suivre et piloter le bureau en direct, en texte (BOUCHAUD_LAB_LECTURE_V1).

Le relais `bplab.py direct` regarde le flux en permanence. Des qu'une zone
change, il en relit le texte et note ce qui est apparu ou a disparu, avec sa
position. Un geste (souris, clavier) rend les changements qu'il a causes : pas
de capture, rien sur le disque, l'image ne quitte pas la memoire du relais.

La reconnaissance est celle de Tesseract (BOUCHAUD_TESSERACT, sinon le PATH).
Elle lit le texte, pas les icones, et peut se tromper d'un caractere.
"""

from __future__ import annotations

import collections
import os
import re
import shutil
import subprocess
import threading
import time

TUILE = 64
MARGE = 32
# Une zone qui bouge sans cesse (trotteuse, video) est relue au plus a ce rythme.
CALME, PATIENCE = 0.12, 0.8
JOURNAL_MAX = 4000


def groupe(tuiles: set[tuple[int, int]]) -> list[list[int]]:
    """Rectangles [x0, y0, x1, y1[ (en tuiles) des tuiles voisines."""
    reste, zones = set(tuiles), []
    while reste:
        file = [reste.pop()]
        x0, y0 = x1, y1 = file[0]
        while file:
            x, y = file.pop()
            x0, y0, x1, y1 = min(x0, x), min(y0, y), max(x1, x), max(y1, y)
            for v in [(x + a, y + b) for a in (-1, 0, 1) for b in (-1, 0, 1)]:
                if v in reste:
                    reste.remove(v)
                    file.append(v)
        zones.append([x0, y0, x1 + 1, y1 + 1])
    return zones


def touche(a, b) -> bool:
    """Rectangles (x, y, l, h) qui se coupent."""
    return a[0] < b[0] + b[2] and b[0] < a[0] + a[2] and a[1] < b[1] + b[3] and b[1] < a[1] + a[3]


def elargit(zone, lignes):
    """Une ligne coupee par le bord de la zone est relue en entier."""
    while True:
        x, y, l, h = zone
        for r in lignes:
            if touche(zone, r):
                a, b = min(x, r[0]), min(y, r[1])
                l, h = max(x + l, r[0] + r[2]) - a, max(y + h, r[1] + r[3]) - b
                x, y = a, b
        if (x, y, l, h) == tuple(zone):
            return zone
        zone = (x, y, l, h)


def lignes_tsv(tsv: str, x0: int, y0: int) -> list[tuple[int, int, int, int, str]]:
    """Mots de Tesseract -> lignes (x, y, l, h, texte), a l'echelle de l'ecran."""
    rangs = collections.defaultdict(list)
    for l in tsv.splitlines()[1:]:
        c = l.split("\t")
        if len(c) == 12 and c[0] == "5" and float(c[10]) >= 35 and c[11].strip():
            rangs[tuple(c[1:5])].append((*(int(v) // 2 for v in c[6:10]), c[11]))
    sortie = []
    for mots in rangs.values():
        morceau = []
        for m in sorted(mots):
            # Un grand vide separe deux elements, meme sur une ligne.
            if morceau and m[0] - (morceau[-1][0] + morceau[-1][2]) > 2.5 * max(m[3], 8):
                sortie.append(morceau)
                morceau = []
            morceau.append(m)
        sortie.append(morceau)
    rendu = []
    for m in sortie:
        texte = " ".join(v[4] for v in m)
        if sum(c.isalnum() for c in texte) >= 2:
            x, y = min(v[0] for v in m), min(v[1] for v in m)
            rendu.append((x0 + x, y0 + y, max(v[0] + v[2] for v in m) - x, max(v[1] + v[3] for v in m) - y, texte))
    return sorted(rendu, key=lambda r: (r[1], r[0]))


def double(vert: bytes, l: int) -> bytes:
    """Agrandi deux fois : les petites polices de l'ecran se lisent mieux."""
    sortie = []
    for i in range(0, len(vert), l):
        rang = bytearray(2 * l)
        rang[0::2] = rang[1::2] = vert[i:i + l]
        sortie += (rang, rang)
    return b"".join(sortie)


def ecart(ancien: bytes, neuf: bytes, l: int) -> tuple[int, int, int, int] | None:
    """Rectangle (x, y, l, h) des pixels RVB qui different, ou None."""
    pas = 3 * l
    rangs = [y for y in range(len(neuf) // pas) if ancien[y * pas:(y + 1) * pas] != neuf[y * pas:(y + 1) * pas]]
    if not rangs:
        return None
    if len(ancien) != len(neuf):
        return 0, 0, l, len(neuf) // pas
    x0, x1 = l, 0
    for y in rangs:
        a, b = ancien[y * pas:(y + 1) * pas], neuf[y * pas:(y + 1) * pas]
        x0 = next((x for x in range(x0) if a[3 * x:3 * x + 3] != b[3 * x:3 * x + 3]), x0)
        x1 = next((x + 1 for x in range(l - 1, x1 - 1, -1) if a[3 * x:3 * x + 3] != b[3 * x:3 * x + 3]), x1)
    return x0, rangs[0], x1 - x0, rangs[-1] + 1 - rangs[0]


class Lecteur:
    def __init__(self, bureau, obs, reconnait=None):
        self.bureau, self.obs = bureau, obs
        self.reconnait = reconnait or self._tesseract
        self.verrou = threading.Condition()
        self.geste = threading.Lock()
        self.lignes: list[tuple] = []
        self.tuiles: dict[tuple[int, int], bytes] = {}
        self.journal = collections.deque(maxlen=JOURNAL_MAX)
        self.numero = 0
        self.en_lecture = False
        self.panne = ""

    # --- regarder -------------------------------------------------------------

    def _tesseract(self, l: int, h: int, vert: bytes) -> str:
        programme = os.environ.get("BOUCHAUD_TESSERACT") or shutil.which("tesseract")
        if not programme:
            raise RuntimeError("tesseract absent : installer tesseract-ocr et tesseract-ocr-fra")
        pgm = b"P5 %d %d 255\n" % (2 * l, 2 * h) + double(vert, l)
        r = subprocess.run([programme, "-", "-", "--psm", "11", "-l", "fra+eng", "--dpi", "192", "tsv"],
                           input=pgm, capture_output=True, timeout=20, env={**os.environ, "OMP_THREAD_LIMIT": "4"})
        if r.returncode:
            raise RuntimeError(r.stderr.decode(errors="replace")[:200])
        return r.stdout.decode(errors="replace")

    def suit(self) -> None:
        while True:
            sales = self.bureau.prend_sales(CALME, PATIENCE)
            with self.verrou:
                self.en_lecture = True
            try:
                changes = self._change(sales)
                for x0, y0, x1, y1 in groupe({(r[0] // TUILE, r[1] // TUILE) for r in changes}):
                    self._relit((x0 * TUILE, y0 * TUILE, (x1 - x0) * TUILE, (y1 - y0) * TUILE), changes)
                self.panne = ""
            except ConnectionError:
                pass  # redemarrage : le premier ecran recu sera relu en entier
            except Exception as e:  # noqa: BLE001 - dite a qui demande l'ecran
                self.panne = f"{type(e).__name__} : {e}"
                time.sleep(1)
            finally:
                with self.verrou:
                    self.en_lecture = False
                    self.verrou.notify_all()

    def _change(self, sales) -> list[tuple[int, int, int, int]]:
        """Ce qui a reellement change dans ces tuiles, au pixel pres : une
        trotteuse ne fait pas relire la ville ecrite sous son cadran."""
        rendu = []
        for x, y in sales:
            l, _, rvb = self.bureau.image(self.obs.decode_qoi, (x * TUILE, y * TUILE, TUILE, TUILE))
            r = ecart(self.tuiles.get((x, y), b""), rvb, l)
            self.tuiles[x, y] = rvb
            if r:
                rendu.append((x * TUILE + r[0], y * TUILE + r[1], r[2], r[3]))
        return rendu

    def _relit(self, zone, changes) -> None:
        def sale(r) -> bool:
            return any(touche(r, c) for c in changes)

        x, y, l, h = elargit(zone, self.lignes)
        # Une marge : un mot au bord de la zone se lit entier.
        zone = (max(x - MARGE, 0), max(y - MARGE, 0), l + MARGE + min(x, MARGE), h + MARGE + min(y, MARGE))
        l, h, rvb = self.bureau.image(self.obs.decode_qoi, zone)
        # Le canal vert porte l'essentiel du contraste. Seul compte le texte
        # pose sur des pixels changes : le reste n'a pas bouge.
        neuves = [r for r in lignes_tsv(self.reconnait(l, h, rvb[1::3]), zone[0], zone[1]) if sale(r)]
        avant = [r for r in self.lignes if touche(r, zone) and sale(r)]
        with self.verrou:
            self.lignes = sorted([r for r in self.lignes if r not in avant] + neuves, key=lambda r: (r[1], r[0]))
            vues = collections.Counter(r[4] for r in avant)
            for r in neuves:
                if vues[r[4]]:
                    vues[r[4]] -= 1
                else:
                    self._note("+", r)
            for r in reversed(avant):
                if vues[r[4]]:
                    vues[r[4]] -= 1
                    self._note("-", r)
            self.verrou.notify_all()

    def _note(self, signe: str, r: tuple) -> None:
        if not lisible(r):
            return
        self.numero += 1
        self.journal.append((self.numero, signe, r))

    def depuis(self, numero: int, delai: float) -> tuple[int, list[str]]:
        """Changements apres `numero` ; attend qu'il y en ait."""
        fin = time.monotonic() + delai
        with self.verrou:
            while self.numero <= numero and (reste := fin - time.monotonic()) > 0:
                self.verrou.wait(min(reste, 0.5))
            return self.numero, [f"{s} {montre(r)}" for n, s, r in self.journal if n > numero]

    def ecran(self) -> list[str]:
        if self.panne:
            raise ConnectionError(self.panne)
        if not self.bureau.en_ligne:
            raise ConnectionError("Trigkey hors ligne")
        with self.verrou:
            return [montre(r) for r in self.lignes]

    # --- agir -----------------------------------------------------------------

    def cherche(self, libelle: str) -> tuple[int, int]:
        """Centre du texte affiche ; refuse plutot que de cliquer au hasard."""
        with self.verrou:
            exacts = [r for r in self.lignes if r[4].casefold() == libelle.casefold()]
            contient = [r for r in self.lignes if libelle.casefold() in r[4].casefold()]
        trouves = exacts or contient
        if len(trouves) != 1:
            raise ValueError(f"« {libelle} » : {len(trouves)} a l'ecran " + " ; ".join(map(montre, trouves[:6])))
        x, y, l, h, t = trouves[0]
        i = t.casefold().find(libelle.casefold())
        return x + l * (2 * i + len(libelle)) // (2 * len(t)), y + h // 2

    def fait(self, geste: str) -> None:
        nom, _, reste = geste.partition(":")
        if nom in ("clic", "double", "droit"):
            x, y = map(int, reste.split(",")) if re.fullmatch(r"\d+,\d+", reste) else self.cherche(reste)
            self.obs.clic(self.bureau, x, y, 2 if nom == "droit" else 1, 2 if nom == "double" else 1)
        elif nom == "molette":
            x, y, crans = map(int, reste.split(","))
            self.obs.pointeur(self.bureau, x, y, 0, crans)
        elif nom == "glisse":
            self.obs.glisse(self.bureau, *map(int, reste.split(",")))
        elif nom == "touche":
            self.obs.combinaison(self.bureau, reste)
        elif nom == "fenetre":
            self.obs.exige_fenetre(self.bureau, reste)
        elif nom == "texte":
            self.obs.texte(self.bureau, reste)
        elif nom == "pause":
            time.sleep(min(float(reste), 30))
        else:
            raise ValueError(f"geste inconnu : {geste}")

    def agit(self, gestes: list[str], attend: str = "", delai: float = 10) -> dict:
        """Fait les gestes puis rend ce qui a change, une fois le texte `attend`
        (expression reguliere) apparu, ou le bureau calme."""
        motif = re.compile(attend, re.I) if attend else None
        with self.geste:
            avec, avant = self.numero, collections.Counter(r[4] for r in self.lignes)
            for g in gestes:
                self.fait(g)
            fin, vu = time.monotonic() + delai, False
            dernier = time.monotonic()
            numero = self.numero
            with self.verrou:
                while (maintenant := time.monotonic()) < fin:
                    if self.numero != numero:
                        numero, dernier = self.numero, maintenant
                    if motif:
                        vu = any(n > avec and s == "+" and motif.search(r[4]) for n, s, r in self.journal)
                        if vu:
                            break
                    elif maintenant - dernier > 0.9 and not self.en_lecture:
                        break
                    self.verrou.wait(0.1)
                apres = list(self.lignes)
            # Le bilan, pas chaque etape : ce qui a clignote entre-temps est dans
            # le journal (`voir --suivre`).
            bilan = []
            for r in apres:
                if avant[r[4]]:
                    avant[r[4]] -= 1
                elif lisible(r):
                    bilan.append(f"+ {montre(r)}")
            bilan += [f"- {t}" for t, n in avant.items() if n and lisible((0, 0, 0, 0, t))]
            return {"attendu": vu if motif else None, "changements": bilan}


def lisible(r: tuple) -> bool:
    """Cadrans et calendrier : `ecran` les montre, le journal les tait."""
    return sum(c.isalpha() for c in r[4]) >= 3


def montre(r: tuple) -> str:
    return f"({r[0] + r[2] // 2},{r[1] + r[3] // 2}) {r[4]}"
