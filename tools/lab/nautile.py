#!/usr/bin/env python3
"""Indice de performance de Nautile, et ce qui le retient.

    nautile.py [--epreuves calcul,fils,...] [--sortie DOSSIER] [--compare AVANT.json]

Le PC sert `nautile/suite.html` ; le Trigkey l'ouvre. Chaque epreuve rend ses
nombres, croises avec ce que la machine dit d'elle-meme PENDANT cette epreuve :
la console de Nautile (`[LB:CADENCE]`, `[LB:PAGE]`), la charge de chaque coeur
(`[SMP-SAMPLE]`) et les fils les plus occupes (`[PERF-RIP]`).

Une note vaut 100 quand l'epreuve atteint sa reference ; l'indice est leur
moyenne GEOMETRIQUE : une epreuve ratee ne se cache pas derriere les autres.
"""
from __future__ import annotations

import argparse
import io
import json
import math
import re
import sys
import threading
import time
from collections import Counter
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from urllib.parse import unquote, urlsplit

ICI = Path(__file__).resolve().parent
PORT = 8932
# Epreuve : (mesure, reference, sens). References : Chrome 159, Ryzen 7 7800X3D, sur le PC du
# laboratoire, sauf les images par seconde, ou c'est l'ecran qui borne.
REFERENCES = {
    "calcul": ("tours_s", 74398.0, 1), "fils": ("tours_s_8", 507970.0, 1), "document": ("pages_s", 724.5, 1),
    "animation": ("ips", 100.0, 1), "defilement": ("ips", 100.0, 1), "toile": ("ips", 100.0, 1),
    "photos": ("ms", 45.0, -1), "molette": ("ips", 100.0, 1),
}


def note(nom: str, mesures: dict) -> float | None:
    cle, ref, sens = REFERENCES[nom]
    v = mesures.get(cle)
    if not isinstance(v, (int, float)) or v <= 0:
        return None
    n = 100 * (v / ref if sens > 0 else ref / v)
    # Des images regulieres : une image perdue de temps en temps se voit.
    if cle == "ips" and mesures.get("p99"):
        n *= min(1.0, 2 * 1000 / ref / mesures["p99"]) ** 0.5
    return round(max(0.1, min(100.0, n)), 1)


def indice(resultats: dict) -> tuple[float, dict]:
    notes = {n: note(n, resultats.get(n, {})) for n in REFERENCES if n in resultats}
    v = [x or 0.1 for x in notes.values()]
    return (round(math.exp(sum(map(math.log, v)) / len(v)), 1) if v else 0.0), notes


def champs(ligne: str) -> dict:
    return dict(re.findall(r"(\w+)=([^ ]+)", ligne))


def explique(lignes: list[str]) -> dict:
    """Ce que la machine montrait pendant une epreuve."""
    coeurs, fils, noms = [], Counter(), {}
    total = 0
    cadence, page = [], []
    for l in lignes:
        if "[SMP-SAMPLE]" in l:
            coeurs.append([int(x) for x in re.findall(r"\d+", champs(l).get("load", ""))])
        elif "[PERF-RIP]" in l:
            d = champs(l)
            n = int(d.get("user", 0)) + int(d.get("noyau", 0))
            cle = f"{d.get('image', '?').rsplit('/', 1)[-1]}:{d.get('pid')}/{d.get('tid')}"
            fils[cle] += n
            total += n
        elif "[LB:CADENCE]" in l:
            cadence.append(champs(l))
        elif "[LB:PAGE]" in l:
            page.append(champs(l))
    r: dict = {}
    if coeurs:
        moyens = [round(sum(c) / len(c)) for c in zip(*coeurs)]
        r["coeurs"] = moyens
        r["coeurs_occupes"] = round(sum(moyens) / 100, 1)
    if fils:
        r["fils"] = {k: round(100 * v / total) for k, v in fils.most_common(6)}
    if cadence:
        us = [int(c["peinture_us"].split("/")[0]) for c in cadence]
        r["peinture_ms"] = round(sum(us) / len(us) / 1000, 1)
        r["images_s"] = round(sum(int(c["images"]) * 1000 / int(c["duree_ms"]) for c in cadence) / len(cadence), 1)
        r["battements_bloques"] = sum(int(c["bloques"]) for c in cadence)
    if page:
        r["fil_page_pct"] = round(sum(int(p["occupe_pct"]) for p in page) / len(page))
        r["rendu_ms"] = round(sum(int(p["rendu_us"].split("/")[0]) for p in page) / len(page) / 1000, 1)
    # Le goulot : ce qui, seul, empeche d'aller plus vite.
    if r.get("fil_page_pct", 0) >= 75:
        r["goulot"] = "fil de la page"
    elif r.get("peinture_ms", 0) >= 9:
        r["goulot"] = "peinture"
    elif r.get("battements_bloques", 0) > 20:
        r["goulot"] = "tampons d'image"
    elif coeurs and max(r["coeurs"]) >= 90 and r["coeurs_occupes"] < 2:
        r["goulot"] = "un seul coeur"
    return r


class Service:
    def __init__(self, port: int):
        self.etapes: list[tuple[str, float]] = []
        self.resultat: dict | None = None
        self.fini = threading.Event()
        photos = [photo(i) for i in range(4)]
        moi = self

        class H(BaseHTTPRequestHandler):
            protocol_version = "HTTP/1.1"

            def rend(self, corps: bytes, genre: str):
                self.send_response(200)
                self.send_header("Content-Type", genre)
                self.send_header("Content-Length", str(len(corps)))
                self.end_headers()
                self.wfile.write(corps)

            def do_GET(self):
                u = urlsplit(self.path)
                if u.path == "/etape":
                    moi.etapes.append((unquote(u.query), time.monotonic()))
                    self.rend(b"", "text/plain")
                elif m := re.fullmatch(r"/photo(\d)\.jpg", u.path):
                    self.rend(photos[int(m[1]) % 4], "image/jpeg")
                elif u.path == "/":
                    self.rend((ICI / "nautile/suite.html").read_bytes(), "text/html")
                else:
                    self.send_error(404)

            def do_POST(self):
                moi.resultat = json.loads(self.rfile.read(min(65536, int(self.headers["Content-Length"]))))
                self.rend(b"", "text/plain")
                moi.fini.set()

            def log_message(self, *_):
                pass

        self.http = ThreadingHTTPServer(("0.0.0.0", port), H)
        threading.Thread(target=self.http.serve_forever, daemon=True).start()


def photo(i: int) -> bytes:
    from PIL import Image, ImageFilter
    g = Image.effect_noise((2400, 1600), 90).filter(ImageFilter.GaussianBlur(2 + i))
    b = io.BytesIO()
    Image.merge("RGB", (g, g.rotate(180), g.transpose(Image.Transpose.FLIP_LEFT_RIGHT))).save(b, "JPEG", quality=88)
    return b.getvalue()


# Bouton « agrandir » d'une fenetre neuve de Nautile, en 1080p.
PASTILLE_VERTE = (471, 54)


def joue(epreuves: str, dossier: Path, maximise: bool = False) -> dict:
    sys.path.insert(0, str(ICI))
    import bplab
    import observation as obs
    s = Service(PORT)
    adresse = bplab.adresse_vers(bplab.config().get("adresse", "192.168.1.95"))
    url = f"http://{adresse}:{PORT}/" + (f"?e={epreuves}" if epreuves else "")
    lignes: list[tuple[float, str]] = []
    with bplab.client_brdp(15.0) as c:
        lu = int(c.commande("serial-status")["end"])
        r = c.commande("browser-open", url, remplace=1)
        if not r.get("accepted"):
            raise SystemExit(f"navigateur refuse : {r}")
        if maximise:  # le fond anime s'arrete quand rien ne le montre
            time.sleep(3)
            obs.clic(c, *PASTILLE_VERTE)
        reste, crans = "", 0
        fin = time.monotonic() + 240
        while time.monotonic() < fin and not s.fini.is_set():
            bout = int(c.commande("serial-status")["end"])
            while lu < bout:
                e, o = c.serial_read(lu, min(1536, bout - lu))
                lu = max(int(e["next"]), lu + 1)
                reste += o.replace(b"\0", b"").decode(errors="replace")
            *neuves, reste = reste.split("\n")
            t = time.monotonic()
            lignes += [(t, l) for l in neuves]
            if s.etapes and s.etapes[-1][0] == "molette_prete" and crans < 110:
                obs.pointeur(c, 760, 520, molette=1)
                crans += 1
                time.sleep(0.03)
            else:
                time.sleep(0.2)
    dossier.mkdir(parents=True, exist_ok=True)
    (dossier / "console.log").write_text("\n".join(l for _, l in lignes))
    if s.resultat is None:
        (dossier / "etapes.json").write_text(json.dumps(s.etapes))
        raise SystemExit(f"NAUTILE_SANS_RESULTAT etapes={[e for e, _ in s.etapes]}")
    contexte = {}
    for (nom, debut), (_, suite) in zip(s.etapes, s.etapes[1:]):
        contexte["molette" if nom == "molette_prete" else nom] = explique([l for t, l in lignes if debut + 0.5 < t <= suite + 0.5])
    return {"mesures": s.resultat, "machine": contexte}


def affiche(r: dict, avant: dict | None = None) -> None:
    i, notes = indice(r["mesures"])
    vieux, vieilles = indice(avant["mesures"]) if avant else (None, {})
    for n, v in notes.items():
        m = r["machine"].get(n, {})
        print(f"{n:11} {v if v is not None else 'ECHEC':>6}" + (f" (avant {vieilles.get(n)})" if avant else "")
              + f"  {json.dumps(r['mesures'][n], ensure_ascii=False)}  {json.dumps(m, ensure_ascii=False)}")
    print(f"NAUTILE_INDICE {i}" + (f" avant={vieux}" if avant else ""))


def main() -> int:
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("--epreuves", default="")
    p.add_argument("--sortie", type=Path, default=Path.home() / "lab/nautile-perf/dernier")
    p.add_argument("--compare", type=Path)
    p.add_argument("--maximise", action="store_true", help="fenetre maximisee : sans le cout du fond anime")
    p.add_argument("--sert", action="store_true", help="servir seulement, pour un autre navigateur")
    o = p.parse_args()
    if o.sert:
        s = Service(PORT)
        s.fini.wait(300)
        print(json.dumps(s.resultat))
        return 0 if s.resultat else 1
    r = joue(o.epreuves, o.sortie, o.maximise)
    (o.sortie / "resultat.json").write_text(json.dumps(r, ensure_ascii=False, indent=1))
    affiche(r, json.loads(o.compare.read_text()) if o.compare else None)
    return 0


if __name__ == "__main__":
    sys.exit(main())
