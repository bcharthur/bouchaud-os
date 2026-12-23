#!/usr/bin/env python3
"""Banc du volume RAM sous KVM. Inspecter le PNG pour juger la fenêtre.

    run_rustrover_volume.py STAGE INDEX MIROIR SORTIE_NEUVE [--alterer] [--logiciels PNG [--relancer]]
                           [--nvme IMAGE [--sans-miroir]]

STAGE contient le chargeur musl du système. INDEX et MIROIR sont les
sorties de volume_rustrover.py. Les fichiers sources restent en lecture seule.
"""
import argparse
import hashlib
import re
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import os
from pathlib import Path
import shutil
import socket
import struct
import subprocess
import threading
import time

ROOT = Path(__file__).resolve().parents[2]


def verifie(index, miroir):
    _, _, taille = struct.unpack(">4sHI", index[:10])
    if not 1024 <= taille <= (2 << 30) or taille % 512:
        raise ValueError("taille invalide")
    if len(index) != 10 + 36 * ((taille + (8 << 20) - 1) // (8 << 20)):
        raise ValueError("index incomplet")
    fichiers = {}
    for n, h in struct.iter_unpack(">I32s", index[10:]):
        p = miroir / (h.hex() + ".gz")
        if not 0 < n <= (8 << 20) + 65536 or p.is_symlink() or p.stat().st_size != n:
            raise ValueError(f"bloc invalide {p.name}")
        if hashlib.sha256(p.read_bytes()).digest() != h:
            raise ValueError(f"empreinte incorrecte {p.name}")
        fichiers["/rr/" + p.name] = p
    return fichiers


def ajoute_atelier(scen, compilation, complement=False):
    """Outils de noyau.py dans le hdb KVM, sans toucher au volume signé."""
    invite = compilation / "invité"
    if not complement:
        for chemin in ("usr/bin/ld", "usr/lib/libbfd-2.42.so", "usr/lib/libctf.so.0",
                       "usr/lib/libjansson.so.4", "usr/lib/libsframe.so.1", "usr/lib/libgcc_s.so"):
            (scen / chemin).parent.mkdir(parents=True, exist_ok=True)
            shutil.copy(invite / chemin, scen / chemin)
        shutil.copytree(invite / "usr/lib/rust", scen / "usr/lib/rust")
    shutil.copytree(invite / "os", scen / "home/atelier/bouchaud-os")
    if not complement:
        shutil.copytree(invite / "cargo", scen / "cargo")
    # Petit projet indépendant de la cible bare metal et des options
    # build-std. Le code teste le retour A/B de la même révision.
    projet = scen / "home/atelier/projet"
    (projet / "src").mkdir(parents=True)
    (projet / ".cargo").mkdir()
    (projet / ".cargo/config.toml").write_text(
        '[build]\nrustflags=["-C","linker=/usr/bin/ld","-C","linker-flavor=ld","-C","link-self-contained=yes"]\n')
    (projet / "Cargo.toml").write_text(
        '[package]\nname="atelier"\nversion="0.1.0"\nedition="2024"\n[dependencies]\n'
        'bouchaud-update-core = { path = "../bouchaud-os/system/update-core" }\n[workspace]\n')
    (projet / "src/main.rs").write_text("""use bouchaud_update_core::{Enregistrement, Slot};
fn main() {
    let a = Enregistrement::initial(Slot::A, [1; 32]);
    let candidat = a.marque_candidat(Slot::B, [2; 32], [2; 32], 1).unwrap();
    let (choix, apres) = candidat.choisit_boot();
    assert_eq!(choix, Slot::B);
    assert_eq!(apres.choisit_boot().0, Slot::A);
    println!("ATELIER_AB_OK");
}
""")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for nom in ("stage", "index", "miroir", "sortie"):
        parser.add_argument(nom, type=Path)
    parser.add_argument("--rust-index", type=Path, help="Index du complément Rust signé avec l'IDE")
    parser.add_argument("--atelier", type=Path, help="Répertoire du banc noyau.py")
    parser.add_argument("--interactif", action="store_true",
                        help="Laisser la VM disponible sur mon.sock après la capture")
    parser.add_argument("--alterer", action="store_true")
    parser.add_argument("--logiciels", type=Path, metavar="PNG",
                        help="Ouvrir Logiciels et cliquer sur le logo fourni par le stage")
    parser.add_argument("--relancer", action="store_true",
                        help="Réduire, restaurer puis fermer et rouvrir depuis Logiciels")
    parser.add_argument("--nvme", type=Path,
                        help="Disque STATE de run_atelier_durable.py, créé s'il est absent")
    parser.add_argument("--memoire", type=int, default=8192, help="Mio de la VM (8192 : le Trigkey)")
    parser.add_argument("--sans-miroir", action="store_true",
                        help="Exiger le chargement depuis le cache de --nvme, sans aucune requête")
    args = parser.parse_args()
    if args.sans_miroir and not (args.nvme and args.nvme.is_file()):
        parser.error("--sans-miroir exige le --nvme d'un premier passage")
    if args.interactif and args.alterer:
        parser.error("--interactif incompatible avec --alterer")
    if args.relancer and (not args.logiciels or args.alterer):
        parser.error("--relancer exige --logiciels sans --alterer")
    index = args.index.read_bytes()
    fichiers = verifie(index, args.miroir)
    supplement = {}
    rust = args.rust_index.read_bytes() if args.rust_index else None
    if rust is not None:
        if len(rust) < 10 or rust[:6] != index[:6] or int.from_bytes(rust[6:10], "big") > 1 << 30:
            parser.error("complément incompatible avec ce volume")
        supplement = verifie(rust, args.miroir)
        fichiers.update(supplement)
    out = args.sortie.resolve()
    out.mkdir()

    corruption = threading.Event()
    requetes = []

    class Serveur(BaseHTTPRequestHandler):
        def do_GET(self):
            requetes.append(self.path)
            if args.sans_miroir:
                return self.send_error(503)
            if self.path not in fichiers:
                return self.send_error(404)
            data = fichiers[self.path].read_bytes()
            if args.alterer and (rust is None or self.path in supplement):
                corruption.set()
                data = data[:-1] + bytes([data[-1] ^ 1])
            self.send_response(200)
            self.send_header("Content-Length", str(len(data)))
            self.end_headers()
            self.wfile.write(data)

        def log_message(self, *_):
            pass

    with ThreadingHTTPServer(("127.0.0.1", 0), Serveur) as serveur:
        local = out / "kvm.index"
        local.write_bytes(struct.pack(">4sH", socket.inet_aton("10.0.2.2"),
                                      serveur.server_port) + index[6:])
        env = dict(os.environ, BO_RR_INDEX=str(local))
        env.pop("BO_RR_RUST_INDEX", None)
        if rust is not None:
            local_rust = out / "kvm-rust.index"
            local_rust.write_bytes(local.read_bytes()[:6] + rust[6:])
            env["BO_RR_RUST_INDEX"] = str(local_rust)
        subprocess.run(["cargo", "bootimage"], cwd=ROOT, check=True, env=env)
        boot = ROOT / "target/x86_64-bouchaud_os/debug/bootimage-bouchaud-os.bin"
        scen = out / "scen"
        (scen / "bin").mkdir(parents=True)
        (scen / "lib").mkdir()
        chargeur = Path("lib/ld-musl-x86_64.so.1")
        (scen / chargeur).write_bytes((args.stage / chargeur).read_bytes())
        (scen / chargeur).chmod(0o755)
        subprocess.run(["musl-gcc", "-O2", "-static-pie", "-fPIE", "-I", ROOT / "userland/libs/police", "-o",
                        scen / "bin/xbridge", ROOT / "userland/apps/xbridge/xbridge.c"], check=True)
        depart = "rustrover"
        if args.logiciels:
            subprocess.run([ROOT / "userland/apps/logiciels/build.sh", scen / "bin/logiciels-gui"],
                           cwd=ROOT, check=True, env=dict(os.environ, BO_RR_INDEX=str(local),
                                                        BO_RR_LOGO=str(args.logiciels.resolve())))
            depart = "export BO_ATELIER_OUVRE=12"
        if args.atelier:
            ajoute_atelier(scen, args.atelier, rust is not None)
        if args.atelier and rust is None:
            depart = ("export PATH=/usr/lib/rust/bin:/usr/bin:/bin\nexport CARGO_HOME=/cargo\n"
                      "export CARGO_INCREMENTAL=0\nexport CARGO_PROFILE_DEV_DEBUG=0\n" + depart)
        (scen / "autorun").write_text(f"console-async off\nifup\n{depart}\ndesktop\n")
        disque = out / "hdb.img"
        subprocess.run([ROOT / "tools/userland/mkdisk.sh", scen], check=True,
                       env=dict(os.environ, TMPDIR=str(out), IMAGE=str(disque)))
        threading.Thread(target=serveur.serve_forever, daemon=True).start()
        serie = out / "serie.log"
        nvme = []
        if args.nvme:
            if not args.nvme.exists():
                from run_atelier_durable import disque as disque_state
                disque_state(args.nvme)
            nvme = ["-drive", f"format=raw,if=none,id=n,file={args.nvme.resolve()}",
                    "-device", "nvme,drive=n,serial=ATELIER"]
        with subprocess.Popen([
            "qemu-system-x86_64", "-accel", "kvm", "-cpu", "host", "-smp", "2",
            "-m", str(args.memoire), "-display", "none", "-nic", "user,model=e1000", "-no-reboot",
            "-monitor", "unix:mon.sock,server=on,wait=off", "-serial", "file:serie.log",
            "-drive", f"format=raw,snapshot=on,file={boot}",
            "-drive", f"format=raw,file={disque}", *nvme], cwd=out) as vm:
            try:
                attend = None
                clics = ponts = montages = 0
                relance = ferme = False
                fin = time.monotonic() + (60 if args.alterer and not rust else 900)
                # En cas d'altération du complément, il faut d'abord charger
                # l'IDE intact. Borner le refus à partir de la requête altérée.
                debut_refus = None
                with serie.open("a+b") as trace:
                    trace.seek(0)
                    while vm.poll() is None and time.monotonic() < fin:
                        if corruption.is_set() and debut_refus is None:
                            debut_refus = time.monotonic()
                            fin = min(fin, debut_refus + 60)
                        for ligne in trace:
                            if any(s in ligne for s in (b"KERNEL PANIC", b"panicked at",
                                   b"PROCESS_FAULT pid=", b"XBRIDGE_CLIENT_FINI", b"Start Failed",
                                   b"java.net.BindException", b"XBRIDGE_XVFB_MORT")):
                                raise SystemExit("défaillance, voir " + str(serie))
                            if args.logiciels and b"LOGICIELS_PRET" in ligne:
                                # Bureau BIOS 1280x720. Logo à (36,58) dans le client 640x440.
                                subprocess.run(["python3", ROOT / "tools/ci/qemu_gestes.py",
                                                "mon.sock", "."], cwd=out, check=True, text=True,
                                               input="attente 1\nscreendump logiciels.png -f png\n"
                                                     "va 356 120\nattente 0.3\nclic\nattente 1\n"
                                                     "screendump progression.png -f png\n")
                                fin = time.monotonic() + 15
                            if args.logiciels and b"LOGICIELS_OUVRE nom=RustRover" in ligne:
                                clics += 1
                                if clics == 1:
                                    fin = time.monotonic() + (60 if args.alterer and not rust else 900)
                            if b"VOLUME_RR refus=" in ligne or b"XBRIDGE_PRET " in ligne:
                                if args.logiciels and not clics:
                                    raise SystemExit("Pas de clic dans Logiciels")
                            if b"VOLUME_RR refus=" in ligne:
                                if corruption.is_set() and not montages and b"refus=sha256" in ligne:
                                    print("VOLUME_RR_ALTERATION_REFUSEE")
                                    return
                                raise SystemExit("volume refusé, voir " + str(serie))
                            if b"VOLUME_RR monte " in ligne:
                                montages += 1
                            if b"XBRIDGE_FERMEE" in ligne:
                                ferme = True
                            if b"XBRIDGE_PRET " in ligne:
                                ponts += 1
                                if ponts > 1 and not (relance and ferme and clics == 3 and ponts == 2):
                                    raise SystemExit("pont X11 lancé en double")
                                if args.alterer:
                                    raise SystemExit("volume altéré lancé")
                                attend = time.monotonic() + 25
                        if attend and time.monotonic() >= attend:
                            nom = "relance.png" if relance else "fenetre.png"
                            subprocess.run(["python3", ROOT / "tools/ci/qemu_moniteur.py",
                                            "mon.sock", f"screendump {nom} -f png"],
                                           cwd=out, check=True)
                            if not (out / nom).is_file():
                                raise SystemExit("capture absente")
                            print("VOLUME_RR_CAPTURE_A_INSPECTER", out / nom, flush=True)
                            if args.relancer and not relance:
                                # Le bureau au repos peut ne pas voir un appui PS/2 de 40 ms.
                                # Seuls le cadre et le logo sont ciblés, jamais le contrat.
                                clic = "attente 0.4\nmouse_button 1\nattente 0.25\nmouse_button 0\n"
                                subprocess.run(["python3", ROOT / "tools/ci/qemu_gestes.py",
                                                "mon.sock", "."], cwd=out, check=True, text=True,
                                               input=f"va 39 45\n{clic}attente 2\n"
                                                     "screendump reduite.png -f png\n"
                                                     f"va 356 127\n{clic}attente 3\n"
                                                     "screendump restauree.png -f png\n"
                                                     f"va 16 45\n{clic}attente 4\n"
                                                     "screendump fermee.png -f png\n"
                                                     f"va 356 127\n{clic}")
                                relance = True
                                attend = None
                                fin = time.monotonic() + 60
                                continue
                            if args.relancer and (montages, clics, ponts, ferme) != (1, 3, 2, True):
                                raise SystemExit("séquence de relance incomplète")
                            if args.nvme:
                                texte = serie.read_text(errors="replace")
                                complet = "VOLUME_RR cache_complet=1" in texte
                                print(f"VOLUME_RR_REQUETES {len(requetes)} cache_complet={complet:d}",
                                      *re.findall(r"ATELIER_CACHE bandes=\S+", texte))
                                if args.sans_miroir and (requetes or not complet):
                                    raise SystemExit("le miroir reste nécessaire")
                            if args.interactif:
                                print("Session manuelle KVM", out / "mon.sock", flush=True)
                                vm.wait()
                            return
                        time.sleep(0.5)
                raise SystemExit("arrêt prématuré ou délai dépassé")
            finally:
                if vm.poll() is None:
                    vm.terminate()
                    try:
                        vm.wait(timeout=5)
                    except subprocess.TimeoutExpired:
                        vm.kill()
                serveur.shutdown()


if __name__ == "__main__":
    main()
