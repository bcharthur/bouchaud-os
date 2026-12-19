#!/usr/bin/env python3
"""BOUCHAUD_VOLUME_OUTILS_V1 : Claude Code se met a jour sans refaire l'image.

    run_volume_outils.py BASE STAGE_1 STAGE_2 SORTIE_NEUVE [--accel kvm|tcg]

UN SEUL noyau (UEFI), un NVMe virtuel qui garde STATE, un miroir local. BASE :
musl, bash, busybox, git, rg. STAGE_n : sortie de prepare_claude.sh, deux
versions officielles. Cles jetables. Demarrages successifs :

  1  la version du noyau est montee ; la suivante, publiee, est preparee
  2  elle est en service, SANS miroir ; puis des index hostiles sont publies
     (autre cle, octet change, sequence plus ancienne, bloc altere)
  3  aucun n'a pris : la meme version est toujours en service
"""
import argparse
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import ipaddress
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import threading
import time

ROOT = Path(__file__).resolve().parents[2]
sys.path[:0] = [str(ROOT / "tools/paquets"), str(Path(__file__).resolve().parent)]
from run_atelier_durable import disque as disque_state  # noqa: E402
from volume_rustrover import archive, construit_outils  # noqa: E402

ATTENTE = """B=/usr/bin/busybox
i=0
until [ -x /usr/bin/claude ] || [ $i -ge 240 ]; do $B sleep 1; i=$((i+1)); done
export HOME=/home/essai
/usr/bin/claude --version
echo BANC_VERSION_FIN
$B sleep 900
"""


def exige(condition, message):
    if not condition:
        raise SystemExit("VOLUME_OUTILS_ECHEC " + message)


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    for nom in ("base", "stage1", "stage2", "sortie"):
        p.add_argument(nom, type=Path)
    p.add_argument("--accel", choices=("kvm", "tcg"), default="kvm")
    p.add_argument("--delai", type=int, default=300)
    a = p.parse_args()
    out = a.sortie.resolve()
    out.mkdir(parents=True)
    versions = [json.loads((s / "usr/lib/claude-code/manifest.json").read_text())["version"] for s in (a.stage1, a.stage2)]
    exige(versions[0] != versions[1], "deux versions differentes attendues")

    cles = {}
    for nom in ("lab", "autre"):
        subprocess.run(["openssl", "genpkey", "-algorithm", "ed25519", "-out", out / f"{nom}.pem"], check=True)
        cles[nom] = out / f"{nom}.pem"
    publique = subprocess.run(["openssl", "pkey", "-in", cles["lab"], "-pubout", "-outform", "DER"],
                              check=True, capture_output=True).stdout[-32:].hex()

    miroir = out / "miroir"
    etat = {"ouvert": True, "altere": None}
    requetes = []

    class Miroir(BaseHTTPRequestHandler):
        def do_GET(self):
            nom = self.path.removeprefix("/rr/")
            requetes.append(nom)
            f = miroir / nom
            if not etat["ouvert"] or "/" in nom or not f.is_file():
                return self.send_error(404)
            data = f.read_bytes()
            if nom == etat["altere"]:
                data = data[:-1] + bytes([data[-1] ^ 1])
            self.send_response(200)
            self.send_header("Content-Length", str(len(data)))
            self.end_headers()
            self.wfile.write(data)

        def log_message(self, *_):
            pass

    serveur = ThreadingHTTPServer(("127.0.0.1", 0), Miroir)
    threading.Thread(target=serveur.serve_forever, daemon=True).start()
    ip, port = ipaddress.ip_address("10.0.2.2"), serveur.server_port

    # Volumes IDE et Rust reduits a un fichier : seul leur chargement compte.
    petit = out / "petit"
    for nom in ("rustrover.args", "usr/lib/node/bin/node"):
        (petit / nom).parent.mkdir(parents=True, exist_ok=True)
        (petit / nom).write_bytes(b"banc")
    archive(petit, miroir, out / "ide.index", ip, port, 1 << 30, "rustrover.args".__eq__)
    archive(petit, miroir, out / "rust.index", ip, port, 1 << 30, "usr/lib/node/bin/node".__eq__)
    for nom, stage, cle, sequence in (("un", a.stage1, "lab", 10), ("deux", a.stage2, "lab", 20),
                                      ("vieux", a.stage1, "lab", 9), ("faux", a.stage1, "autre", 30),
                                      ("trois", a.stage1, "lab", 40)):
        construit_outils(stage, miroir, out / f"{nom}.index", cles[cle], sequence)

    cible = Path(os.environ.get("CARGO_TARGET_DIR", ROOT / "target"))
    env = dict(os.environ, BO_RR_INDEX=str(out / "ide.index"), BO_RR_RUST_INDEX=str(out / "rust.index"),
               BO_OUTILS_INDEX=str(out / "un.index"), BOUCHAUD_CLE_LAB=publique)
    subprocess.run(["cargo", "build", "--target", "targets/x86_64-bouchaud_os_uefi.json", "--no-default-features",
                    "--features", "uefi-boot,cle-lab"], cwd=ROOT, env=env, check=True)
    constructeur = cible / "constructeur-uefi"
    shutil.copytree(ROOT / "tools/reference/uefi-image-builder", constructeur, dirs_exist_ok=True)
    sans = {k: v for k, v in os.environ.items() if k != "CARGO_TARGET_DIR"}
    chaine = re.search(r'^channel *= *"(.+)"', (ROOT / "rust-toolchain.toml").read_text(), re.M)[1]
    subprocess.run(["cargo", f"+{chaine}", "build", "--release", "-q"], cwd=constructeur, env=sans, check=True)
    subprocess.run([constructeur / "target/release/bouchaud-reference-uefi-image-builder",
                    cible / "x86_64-bouchaud_os_uefi/debug/bouchaud-os", out / "boot.img"], check=True,
                   stdout=subprocess.DEVNULL)

    scen = out / "scen"
    shutil.copytree(a.base, scen, ignore=shutil.ignore_patterns("claude", "claude-code", "node"))
    (scen / "home/essai").mkdir(parents=True, exist_ok=True)
    (scen / "home/essai/.garde").touch()
    (scen / "banc.sh").write_text(ATTENTE)
    (scen / "autorun").write_text("console-async off\nifup\nrustrover\n/usr/bin/bash /banc.sh\n")
    subprocess.run([ROOT / "tools/userland/mkdisk.sh", scen], check=True, stdout=subprocess.DEVNULL,
                   env=dict(os.environ, TMPDIR=str(out), IMAGE=str(out / "disque.img")))
    disque_state(out / "nvme.img")
    shutil.copy(os.environ.get("OVMF_VARS", "/usr/share/OVMF/OVMF_VARS_4M.fd"), out / "vars.fd")
    ovmf = os.environ.get("OVMF_CODE", "/usr/share/OVMF/OVMF_CODE_4M.fd")

    def demarre(nom, attendus):
        log = out / f"{nom}.log"
        vm = subprocess.Popen(
            ["qemu-system-x86_64", "-machine", "pc", "-accel", a.accel, "-cpu", "host" if a.accel == "kvm" else "max",
             "-smp", "4", "-m", "10240", "-display", "none", "-vga", "std", "-nic", "user,model=e1000", "-no-reboot",
             "-drive", f"if=pflash,format=raw,unit=0,readonly=on,file={ovmf}",
             "-drive", f"if=pflash,format=raw,unit=1,file={out / 'vars.fd'}",
             "-drive", f"if=ide,index=0,media=disk,format=raw,snapshot=on,file={out / 'boot.img'}",
             "-drive", f"if=ide,index=1,media=disk,format=raw,snapshot=on,file={out / 'disque.img'}",
             "-drive", f"format=raw,if=none,id=n,cache=writeback,file={out / 'nvme.img'}",
             "-device", "nvme,drive=n,serial=ATELIER", "-serial", f"file:{log}"], stdin=subprocess.DEVNULL)
        fin = time.monotonic() + a.delai
        try:
            while True:
                t = re.sub(r"\x1b\[[0-9;]*m", "", log.read_text(errors="replace")) if log.exists() else ""
                for m in ("KERNEL PANIC", "PROCESS_FAULT pid=", "VOLUME_RR refus=", "VOLUME_RR conflit="):
                    if m in t:
                        raise SystemExit(f"VOLUME_OUTILS_ECHEC {nom} : {m}, voir {log}")
                if all(m in t for m in attendus):
                    return t
                if vm.poll() is not None or time.monotonic() > fin:
                    manque = [m for m in attendus if m not in t]
                    raise SystemExit(f"VOLUME_OUTILS_ECHEC {nom} : absent {manque}, voir {log}")
                time.sleep(0.5)
        finally:
            vm.kill()
            vm.wait()
            for ligne in re.findall(r"(?:VOLUME_OUTILS|VOLUME_RR cache|VOLUME_RR monte|\d+\.\d+\.\d+ \(Claude).*", t):
                print(nom, ligne.strip())

    def publie(nom):
        shutil.copy(out / f"{nom}.index", miroir / "tmp")
        os.replace(miroir / "tmp", miroir / "outils.index")

    service = lambda v: f"{versions[v]} (Claude Code)"
    publie("deux")
    t = demarre("1-noyau", ["VOLUME_OUTILS prete sequence=20", "BANC_VERSION_FIN"])
    exige("VOLUME_OUTILS monte sequence=10" in t and service(0) in t, "version du noyau non servie")

    etat["ouvert"] = False
    requetes.clear()
    t = demarre("2-mise-a-jour", ["BANC_VERSION_FIN"])
    exige("VOLUME_OUTILS monte sequence=20" in t and service(1) in t, "mise a jour non active")
    exige(not any(n.endswith(".gz") for n in requetes), "bloc redemande au miroir")

    etat["ouvert"] = True
    publie("faux")
    demarre("3-autre-cle", ["BANC_VERSION_FIN", "mise_a_jour=reportee raison=signature"])
    brut = bytearray((out / "trois.index").read_bytes())
    brut[40] ^= 1
    (miroir / "outils.index").write_bytes(brut)
    demarre("4-octet-change", ["BANC_VERSION_FIN", "mise_a_jour=reportee raison=signature"])
    # Un bloc altere, jamais vu par STATE : celui d'un volume neuf.
    neuf = out / "neuf"
    shutil.copytree(a.stage1, neuf, ignore=shutil.ignore_patterns("node"))
    with (neuf / "usr/lib/claude-code/manifest.json").open("a") as f:
        f.write("\n")
    construit_outils(neuf, miroir, out / "neuf.index", cles["lab"], 50)
    connus = (out / "un.index").read_bytes() + (out / "deux.index").read_bytes()
    entrees = (out / "neuf.index").read_bytes()[20:-64]
    etat["altere"] = next(h.hex() + ".gz" for h in (entrees[i + 4:i + 36] for i in range(0, len(entrees), 36)) if h not in connus)
    publie("neuf")
    demarre("5-bloc-altere", ["BANC_VERSION_FIN", "mise_a_jour=reportee raison=sha256"])
    publie("vieux")
    requetes.clear()
    t = demarre("6-plus-ancien", ["BANC_VERSION_FIN"])
    exige("VOLUME_OUTILS monte sequence=20" in t and service(1) in t, "un index hostile a pris")
    shutil.rmtree(scen)
    for nom in ("disque.img", "nvme.img", "boot.img", "lab.pem", "autre.pem"):
        (out / nom).unlink()
    print(f"VOLUME_OUTILS_OK accel={a.accel} noyau={versions[0]} mise_a_jour={versions[1]}")


if __name__ == "__main__":
    main()
