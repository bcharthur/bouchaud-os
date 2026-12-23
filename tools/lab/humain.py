#!/usr/bin/env python3
"""Se servir du Trigkey comme une personne, et voir ce qu'elle verrait.

    humain.py SCENARIO...        (repos vite cercles secoue dock fenetre lanceur tout)

La machine joue les gestes elle-meme (`geste`, mille rapports par seconde) :
la main ne s'arrete donc jamais pendant qu'on lit, ici, l'indice de fluidite
ressentie (`ressenti`) et la console. Chaque anomalie est dite au moment ou elle
arrive ; `Humain.quand_ca_coince` peut agir aussitot (capture, autre geste).
"""
from __future__ import annotations

import random
import re
import sys
import time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import observation as obs  # noqa: E402

CHAMPS = ("t_ms", "indice", "cause", "gestes", "trames", "avances", "trou_us", "main_us", "main_max_us")
A_VOIR = re.compile(r"PANI|SEGV|SECURITY|BROKEN|watchdog|FATAL|refus|LENT", re.I)


class Humain:
    def __init__(self, client, hasard: int = 1):
        self.c, self.h, self.releves = client, random.Random(hasard), []
        self.lu = obs.ordre(client, "serial status")["end"]
        self.numero = self._ressenti(0)["suivant"]
        self.reste = ""
        self.quand_ca_coince = None

    def _ressenti(self, depuis: int) -> dict:
        while True:
            r = obs.ordre(self.c, "ressenti", depuis=depuis)
            if len(r["releves"]) < 16 or depuis:
                return r
            depuis = r["suivant"]

    # --- la main : ne fait qu'ajouter a la file de la machine
    def va(self, x: int, y: int, ms: int | None = None, boutons: int = 0, molette: int = 0, courbe: int | None = None) -> None:
        if ms is None:
            ms = self.h.randint(120, 260)
        if courbe is None:
            courbe = self.h.randint(-40, 40)
        while not (r := obs.ordre(self.c, "geste", x=max(0, x), y=max(0, y), ms=ms, boutons=boutons,
                                  molette=128 + molette, courbe=128 + courbe))["accepted"]:
            if not self.attente():
                raise obs.UtilisateurActif("la souris reelle a bouge il y a moins de 10 s")
            self.regarde()
        self._en_file = r["attente"]

    def clic(self, x: int, y: int, bouton: int = 1) -> None:
        self.va(x, y)
        for b, ms in ((0, 40), (bouton, 70), (0, 40)):
            self.va(x, y, ms, b, courbe=0)

    def glisse(self, *points: tuple[int, int], ms: int = 350) -> None:
        self.va(*points[0])
        self.va(*points[0], 60, 1, courbe=0)
        for p in points[1:]:
            self.va(*p, ms, 1)
        self.va(*points[-1], 30, 0, courbe=0)

    def attente(self) -> int:
        return obs.ordre(self.c, "ressenti", depuis=0xFFFFFFFF)["attente"]

    # --- les yeux : a tout moment, sans arreter la main
    def regarde(self) -> int:
        r = self._ressenti(self.numero)
        self.numero = r["suivant"]
        for v in r["releves"]:
            d = dict(zip(CHAMPS, v))
            self.releves.append(d)
            if d["indice"] < 90:
                print(f"  ! {d['t_ms'] / 1000:9.2f}s indice {d['indice']:3} {d['cause']:9} trou {d['trou_us'] / 1000:.0f} ms, "
                      f"main {d['main_us'] / 1000:.0f}/{d['main_max_us'] / 1000:.0f} ms, {d['avances']}/{d['trames']} avances", flush=True)
                if self.quand_ca_coince:
                    self.quand_ca_coince(d)
        fin = obs.ordre(self.c, "serial status")["end"]
        while self.lu < fin:
            e, octets = self.c.serial_read(self.lu, 1024)
            if not octets:
                break
            self.lu = e["next"]
            self.reste += octets.replace(b"\0", b"").decode(errors="replace")
        *lignes, self.reste = self.reste.split("\n")
        for ligne in lignes:
            if A_VOIR.search(ligne):
                print("  >", ligne[-200:], flush=True)
        return r["attente"]

    def suit(self, duree: float = 0.0) -> None:
        """Regarde jusqu'a la fin des gestes en file, et au moins `duree` s."""
        fin = time.monotonic() + duree
        while self.regarde() or time.monotonic() < fin:
            time.sleep(0.05)

    def bilan(self, nom: str, depuis: int) -> dict:
        v = self.releves[depuis:]
        if not v:
            return {}
        i = sorted(d["indice"] for d in v)
        b = {"scenario": nom, "indice_moyen": round(sum(i) / len(i)), "indice_pire": i[0], "sous_90": sum(x < 90 for x in i),
             "releves": len(i), "gestes_s": round(sum(d["gestes"] for d in v) / len(v) * 2), "avances_s": round(sum(d["avances"] for d in v) / len(v) * 2),
             "trou_max_ms": round(max(d["trou_us"] for d in v) / 1000), "main_ms": round(sum(d["main_us"] for d in v) / len(v) / 1000, 1),
             "main_max_ms": round(max(d["main_max_us"] for d in v) / 1000)}
        print(" ".join(f"{k}={x}" for k, x in b.items()), flush=True)
        return b


# --- Ce que fait une personne ------------------------------------------------

def repos(m):
    m.suit(4)


def vite(m):
    """De grands gestes rapides, d'un bout a l'autre du bureau."""
    for _ in range(24):
        m.va(m.h.randint(80, 1500), m.h.randint(90, 900), m.h.randint(90, 220))
    m.suit()


def cercles(m):
    for i in range(6):
        for x, y in ((1100, 300), (1100, 720), (500, 720), (500, 300)):
            m.va(x, y, 110, courbe=52)
    m.suit()


def secoue(m):
    """La main qui secoue la souris pour retrouver le pointeur."""
    for i in range(36):
        m.va(400 + 700 * (i % 2) + m.h.randint(-40, 40), 480 + m.h.randint(-60, 60), m.h.randint(55, 90))
    m.suit()


def dock(m):
    m.va(560, 1032, 250)
    for x in (1300, 620, 1250, 700, 960):
        m.va(x, 1032, 450, courbe=0)
    m.va(900, 500)
    m.suit()


def lanceur(m):
    for _ in range(2):
        m.clic(672, 1020)
        m.va(900, 400, 300)
        m.va(1100, 600, 300)
        m.clic(672, 1020)
        m.va(700, 300, 300)
    m.suit(1)


def fenetre(m):
    """Ouvre un terminal, le promene vite, le ferme."""
    m.clic(740, 1032)
    m.suit(2)
    titre = obs.ordre(m.c, "ecran etat").get("fenetre", "")
    print("  fenetre", repr(titre))
    r = cadre(m)
    if not r:
        return
    x, y, fx, fy = r
    m.glisse((x, y), (x + 350, y + 160), (x - 250, y + 60), (x + 300, y + 220), (x, y), ms=260)
    m.clic(fx, fy)
    m.suit(0.5)


def cadre(m):
    """Un point de la barre de titre, puis le bouton Fermer : le bureau publie ses fenetres au journal."""
    fin = obs.ordre(m.c, "serial status")["end"]
    texte = b""
    q = max(0, fin - 40000)
    while q < fin:
        e, o = m.c.serial_read(q, 1024)
        if not o:
            break
        texte, q = texte + o, e["next"]
    v = re.findall(rb"FENETRE_GEOMETRIE x=(-?\d+) y=(-?\d+) w=(\d+) h=\d+ fermer_x=(\d+) fermer_y=(\d+)", texte)
    if not v:
        return None
    x, _, l, fx, fy = map(int, v[-1])
    return x + l // 2, fy, fx, fy


SCENARIOS = {f.__name__: f for f in (repos, vite, cercles, secoue, dock, lanceur, fenetre)}


def joue(client, noms) -> list[dict]:
    m = Humain(client)
    bilans = []
    for nom in noms:
        print("==", nom, flush=True)
        n = len(m.releves)
        SCENARIOS[nom](m)
        bilans.append(m.bilan(nom, n))
    return bilans


if __name__ == "__main__":
    import bplab
    noms = sys.argv[1:] or ["tout"]
    if noms == ["tout"]:
        noms = list(SCENARIOS)
    with bplab.client_brdp(15.0) as c:
        joue(c, noms)
