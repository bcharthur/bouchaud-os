#!/usr/bin/env python3
"""Le bureau du Trigkey EN DIRECT (BOUCHAUD_LAB_VUE_DIRECTE_V1).

`bplab.py direct` tient une connexion authentifiee au port 2224 : le noyau y
pousse les tuiles qui changent et la console serie. Ce relais les redonne a la
page http://127.0.0.1:8770/ (image, console, souris, clavier) et aux autres
commandes de `bplab.py`, qui regardent alors le flux au lieu de capturer.

Le relais n'ecoute que sur la boucle locale. Une page web quelconque du
navigateur peut viser 127.0.0.1 : l'hote et l'origine sont donc verifies.
"""

from __future__ import annotations

import json
import os
import queue
import socket
import struct
import threading
import time
import urllib.request
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

PORT_VUE = 2224
PORT_PAGE = 8770
TUILE = 64
ENTETE = "X-Bouchaud-Direct"
CONSOLE_MAX = 4 << 20


def bloc(nature: bytes, charge: bytes) -> bytes:
    return nature + struct.pack("<I", len(charge)) + charge


class Bureau:
    """Le dernier etat connu du bureau, et ceux qui le regardent."""

    def __init__(self):
        self.verrou = threading.Condition()
        self.un_ordre = threading.Lock()
        self.dimensions = b""
        self.tuiles: dict[bytes, bytes] = {}
        self.images: dict[bytes, tuple[bytes, tuple]] = {}
        self.console = bytearray()
        self.spectateurs: list[queue.Queue] = []
        self.en_ligne = False
        self.change = time.monotonic()
        self.sales: set[tuple[int, int]] = set()
        self.envoie = None
        self.reponses: queue.Queue = queue.Queue()

    def recoit(self, nature: bytes, charge: bytes) -> None:
        if nature == b"R":
            self.reponses.put(json.loads(charge))
            return
        with self.verrou:
            if nature == b"D":
                self.dimensions, self.en_ligne = charge, True
                self.tuiles.clear()
                self.sales.clear()
            elif nature == b"T":
                self.tuiles[charge[:2]] = charge
                self.sales.add((charge[0], charge[1]))
                self.change = time.monotonic()
            elif nature == b"S":
                self.console += charge
                del self.console[:-CONSOLE_MAX]
            self._diffuse(bloc(nature, charge))
            self.verrou.notify_all()

    def _diffuse(self, octets: bytes) -> None:
        for s in list(self.spectateurs):
            try:
                s.put_nowait(octets)
            except queue.Full:
                # Trop lent : il se reconnectera et recevra l'etat courant.
                self.spectateurs.remove(s)
                s.fini = True

    def coupe(self, raison: str) -> None:
        with self.verrou:
            self.en_ligne, self.envoie = False, None
            self._diffuse(bloc(b"X", raison.encode()[:200]))
            self.verrou.notify_all()

    def regarde(self) -> queue.Queue:
        f: queue.Queue = queue.Queue(20000)
        f.fini = False
        with self.verrou:
            if self.en_ligne:
                f.put(bloc(b"D", self.dimensions))
                for t in self.tuiles.values():
                    f.put(bloc(b"T", t))
                f.put(bloc(b"F", b"\0\0\0\0"))
            f.put(bloc(b"S", bytes(self.console[-65536:])))
            self.spectateurs.append(f)
        return f

    def quitte(self, f) -> None:
        with self.verrou:
            if f in self.spectateurs:
                self.spectateurs.remove(f)

    def ordre(self, champs: dict) -> dict:
        with self.un_ordre:  # une reponse par ordre, dans l'ordre
            envoie = self.envoie
            if envoie is None or not self.en_ligne:
                raise ConnectionError("Trigkey hors ligne")
            while not self.reponses.empty():
                self.reponses.get_nowait()
            envoie(champs)
            try:
                return self.reponses.get(timeout=5)
            except queue.Empty:
                raise TimeoutError("le Trigkey ne repond pas") from None

    def stable(self, calme: float, delai: float) -> bool:
        """Attend que rien n'ait bouge pendant `calme` secondes."""
        fin = time.monotonic() + delai
        with self.verrou:
            while time.monotonic() < fin:
                reste = calme - (time.monotonic() - self.change)
                if self.en_ligne and reste <= 0:
                    return True
                self.verrou.wait(min(max(reste, 0.02), 0.2))
        return False

    def prend_sales(self, calme: float, patience: float) -> set[tuple[int, int]]:
        """Les tuiles changees depuis l'appel precedent. Attend la fin du
        mouvement, au plus `patience` secondes apres son debut."""
        with self.verrou:
            while not (self.en_ligne and self.sales):
                self.verrou.wait(1)
            debut = time.monotonic()
            while time.monotonic() - debut < patience and time.monotonic() - self.change < calme:
                self.verrou.wait(0.05)
            sales, self.sales = self.sales, set()
            return sales

    def image(self, decode, zone=None) -> tuple[int, int, bytes]:
        """(largeur, hauteur, RVB) de l'instant, entier ou `zone` x,y,l,h."""
        with self.verrou:
            if not self.en_ligne:
                raise ConnectionError("Trigkey hors ligne")
            l, h = struct.unpack("<HH", self.dimensions)
            tuiles = dict(self.tuiles)
        x0, y0, zl, zh = zone or (0, 0, l, h)
        x1, y1 = min(x0 + zl, l), min(y0 + zh, h)
        if not (0 <= x0 < x1 and 0 <= y0 < y1):
            raise ValueError("zone hors de l'ecran")
        sortie = bytearray((x1 - x0) * (y1 - y0) * 3)
        for cle, t in tuiles.items():
            tx, ty = cle[0] * TUILE, cle[1] * TUILE
            if tx >= x1 or ty >= y1 or tx + TUILE <= x0 or ty + TUILE <= y0:
                continue
            connue = self.images.get(cle)
            if connue is None or connue[0] is not t:
                connue = (t, decode(t[2:]))
                self.images[cle] = connue
            tl, th, rvb = connue[1]
            a, b = max(tx, x0), min(tx + tl, x1)
            for y in range(max(ty, y0), min(ty + th, y1)):
                s = ((y - ty) * tl + a - tx) * 3
                d = ((y - y0) * (x1 - x0) + a - x0) * 3
                sortie[d:d + (b - a) * 3] = rvb[s:s + (b - a) * 3]
        return x1 - x0, y1 - y0, bytes(sortie)


def recois(sock: socket.socket, client, bureau: Bureau) -> None:
    """Lit les blocs jusqu'a la coupure. `client` garde deja des octets lus."""
    tampon = client._lecteur._tampon
    while True:
        while len(tampon) >= 5:
            n = struct.unpack_from("<I", tampon, 1)[0]
            if n > 1 << 20:
                raise ValueError("bloc demesure")
            if len(tampon) < 5 + n:
                break
            bureau.recoit(bytes(tampon[:1]), bytes(tampon[5:5 + n]))
            del tampon[:5 + n]
        morceau = sock.recv(1 << 18)
        if not morceau:
            raise ConnectionError("flux ferme")
        tampon += morceau


def suit(connecte, bureau: Bureau) -> None:
    """Se connecte, suit, recommence : un redemarrage ne coupe que l'image."""
    while True:
        try:
            client = connecte()
            sock = client._sock
            sock.settimeout(15)
            sock.setsockopt(socket.IPPROTO_TCP, socket.TCP_NODELAY, 1)
            bureau.envoie = client._envoie
            recois(sock, client, bureau)
        except Exception as e:  # noqa: BLE001 - toute panne mene a une nouvelle tentative
            bureau.coupe(f"{type(e).__name__} : {e}")
            try:
                client.abandonne()
            except Exception:  # noqa: BLE001
                pass
        time.sleep(1)


def page(bureau: Bureau, obs, port: int = PORT_PAGE, lecteur=None) -> ThreadingHTTPServer:
    html = Path(__file__).with_name("direct.html").read_bytes()
    hotes = {f"127.0.0.1:{port}", f"localhost:{port}"}
    # BO_DIRECT_HOTES : adresses IP LITTERALES supplementaires (« 192.168.1.57:8771 »),
    # pour un telephone du reseau local derriere un relais. Un nom de domaine
    # qui designerait cette machine n'y figure pas : la parade reste entiere.
    hotes |= {h for h in os.environ.get("BO_DIRECT_HOTES", "").split(",")
              if h and h.rsplit(":", 1)[0].replace(".", "").isdigit()}

    class Poignee(BaseHTTPRequestHandler):
        def log_message(self, *_):
            pass

        def rend(self, code: int, genre: str, corps: bytes) -> None:
            self.send_response(code)
            self.send_header("Content-Type", genre)
            self.send_header("Content-Length", str(len(corps)))
            self.send_header("Cache-Control", "no-store")
            self.send_header("X-Frame-Options", "DENY")
            self.end_headers()
            self.wfile.write(corps)

        def permis(self) -> bool:
            # Hote : contre un nom de domaine qui designerait 127.0.0.1.
            # Entete propre : une page d'un autre site ne peut pas la poser.
            if self.headers.get("Host") in hotes and (self.path == "/" or self.headers.get(ENTETE) == "1"):
                return True
            self.rend(403, "text/plain", b"refuse")
            return False

        def do_GET(self):
            if not self.permis():
                return
            chemin, _, requete = self.path.partition("?")
            arguments = dict(p.split("=", 1) for p in requete.split("&") if "=" in p)
            try:
                if chemin == "/":
                    self.rend(200, "text/html; charset=utf-8", html)
                elif chemin == "/flux":
                    self.flux()
                elif chemin == "/image":
                    if "calme" in arguments:
                        bureau.stable(float(arguments["calme"]), float(arguments.get("delai", "20")))
                    zone = tuple(map(int, arguments["zone"].split(","))) if "zone" in arguments else None
                    l, h, rvb = bureau.image(obs.decode_qoi, zone)
                    self.rend(200, "application/octet-stream", struct.pack("<HH", l, h) + rvb)
                elif chemin == "/texte" and lecteur:
                    self.rend(200, "application/json", json.dumps({"numero": lecteur.numero, "lignes": lecteur.ecran()}).encode())
                elif chemin == "/changements" and lecteur:
                    n, lignes = lecteur.depuis(int(arguments.get("depuis", lecteur.numero)), 20)
                    self.rend(200, "application/json", json.dumps({"numero": n, "lignes": lignes}).encode())
                elif chemin == "/console":
                    with bureau.verrou:
                        corps = bytes(bureau.console[-int(arguments.get("octets", "65536")):])
                    self.rend(200, "text/plain; charset=utf-8", corps)
                else:
                    self.rend(404, "text/plain", b"inconnu")
            except ConnectionError as e:
                self.rend(503, "text/plain; charset=utf-8", str(e).encode())
            except ValueError as e:
                self.rend(400, "text/plain; charset=utf-8", str(e).encode())

        def flux(self) -> None:
            self.send_response(200)
            self.send_header("Content-Type", "application/octet-stream")
            self.send_header("Cache-Control", "no-store")
            self.end_headers()
            f = bureau.regarde()
            try:
                while not f.fini:
                    try:
                        lot = [f.get(timeout=5)]
                    except queue.Empty:
                        lot = [bloc(b"V", b"")]
                    while len(lot) < 600 and not f.empty():
                        lot.append(f.get_nowait())
                    self.wfile.write(b"".join(lot))
            except OSError:
                pass
            finally:
                bureau.quitte(f)

        def do_POST(self):
            if not self.permis():
                return
            n = int(self.headers.get("Content-Length") or 0)
            if self.path not in ("/entree", "/agit") or not 0 < n <= 65536:
                self.rend(404, "text/plain", b"inconnu")
                return
            try:
                if self.path == "/agit":
                    d = json.loads(self.rfile.read(n))
                    r = lecteur.agit(d["gestes"], d.get("attend", ""), min(float(d.get("delai", 10)), 300))
                    self.rend(200, "application/json", json.dumps(r).encode())
                    return
                r = {"accepted": True}
                for champs in json.loads(self.rfile.read(n)):
                    if champs.get("cmd") not in ("souris", "geste", "touche"):
                        raise ValueError("ordre refuse")
                    r = bureau.ordre(champs)
                    if not r.get("accepted"):
                        break
                self.rend(200, "application/json", json.dumps(r).encode())
            except (ConnectionError, TimeoutError, OSError) as e:
                self.rend(503, "text/plain; charset=utf-8", str(e).encode())
            except obs.UtilisateurActif as e:
                self.rend(409, "text/plain; charset=utf-8", str(e).encode())
            except (ValueError, AttributeError, TypeError, KeyError) as e:
                self.rend(400, "text/plain; charset=utf-8", str(e).encode())

    class Serveur(ThreadingHTTPServer):
        daemon_threads = True
        allow_reuse_address = True

    return Serveur(("127.0.0.1", port), Poignee)


# --- Pour les autres commandes de bplab ---------------------------------------

class Relais:
    """Le relais deja lance, vu par `observation.py` comme un client BRDP."""

    def __init__(self, port: int = PORT_PAGE):
        self.base = f"http://127.0.0.1:{port}"

    def demande(self, chemin: str, corps=None, delai: float = 40) -> bytes:
        r = urllib.request.Request(self.base + chemin, corps, {ENTETE: "1"})
        with urllib.request.urlopen(r, timeout=delai) as f:
            return f.read()

    def present(self) -> bool:
        try:
            self.demande("/image?zone=0,0,1,1", delai=2)
            return True
        except OSError:
            return False

    def ordre(self, champs: dict) -> dict:
        return json.loads(self.demande("/entree", json.dumps([champs]).encode()))

    def image(self, zone=None, calme: float | None = None, delai: float = 20) -> tuple[int, int, bytes]:
        q = [f"zone={','.join(map(str, zone))}"] if zone else []
        if calme is not None:
            q += [f"calme={calme}", f"delai={delai}"]
        d = self.demande("/image" + ("?" + "&".join(q) if q else ""), delai=delai + 20)
        return (*struct.unpack("<HH", d[:4]), d[4:])
