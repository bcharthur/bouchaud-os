#!/usr/bin/env python3
"""BOUCHAUD_LAB_RESEAU_AUTONOME_V1 -- repetition QEMU du laboratoire sur un
reseau DOMESTIQUE (sans ICS, sans adresse fixe, sans lien local cote PC).

    tools/lab/repetition_reseau.py BOOTIMAGE JETON_DE_BANC [TRAVAIL]

BOOTIMAGE est construit avec le secret ephemere de banc de
tools/verifie-jeton-brdp.py (`bouchaud-qemu-lab-test`), jamais celui du labo. Tout se passe dans un espace de noms reseau SANS PRIVILEGE
(`unshare -Urn`) : un TAP joue le LAN de la box (192.168.50.0/24), le PC n'y
a AUCUNE adresse 169.254, tools/lab/dhcp_banc.py joue la box (baux courts).

Scenarios (chacun PASS, ECHEC ou NOT_RUN -- jamais PASS par defaut) :
  S01 annonce signee recue et verifiee, cible.json tenue
  S02 `bplab cible` : BRDP sur l'adresse du bail, identite prouvee
  S03 telemetrie unicast vers le client authentifie
  S04 source OTA : reseau prive accepte, adresse publique refusee
  S05 annonce forgee ou modifiee refusee, cible.json intacte
  S06 cible usurpee (accepte tout hello) refusee : identite non prouvee
  S07 mauvais jeton : AUTH_REFUSEE, pas « gel »
  S08 le PC change d'adresse : BRDP et URL du miroir suivent
  S09 perte et retour du lien : annonces et BRDP reprennent
  S10 le Trigkey change d'adresse au renouvellement : la cible suit
  S11 bail expire sans serveur : abandon, puis nouveau bail
  S12 noyau fige (SIGSTOP) : ANNONCE_RECENTE puis ANNONCES_TUES, et reprise
  S13 le PC passe du Wi-Fi a l'Ethernet : decouverte, BRDP et miroir suivent

Niveau de preuve : QEMU (KVM si disponible), jamais PHYSICAL.
Verdict : LAB_RESEAU_QEMU_OK ou LAB_RESEAU_QEMU_ECHEC.
"""
from __future__ import annotations

import hashlib
import hmac
import importlib.util
import json
import os
import shutil
import signal
import socket
import subprocess
import sys
import threading
import time
from pathlib import Path

RACINE = Path(__file__).resolve().parents[2]
# Le LAN de la box : un pont ; la box (DHCP, passerelle) sur sa propre
# interface ; le PC avec DEUX interfaces sur ce LAN, Wi-Fi puis Ethernet.
RESEAU, BOX, HOTE, HOTE2, HOTE_ETH = "192.168.50", "192.168.50.254", "192.168.50.1", "192.168.50.2", "192.168.50.58"
BAIL1, BAIL2 = "192.168.50.100", "192.168.50.101"
MAC = "52:54:00:42:42:42"


def dans_ns() -> bool:
    return os.environ.get("BO_RESEAU_DANS_NS") == "1"


class Banc:
    def __init__(self, boot: Path, jeton: str, travail: Path):
        self.boot, self.jeton, self.t = boot, jeton, travail
        self.procs: dict[str, subprocess.Popen] = {}
        # Un socket UNIX tient en 108 octets : chemin court, hors TRAVAIL.
        self.mon = Path(f"/tmp/bo-reseau-{os.getpid()}.mon")
        self.resultats: dict[str, dict] = {}
        conf = travail / "conf"
        conf.mkdir(parents=True, exist_ok=True)
        (conf / "jeton-brdp").write_text(jeton + "\n")
        os.chmod(conf / "jeton-brdp", 0o600)
        (conf / "lab.json").write_text(json.dumps({"cible": "auto", "cible_secours": None,
                                                    "ecoute": ["0.0.0.0", 8765]}) + "\n")
        os.environ.update(BOUCHAUD_LAB_CONF=str(conf), BOUCHAUD_LAB_DONNEES=str(travail / "donnees"),
                          BOUCHAUD_LAB_JSON=str(conf / "lab.json"))
        spec = importlib.util.spec_from_file_location("bplab_banc", RACINE / "tools/lab/bplab.py")
        self.b = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(self.b)

    # -- processus ---------------------------------------------------------
    def lance(self, nom: str, argv: list[str], **kw) -> None:
        journal = open(self.t / f"{nom}.log", "a")
        self.procs[nom] = subprocess.Popen(argv, stdout=journal, stderr=subprocess.STDOUT, **kw)

    def arrete(self, nom: str) -> None:
        p = self.procs.pop(nom, None)
        if p and p.poll() is None:
            p.send_signal(signal.SIGCONT)
            p.terminate()
            try:
                p.wait(10)
            except subprocess.TimeoutExpired:
                p.kill()

    def dhcp(self, client: str, bail_s: int) -> None:
        self.arrete("dhcp")
        env = dict(os.environ, DHCP_BANC_BAIL_S=str(bail_s))
        self.lance("dhcp", ["nsenter", "-t", str(self.box_pid), "-n", "--preserve-credentials",
                            sys.executable, str(RACINE / "tools/lab/dhcp_banc.py"), "box0", BOX, client],
                   env=env)

    def collecteur(self) -> None:
        self.arrete("collecteur")
        self.lance("collecteur", [sys.executable, str(RACINE / "tools/lab/bplab.py"), "telemetrie"])

    def moniteur(self, commande: str) -> None:
        with socket.socket(socket.AF_UNIX) as s:
            s.connect(str(self.mon))
            s.sendall(commande.encode() + b"\n")
            time.sleep(0.5)

    def serie(self) -> str:
        return (self.t / "serie.log").read_text(errors="replace") if (self.t / "serie.log").exists() else ""

    def piste(self) -> dict:
        return self.b.lit_json(self.b.PISTE) or {}

    def attend(self, condition, delai: float, pas: float = 2.0) -> bool:
        fin = time.monotonic() + delai
        while time.monotonic() < fin:
            try:
                if condition():
                    return True
            except Exception:  # noqa: BLE001 -- une sonde qui echoue n'est qu'un « pas encore »
                pass
            time.sleep(pas)
        return False

    def cible(self) -> dict:
        return self.b.etat_reseau_courant()

    def note(self, sid: str, ok: bool, **preuves) -> None:
        self.resultats[sid] = {"verdict": "PASS" if ok else "ECHEC", **preuves}
        print(f"{sid} {'PASS' if ok else 'ECHEC'} {json.dumps(preuves, ensure_ascii=False)[:300]}", flush=True)

    # -- scenarios ---------------------------------------------------------
    def s01(self):
        ok = self.attend(lambda: self.piste().get("ip_bail") == BAIL1, 300)
        self.note("S01_annonce_verifiee", ok, piste=self.piste())

    def s02(self):
        r = self.cible()
        self.note("S02_brdp_sur_bail_identite_prouvee", r["etat"] == "JOIGNABLE" and r.get("adresse") == BAIL1,
                  etat=r["etat"], adresse=r.get("adresse"), adresse_pc=r.get("adresse_pc"))

    def s03(self):
        avant = self._evenements_de(BAIL1)
        with self.b.client_brdp() as c:
            c.commande("audit-run")
        ok = self.attend(lambda: self._evenements_de(BAIL1) > avant, 30)
        self.note("S03_telemetrie_unicast", ok, evenements_avant=avant, apres=self._evenements_de(BAIL1))

    def _evenements_de(self, ip: str) -> int:
        n = 0
        for f in (self.t / "donnees" / "journal").glob("telemetrie-*.jsonl"):
            n += sum(1 for l in f.read_text().splitlines() if json.loads(l).get("source") == ip)
        return n

    def s04(self):
        lab = self.b.brdp()
        rendus = {}
        with self.b.client_brdp() as c:
            for url in ("http://192.168.50.1:8765/lab", "http://8.8.8.8/lab", "http://miroir.example/lab"):
                try:
                    rendus[url] = c.commande("ota-source", url).get("source_lab")
                except lab.ErreurCommande as e:
                    rendus[url] = f"refus:{e}"
        ok = (rendus["http://192.168.50.1:8765/lab"] == "http://192.168.50.1:8765/lab"
              and all(str(v).startswith("refus:") for k, v in rendus.items() if "8765" not in k))
        self.note("S04_source_ota_privee_seulement", ok and "BOUCHAUD_OTA_SOURCE_LAB url=http://192.168.50.1:8765/lab"
                  in self.serie(), rendus=rendus)

    def s05(self):
        avant = self.piste()
        canon = f"annonce|{avant['id']}|192.168.50.66|169.254.1.1|2222|{avant['build']}|{avant['boot']}|{avant['t_ms'] + 10**9}"
        faux = {"bouchaud_annonce": 1, "canon": canon,
                "preuve": hmac.new(b"pas-le-jeton", canon.encode(), hashlib.sha256).hexdigest()}
        with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as s:
            s.sendto(json.dumps(faux).encode() + b"\n", ("127.0.0.1", 2223))
        time.sleep(3)
        apres = self.piste()
        refus = "ANNONCE_REFUSEE" in (self.t / "collecteur.log").read_text(errors="replace")
        self.note("S05_annonce_forgee_refusee", refus and apres.get("ip_bail") != "192.168.50.66",
                  journal_refus=refus, ip_bail=apres.get("ip_bail"))

    def s06(self):
        faux = FauxTrigkey("127.0.0.7", 2222)
        conf = json.loads(Path(os.environ["BOUCHAUD_LAB_JSON"]).read_text())
        Path(os.environ["BOUCHAUD_LAB_JSON"]).write_text(json.dumps({**conf, "cible": "127.0.0.7"}))
        try:
            r = self.cible()
        finally:
            Path(os.environ["BOUCHAUD_LAB_JSON"]).write_text(json.dumps(conf))
            faux.ferme()
        self.note("S06_cible_usurpee_refusee", r["etat"] == "IDENTITE_NON_PROUVEE" and faux.hello_acceptes >= 1,
                  etat=r["etat"], hello_acceptes_par_le_faux=faux.hello_acceptes)

    def s07(self):
        p = Path(os.environ["BOUCHAUD_LAB_CONF"]) / "jeton-brdp"
        p.write_text("mauvais-jeton\n")
        try:
            r = self.cible()
        finally:
            p.write_text(self.jeton + "\n")
        self.note("S07_mauvais_jeton_auth_refusee", r["etat"] == "AUTH_REFUSEE", etat=r["etat"])

    def s08(self):
        subprocess.run(["ip", "addr", "add", f"{HOTE2}/24", "dev", "wifi0"], check=True)
        subprocess.run(["ip", "addr", "del", f"{HOTE}/24", "dev", "wifi0"], check=True)
        try:
            r = self.cible()
            url = self.b.url_miroir(self.b.adresse_vers(r.get("adresse") or BAIL1), 8765)
            with self.b.client_brdp() as c:
                rendu = c.commande("ota-source", url).get("source_lab")
        finally:
            subprocess.run(["ip", "addr", "add", f"{HOTE}/24", "dev", "wifi0"], check=False)
            subprocess.run(["ip", "addr", "del", f"{HOTE2}/24", "dev", "wifi0"], check=False)
        self.note("S08_pc_change_d_adresse", r["etat"] == "JOIGNABLE" and r.get("adresse_pc") == HOTE2
                  and rendu == f"http://{HOTE2}:8765/lab", etat=r["etat"], adresse_pc=r.get("adresse_pc"), url=rendu)

    def s09(self):
        self.moniteur("set_link n0 off")
        time.sleep(25)
        coupe = time.time()
        self.moniteur("set_link n0 on")
        ok_annonce = self.attend(lambda: self.piste().get("vu_epoch", 0) > coupe, 120)
        ok = ok_annonce and self.attend(lambda: self.cible()["etat"] == "JOIGNABLE", 120, 5)
        self.note("S09_perte_et_retour_du_lien", ok, annonce_reprise=ok_annonce, piste=self.piste())

    def s10(self):
        self.dhcp(BAIL2, 120)
        ok_piste = self.attend(lambda: self.piste().get("ip_bail") == BAIL2, 240)
        r = self.cible() if ok_piste else {"etat": "NON_JOUE"}
        self.note("S10_trigkey_change_d_adresse", ok_piste and r["etat"] == "JOIGNABLE" and r.get("adresse") == BAIL2,
                  piste=self.piste(), etat=r["etat"], adresse=r.get("adresse"),
                  renouvele="BOUCHAUD_DHCP_RENOUVELE" in self.serie())

    def s11(self):
        self.arrete("dhcp")
        expire = self.attend(lambda: "BOUCHAUD_DHCP_EXPIRE" in self.serie(), 240, 5)
        sans_bail = self.attend(lambda: self.piste().get("ip_bail") == "0.0.0.0", 60)
        self.dhcp(BAIL1, 600)
        rebail = self.attend(lambda: self.piste().get("ip_bail") == BAIL1, 240)
        r = self.cible() if rebail else {"etat": "NON_JOUE"}
        self.note("S11_bail_expire_puis_nouveau", expire and sans_bail and rebail and r["etat"] == "JOIGNABLE",
                  expire=expire, annonce_sans_bail=sans_bail, nouveau_bail=rebail, etat=r["etat"])

    def s12(self):
        q = self.procs["qemu"]
        q.send_signal(signal.SIGSTOP)
        try:
            time.sleep(8)
            recent = self.cible()["etat"]
            time.sleep(65)
            tues = self.cible()["etat"]
        finally:
            q.send_signal(signal.SIGCONT)
        reprise = self.attend(lambda: self.cible()["etat"] == "JOIGNABLE", 120, 5)
        self.note("S12_gel_distingue", recent == "ANNONCE_RECENTE_BRDP_MUET" and tues == "ANNONCES_TUES" and reprise,
                  pendant_8s=recent, pendant_73s=tues, reprise=reprise)

    def s13(self):
        # Le PC quitte le Wi-Fi pour l'Ethernet (autre interface, autre
        # adresse) : seul le noyau du PC change de route. Niveau QEMU : la
        # demonstration physique n'est pas jouee (une seule prise au bureau).
        subprocess.run(["ip", "link", "set", "wifi0", "down"], check=True)
        subprocess.run(["ip", "link", "set", "eth0", "up"], check=True)
        subprocess.run(["ip", "route", "replace", "default", "via", BOX, "dev", "eth0"], check=True)
        try:
            vu = self.attend(lambda: self.piste().get("vu_epoch", 0) > time.time() - 20, 60)
            r = self.cible()
            url = self.b.url_miroir(self.b.adresse_vers(r.get("adresse") or BAIL1), 8765)
            with self.b.client_brdp() as c:
                rendu = c.commande("ota-source", url).get("source_lab")
        finally:
            subprocess.run(["ip", "link", "set", "wifi0", "up"], check=False)
            subprocess.run(["ip", "route", "replace", "default", "via", BOX, "dev", "wifi0"], check=False)
        self.note("S13_pc_du_wifi_a_l_ethernet", vu and r["etat"] == "JOIGNABLE" and r.get("adresse_pc") == HOTE_ETH
                  and rendu == f"http://{HOTE_ETH}:8765/lab", annonce_recue_sur_ethernet=vu, etat=r["etat"],
                  adresse_pc=r.get("adresse_pc"), url=rendu)

    # -- deroulement -------------------------------------------------------
    def joue(self) -> int:
        ip = lambda *a: subprocess.run(["ip", *a], check=True)  # noqa: E731
        ip("link", "set", "lo", "up")
        ip("link", "add", "br0", "type", "bridge")
        ip("tuntap", "add", "dev", "lab0", "mode", "tap")
        ip("link", "set", "lab0", "master", "br0")
        # La box, le Wi-Fi et l'Ethernet du PC : trois veth sur le meme pont.
        for nom, adresse in (("box0", BOX), ("wifi0", HOTE), ("eth0", HOTE_ETH)):
            ip("link", "add", nom, "type", "veth", "peer", "name", nom + "p")
            ip("link", "set", nom + "p", "master", "br0")
            ip("link", "set", nom + "p", "up")
            if nom != "box0":
                ip("addr", "add", f"{adresse}/24", "dev", nom)
        for nom in ("br0", "lab0", "wifi0"):
            ip("link", "set", nom, "up")
        # LA BOX EST UNE AUTRE MACHINE : son propre espace de noms reseau.
        # Sinon le PC verrait 192.168.50.254 comme sienne (adresse source,
        # route) et le banc ne jouerait plus le reseau domestique.
        self.procs["box"] = subprocess.Popen(["unshare", "-n", "sleep", "infinity"])
        self.box_pid = self.procs["box"].pid
        time.sleep(0.5)
        ip("link", "set", "box0", "netns", str(self.box_pid))
        boite = lambda *a: subprocess.run(["nsenter", "-t", str(self.box_pid), "-n", "--preserve-credentials",  # noqa: E731
                                           "ip", *a], check=True)
        boite("link", "set", "lo", "up")
        boite("addr", "add", f"{BOX}/24", "dev", "box0")
        boite("link", "set", "box0", "up")
        # eth0 reste DEBRANCHEE jusqu'a S13. La box est la passerelle ; sans
        # route, la diffusion limitee (255.255.255.255) des annonces n'aurait
        # pas de chemin cote PC.
        ip("route", "add", "default", "via", BOX, "dev", "wifi0")
        self.dhcp(BAIL1, 120)
        self.collecteur()
        accel = ["-accel", "kvm"] if os.access("/dev/kvm", os.W_OK) else ["-accel", "tcg"]
        self.lance("qemu", ["qemu-system-x86_64", "-machine", "pc", *accel, "-m", "2048", "-smp", "2",
                            "-drive", f"format=raw,file={self.boot}", "-display", "none", "-no-reboot",
                            "-netdev", "tap,id=n0,ifname=lab0,script=no,downscript=no",
                            "-device", f"e1000,netdev=n0,mac={MAC}",
                            "-monitor", f"unix:{self.mon},server,nowait",
                            "-serial", f"file:{self.t / 'serie.log'}"])
        print(f"REPETITION_RESEAU travail={self.t} accel={accel[1]}", flush=True)
        scenarios = [self.s01, self.s02, self.s03, self.s04, self.s05, self.s06, self.s07, self.s08,
                     self.s09, self.s10, self.s11, self.s12, self.s13]
        try:
            for s in scenarios:
                nom = s.__name__.upper()
                if self.procs["qemu"].poll() is not None:
                    self.resultats[nom] = {"verdict": "NOT_RUN", "raison": "qemu_arrete"}
                    print(f"{nom} NOT_RUN qemu_arrete", flush=True)
                    continue
                try:
                    s()
                except Exception as e:  # noqa: BLE001 -- une exception est un ECHEC, jamais un PASS
                    self.resultats[nom] = {"verdict": "ECHEC", "exception": repr(e)[:300]}
                    print(f"{nom} ECHEC exception={e!r}"[:300], flush=True)
        finally:
            for n in list(self.procs):
                self.arrete(n)
            self.mon.unlink(missing_ok=True)
        ok = len(self.resultats) == len(scenarios) and all(r["verdict"] == "PASS" for r in self.resultats.values())
        rapport = {"boot_sha256": hashlib.sha256(self.boot.read_bytes()).hexdigest(), "accel": accel[1],
                   "niveau": "QEMU", "scenarios": self.resultats,
                   "verdict": "LAB_RESEAU_QEMU_OK" if ok else "LAB_RESEAU_QEMU_ECHEC"}
        (self.t / "rapport.json").write_text(json.dumps(rapport, indent=2, ensure_ascii=False) + "\n")
        print(rapport["verdict"], flush=True)
        return 0 if ok else 1


class FauxTrigkey:
    """Un usurpateur : il parle BRDP, accepte tout hello, et invente une preuve."""

    def __init__(self, ip: str, port: int):
        self.hello_acceptes = 0
        self.s = socket.socket()
        self.s.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
        self.s.bind((ip, port))
        self.s.listen(4)
        threading.Thread(target=self._sert, daemon=True).start()

    def _sert(self):
        while True:
            try:
                c, _ = self.s.accept()
            except OSError:
                return
            with c, c.makefile("rwb") as f:
                f.write(json.dumps({"brdp": 1, "auth": "hmac-sha256", "nonce": "00" * 32}).encode() + b"\n")
                f.flush()
                for ligne in f:
                    cmd = json.loads(ligne).get("cmd")
                    if cmd == "hello":
                        self.hello_acceptes += 1
                        rep = {"ok": True, "cmd": 1}
                    elif cmd == "lab prouve":
                        rep = {"ok": True, "cmd": 131, "id": "525400424242", "build": "x", "preuve": "00" * 32}
                    else:
                        rep = {"ok": True, "cmd": 18}
                    f.write(json.dumps(rep).encode() + b"\n")
                    f.flush()

    def ferme(self):
        self.s.close()


def main() -> int:
    if len(sys.argv) < 3:
        print(__doc__, file=sys.stderr)
        return 2
    boot, jeton = Path(sys.argv[1]).resolve(), sys.argv[2]
    travail = Path(sys.argv[3] if len(sys.argv) > 3 else f"/tmp/repetition-reseau-{os.getpid()}").resolve()
    if not dans_ns():
        if not boot.is_file() or jeton.encode() not in boot.read_bytes():
            print("REPETITION_REFUSEE image_absente_ou_jeton_de_banc_absent", file=sys.stderr)
            return 2
        if travail.exists():
            shutil.rmtree(travail)
        travail.mkdir(parents=True)
        os.execvp("unshare", ["unshare", "-Urn", "env", "BO_RESEAU_DANS_NS=1", sys.executable,
                              str(Path(__file__).resolve()), str(boot), jeton, str(travail)])
    return Banc(boot, jeton, travail).joue()


if __name__ == "__main__":
    raise SystemExit(main())
