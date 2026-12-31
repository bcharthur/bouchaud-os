#!/usr/bin/env python3
"""Le reseau chiffre des applications natives (BOUCHAUD_BO_SUR_V1).

`userland/apps/essai-natif/src/sur.rs` lit et envoie par `bo::Site`, et
converse par `bo::Secure` avec les serveurs de ce banc : un bon, un certificat
d'une autorite inconnue, un pour un autre nom, un perime, et un serveur qui ne
chiffre pas. La personne n'est interrogee qu'une fois.

Par couche : une session sert plusieurs demandes et se reprend ; une reponse
compressee est rendue entiere, et bornee ; un envoi ne part jamais deux fois.
Dix demandes sont menees de front (`bo::Group`) sans perdre un geste.

Puis Meteo (`userland/apps/meteo`), une vraie application : une ville cherchee,
choisie, son temps ; et hors ligne, le dernier releve, date.

L'autorite du bon serveur est nee et morte ici (feature `banc-ca-dev`, jamais
livree). Les serveurs notent ce qu'ils recoivent : a un serveur refuse, rien.

Niveau de preuve : QEMU (TCG ou KVM), jamais PHYSICAL.
Sortie : BANC_RESEAU_SUR_OK, ou BANC_RESEAU_SUR_ECHEC (code 1).
"""
from __future__ import annotations

import argparse
import gzip
import json
import os
import re
import shutil
import socket
import ssl
import subprocess
import sys
import threading
import time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import banc_api_native  # noqa: E402
from banc_api_native import CIBLE  # noqa: E402
from banc_permissions import FATAL, RACINE, constante  # noqa: E402

GRANDE = bytes(i * i % 251 for i in range(300_000))


LIEUX = {"results": [{"name": "Paris", "latitude": 48.85341, "longitude": 2.3488, "admin1": "\u00cele-de-France", "country": "France"},
                     {"name": "Paris", "latitude": 33.66094, "longitude": -95.55551, "admin1": "Texas", "country": "\u00c9tats-Unis"}]}
PREVISION = {"current": {"time": "2026-12-30T10:15", "temperature_2m": 10.1, "weather_code": 61, "wind_speed_10m": 16.1, "is_day": 1},
             "daily": {"time": ["2026-12-30", "2026-12-31", "2027-01-01", "2027-01-02", "2027-01-03"], "weather_code": [80, 1, 0, 71, 95],
                       "temperature_2m_max": [10.4, 8.4, 10.9, 5.8, 6.4], "temperature_2m_min": [8.4, 5.5, 4.5, -2.7, 1.3]}}


def somme(o: bytes) -> int:
    s = 0
    for b in o:
        s = (s * 31 + b) & 0xFFFFFFFF
    return s


def openssl(*a: str):
    r = subprocess.run(["openssl", *a], capture_output=True, text=True)
    if r.returncode:
        sys.exit(f"openssl {a[0]} : {r.stderr.strip()}")


class Serveur(threading.Thread):
    """TLS 1.3 ; `cle` absente : HTTP en clair."""
    def __init__(self, cert: Path | None, cle: Path | None = None):
        super().__init__(daemon=True)
        self.s, self.recu, self.ctx = socket.create_server(("127.0.0.1", 0)), [], None
        self.port = self.s.getsockname()[1]
        self.rang, self.de_front, self.pointe, self.verrou = 0, 0, 0, threading.Lock()
        if cert:
            self.ctx = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
            self.ctx.minimum_version = ssl.TLSVersion.TLSv1_3
            self.ctx.load_cert_chain(cert, cle)
        self.start()

    def run(self):
        while True:
            try:
                c, _ = self.s.accept()
            except OSError:
                return
            threading.Thread(target=self.sert, args=(c,), daemon=True).start()

    def eteint(self):
        self.s.shutdown(socket.SHUT_RDWR)
        self.s.close()

    def sert(self, c: socket.socket):
        try:
            c.settimeout(60)
            if self.ctx:
                c = self.ctx.wrap_socket(c, server_side=True)
            with self.verrou:
                self.rang += 1
                rang = self.rang
            while True:
                demande = b""
                while b"\r\n\r\n" not in demande:
                    morceau = c.recv(4096)
                    if not morceau:
                        return
                    demande += morceau
                self.recu.append(demande)
                tete, _, corps = demande.partition(b"\r\n\r\n")
                chemin = tete.split()[1].decode()
                if not chemin.startswith("/s/"):
                    break
                taille = re.search(rb"(?i)content-length: (\d+)", tete)
                while taille and len(corps) < int(taille.group(1)):
                    corps += c.recv(65536)
                if not self.session(c, chemin[3:], corps, rang):
                    c.unwrap()
                    c.close()
                    return
            if tete.startswith(b"ECHO "):
                while len(corps) < int(tete.split()[1]):
                    corps += c.recv(65536)
                c.sendall(corps)
            elif not self.repond(c, chemin):
                c.close()  # Sans close_notify : une coupure.
                return
            if self.ctx:
                c.unwrap()
            c.close()
        except OSError:
            pass

    def session(self, c, quoi: str, corps: bytes, rang: int) -> bool:
        """Faux : raccroche apres, sans l'avoir annonce."""
        if quoi == "avale":
            return False
        entete = b""
        if quoi == "lente":
            with self.verrou:
                self.de_front += 1
                self.pointe = max(self.pointe, self.de_front)
            time.sleep(1)
            with self.verrou:
                self.de_front -= 1
        elif quoi in ("comprimee", "bombe", "abimee"):
            corps, entete = gzip.compress(bytes(8 << 20) if quoi == "bombe" else GRANDE), b"Content-Encoding: gzip\r\n"
            if quoi == "abimee":
                corps = corps[:-8] + bytes(b ^ 1 for b in corps[-8:-4]) + corps[-4:]
        elif quoi != "recois":
            corps = b"%d" % rang
        c.sendall(b"HTTP/1.1 200 OK\r\n" + entete + b"Content-Length: %d\r\n\r\n" % len(corps) + corps)
        return quoi != "raccroche"

    def repond(self, c, chemin: str) -> bool:
        ok = b"HTTP/1.1 200 OK\r\n"
        if chemin == "/page":
            c.sendall(ok + b"Content-Length: 7\r\n\r\nbonjour")
        elif chemin == "/grande":
            c.sendall(ok + b"Content-Length: %d\r\n\r\n" % len(GRANDE) + GRANDE)
        elif chemin.startswith("/v1/"):
            corps = json.dumps(LIEUX if "/search?" in chemin else PREVISION).encode()
            c.sendall(ok + b"Transfer-Encoding: chunked\r\n\r\n%x\r\n" % len(corps) + corps + b"\r\n0\r\n\r\n")
        elif chemin == "/morceaux":
            c.sendall(ok + b"Transfer-Encoding: chunked\r\n\r\n")
            for i in range(0, len(GRANDE), 70_001):
                m = GRANDE[i:i + 70_001]
                c.sendall(b"%x\r\n" % len(m) + m + b"\r\n")
            c.sendall(b"0\r\n\r\n")
        elif chemin in ("/sans-longueur", "/coupee-sans-longueur"):
            c.sendall(ok + b"\r\nbonjour")
            return chemin == "/sans-longueur"
        elif chemin == "/coupee":
            c.sendall(ok + b"Content-Length: 1000\r\n\r\nbonjour")
            return False
        else:
            c.sendall(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n")
        return True


class Banc(banc_api_native.Banc):
    def certificats(self, d: Path) -> dict[str, tuple[Path, Path]]:
        d.mkdir(parents=True, exist_ok=True)
        ec = ("-newkey", "ec", "-pkeyopt", "ec_paramgen_curve:prime256v1", "-nodes")
        for ca in ("ca", "ca-inconnue"):
            openssl("req", "-x509", *ec, "-days", "30", "-subj", f"/CN=Bouchaud banc {ca}", "-keyout", str(d / f"{ca}.key"), "-out", str(d / f"{ca}.pem"),
                    "-addext", "basicConstraints=critical,CA:TRUE", "-addext", "keyUsage=critical,keyCertSign,cRLSign")
        openssl("x509", "-in", str(d / "ca.pem"), "-outform", "DER", "-out", str(d / "ca.der"))
        jour = lambda n: time.strftime("%Y%m%d%H%M%SZ", time.gmtime(time.time() + n * 86400))  # noqa: E731
        # `openssl x509` ne date un certificat que depuis la 3.4 ; `openssl ca`, toujours.
        (d / "ca.cnf").write_text(f"[ca]\ndefault_ca=ici\n[ici]\ndatabase={d}/index.txt\nserial={d}/serie\nunique_subject=no\nnew_certs_dir={d}\n"
                                  "default_md=sha256\npolicy=nom\n[nom]\ncommonName=supplied\n")
        (d / "index.txt").write_text("")
        (d / "serie").write_text("01\n")
        faits = {}
        for nom, ca, sujet, fin in (("bon", "ca", "10.0.2.2", 20), ("inconnu", "ca-inconnue", "10.0.2.2", 20),
                                    ("autre", "ca", "exemple.org", 20), ("perime", "ca", "10.0.2.2", -5)):
            cle, cert, ext = d / f"{nom}.key", d / f"{nom}.pem", d / f"{nom}.ext"
            ext.write_text(f"subjectAltName=DNS:{sujet}\nbasicConstraints=CA:FALSE\nextendedKeyUsage=serverAuth\n")
            openssl("req", *ec, "-subj", f"/CN={sujet}", "-keyout", str(cle), "-out", str(d / "csr"))
            openssl("ca", "-batch", "-notext", "-config", str(d / "ca.cnf"), "-in", str(d / "csr"), "-cert", str(d / f"{ca}.pem"),
                    "-keyfile", str(d / f"{ca}.key"), "-startdate", jour(-10), "-enddate", jour(fin), "-extfile", str(ext), "-out", str(cert))
            faits[nom] = (cert, cle)
        return faits

    def construit(self):
        certs = self.certificats(self.sortie / "certs")
        self.serveurs = {n: Serveur(*c) for n, c in certs.items()} | {"clair": Serveur(None), "lieux": Serveur(*certs["bon"]), "meteo": Serveur(*certs["bon"])}
        ou = {n: f"10.0.2.2:{s.port}" for n, s in self.serveurs.items()}
        chaine = re.search(r'^channel *= *"(.*)"', (RACINE / "rust-toolchain.toml").read_text(), re.M).group(1)
        subprocess.run(["rustup", "target", "add", "--toolchain", chaine, CIBLE], check=False, capture_output=True)
        cible = (self.sortie / "cible").resolve()
        for projet, option, nom in (("essai-natif", "banc-ca-dev", "essai-sur"), ("meteo", "banc", "meteo")):
            subprocess.run(["cargo", f"+{chaine}", "build", "--release", "-q", "--locked", "--target", CIBLE, "--features", option, "--bin", nom,
                            "--manifest-path", str(RACINE / f"userland/apps/{projet}/Cargo.toml")], check=True, cwd="/",
                           env=dict(os.environ, CARGO_TARGET_DIR=str(cible), BOUCHAUD_CA_BANC_DEV=str((self.sortie / "certs/ca.der").resolve()),
                                    BO_METEO_LIEUX=ou["lieux"], BO_METEO_PREVISION=ou["meteo"], ESSAI_BON=ou["bon"], ESSAI_INCONNU=ou["inconnu"], ESSAI_AUTRE_NOM=ou["autre"], ESSAI_PERIME=ou["perime"], ESSAI_CLAIR=ou["clair"]))
        scen = self.sortie / "scen"
        installees = scen / "home/atelier/Applications"
        for d in (installees, scen / "tmp", scen / "persist/.bouchaud"):
            d.mkdir(parents=True, exist_ok=True)
        binaire = cible / CIBLE / "release/essai-sur"
        print(f"  application : {binaire.stat().st_size // 1024} Kio, autorites comprises")
        shutil.copy(binaire, installees / "Sur.bo")
        shutil.copy(binaire.with_name("meteo"), installees / "Météo.bo")
        (scen / "garde-vm-vivante").write_text("")
        subprocess.run([str(RACINE / "tools/release/build_commande.sh"), str((scen / "bin/commande-gui").resolve())], check=True, stdout=subprocess.DEVNULL)
        (scen / "autorun").write_text("export BO_ATELIER_OUVRE=0\nexport BO_AUTOSTART_APP=/home/atelier/Applications/Sur.bo\ndesktop\n")
        self.disque = self.sortie / "disque.img"
        subprocess.run(["./mkdisk.sh", str(scen.resolve())], cwd=RACINE / "tools/userland",
                       env=dict(os.environ, IMAGE=str(self.disque.resolve())), check=True, stdout=subprocess.DEVNULL)
        self.haut = constante("src/gui/window.rs", r"const BAR_H: usize = (\d+)")
        self.garde = constante("src/gui/atelier/question.rs", r"GARDE_MS: u64 = (\d+)") / 1000

    def joue(self):
        self.exige(self.attend(r"BOUCHAUD_PERMISSION_DEMANDE .*permission=reseau", self.o.attente_boot) is not None, "la personne est interrogee")
        time.sleep(1.2)
        self.capture("01-question")
        self.largeur = int((self.sortie / "01-question.ppm").read_bytes()[:20].split()[1])
        self.repond(True)
        self.exige(self.attend(r"SONDE_SUR groupe_pret=1", 240) is not None, "les couches repondent")
        for _ in range(4):
            time.sleep(0.2)
            self.tape("n")
        self.exige(self.attend(r"SONDE_SUR fini=1", 240) is not None, "l'application va au bout")
        vu = dict(re.findall(r"SONDE_SUR (\w+)=(\S*)", self.texte()))
        grande, mot = f"200:{len(GRANDE)}:{somme(GRANDE)}", f"200:7:{somme(b'bonjour')}"
        self.exige(re.search(r"BOUCHAUD_PERMISSION_DEMANDE .*objet=\"[^\"]* et 3 autres adresses\"", self.texte()) is not None,
                   "la question dit combien d'adresses l'accord ouvre")
        for nom, attendu, quoi in (
                ("page", mot, "une page se lit"), ("grande", grande, "300 Ko arrivent intacts"), ("morceaux", grande, "par morceaux aussi"),
                ("sans_longueur", mot, "sans longueur annoncee, la fin DITE suffit"), ("absente", "404:0:0", "une page absente est une reponse"),
                ("trop_grande", "TropGrand", "la taille maximale est tenue"),
                ("trop_sans_longueur", "TropGrand", "meme quand le serveur n'annonce rien"), ("coupee", "Ferme", "une page arrivee a moitie est une erreur"),
                ("coupee_sans_longueur", "Ferme", "meme quand rien n'annoncait sa longueur"),
                ("chemin", "Invalide", "un chemin ne peut pas glisser un en-tete"),
                ("inconnu", "PasSur", "autorite inconnue : refuse"), ("autre_nom", "PasSur", "certificat d'un autre nom : refuse"),
                ("perime", "PasSur", "certificat perime : refuse"), ("clair", "PasSur", "un serveur qui ne chiffre pas : refuse"),
                ("echo", "true", "100 Ko aller et retour"), ("refus", "true", "une destination non annoncee reste fermee"),
                ("session", "true:true", "session : une connexion sert trois demandes, et se rouvre quand le serveur a raccroche"),
                ("comprimee", grande, "presentation : une reponse compressee arrive entiere"),
                ("bombe", "Some(TropGrand)", "8 Mio caches dans quelques Kio : refuses avant d'etre etales"),
                ("abimee", "Some(Invalide)", "une reponse compressee abimee est refusee"),
                ("envoi", "true", "application : 50 Ko envoyes, recus tels quels"),
                ("avale", "Some(Ferme)", "un envoi reste sans reponse : une erreur"),
                ("groupe", "10", "concurrence : dix demandes reviennent toutes dans la boucle de la fenetre")):
            self.exige(vu.get(nom) == attendu, f"{quoi} ({nom}={vu.get(nom)})")
        bon = self.serveurs["bon"]
        self.exige(sum(b"/s/avale" in d for d in bon.recu) == 1, "et il n'est pas parti deux fois")
        self.exige(bon.pointe == 6, f"six de front, jamais plus (pointe={bon.pointe})")
        self.exige(int(vu.get("gestes", 0)) >= 1, f"les gestes arrivent pendant ce temps (gestes={vu.get('gestes')})")
        self.exige(self.serveurs["bon"].recu and all(not self.serveurs[n].recu for n in ("inconnu", "autre", "perime")),
                   "aucun serveur refuse n'a recu la moindre demande")
        self.exige(len(re.findall(r"BOUCHAUD_PERMISSION_DEMANDE ", self.texte())) == 1, "une seule question")
        self.meteo()
        self.exige(not FATAL.search(self.texte()), "aucune panique noyau")

    def meteo(self):
        lieux, prevision = self.serveurs["lieux"], self.serveurs["meteo"]
        avant = self.lance("Météo")
        self.exige(self.attend(r"METEO pret lieu=0 connu=0", 20, avant) is not None, "Meteo s'ouvre")
        time.sleep(1)
        self.capture("02-meteo-neuve")
        self.exige("BOUCHAUD_PERMISSION_DEMANDE" not in self.texte()[avant:], "sans rien demander tant qu'on ne cherche rien")
        self.tape("p", "q", "r", "i", "s", "ret")  # clavier francais : « q » donne a
        self.exige(self.attend(r"BOUCHAUD_PERMISSION_DEMANDE .*permission=reseau", 20, avant) is not None, "chercher une ville : la question est posee")
        self.exige(not lieux.recu, "et rien n'est parti avant la reponse")
        self.repond(True)
        self.exige(self.attend(r"METEO lieux=2", 30, avant) is not None, "deux villes de ce nom")
        time.sleep(0.8)
        self.capture("03-meteo-lieux")
        self.tape("ret")
        self.exige(self.attend(r"METEO degres=10° code=61 jours=5", 30, avant) is not None, "le temps de la premiere")
        time.sleep(0.8)
        self.capture("04-meteo")
        chemins = [d.split()[1].decode() for d in lieux.recu + prevision.recu]
        self.exige(len(chemins) == 2 and chemins[0].startswith("/v1/search?name=paris&") and "latitude=48.85&longitude=2.35&" in chemins[1],
                   f"le service n'a recu que la ville, au kilometre ({chemins})")
        entetes = {l.split(b":")[0].decode() for d in lieux.recu + prevision.recu for l in d.split(b"\r\n")[1:] if l}
        self.exige(entetes == {"Host", "User-Agent", "Accept", "Accept-Encoding", "Connection"}, f"et rien sur la machine ({sorted(entetes)})")
        self.ferme("Météo")
        for s in (lieux, prevision):
            s.eteint()
        time.sleep(1)
        avant = self.cherche("semicolon", "e", "t", "e", "o")
        self.exige(self.attend(r"METEO pret lieu=1 connu=1", 20, avant) is not None, "« meteo », sans accents, la rouvre ; elle sait encore la ville")
        self.exige(self.attend(r"METEO echec=\w+ connu=1", 60, avant) is not None, "hors ligne, elle garde le dernier releve")
        time.sleep(0.8)
        self.capture("05-meteo-hors-ligne")
        self.exige("BOUCHAUD_PERMISSION_DEMANDE" not in self.texte()[avant:], "sans redemander")

    def bilan(self) -> int:
        print(f"BANC_RESEAU_SUR controles_ok={self.oks} echecs={len(self.echecs)}")
        print("BANC_RESEAU_SUR_ECHEC " + " | ".join(self.echecs) if self.echecs else "BANC_RESEAU_SUR_OK")
        return bool(self.echecs)


def main() -> int:
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("--boot", required=True)
    p.add_argument("--sortie", required=True)
    p.add_argument("--accel", default="tcg", choices=["tcg", "kvm"])
    p.add_argument("--smp", type=int, default=4)
    p.add_argument("--carte", default="e1000", help="carte reseau emulee ; e1000e : la famille des PC Intel ; igb : celle des I210 et I225")
    p.add_argument("--attente-boot", type=int, default=180)
    b = Banc(p.parse_args())
    b.construit()
    b.demarre()
    try:
        b.joue()
    finally:
        b.arrete()
    return b.bilan()


if __name__ == "__main__":
    sys.exit(main())
