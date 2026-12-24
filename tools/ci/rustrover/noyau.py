#!/usr/bin/env python3
"""Compiler le noyau dans Bouchaud OS sous KVM, sans réseau ni disque physique.

Le PC prépare les sources du commit courant et les outils, puis récupère
l'ELF produit dans /persist. Les quatre archives .tar.xz proviennent du
manifeste rustup de la nightly épinglée. Aucun fichier de configuration
ni identifiant de l'hôte n'est transmis à Cargo.
"""
import argparse
import hashlib
import os
from pathlib import Path
import re
import shutil
import subprocess
import tarfile
import tomllib

ROOT = Path(__file__).resolve().parents[3]
MUSL = "x86_64-unknown-linux-musl"
REGISTRE = "index.crates.io-1949cf8c6b5b557f"
SOURCES = ("src", ".cargo/config.toml", "Cargo.lock", "Cargo.toml", "rust-toolchain.toml",
           "third_party/bootloader-0.9.34", "third_party/vibeos/gfx", "targets", "system/update-core",
           "system/pkg-core", "system/ramdisk-core", "system/agent-core",
           "build.rs", "tools/update/test_ab.rs", "tools/ci/rustrover/atelier.sh")
CONFIG = """target-applies-to-host = false
[unstable]
host-config = true
target-applies-to-host = true
[host]
rustflags = ["-C", "linker-flavor=ld", "-C", "linker=/usr/bin/ld", "-C", "link-self-contained=yes"]
[target.x86_64-bouchaud_os]
linker = "/usr/bin/ld"
"""
JOB = """set -eu
export CARGO_HOME=/cargo
cd /os
/bin/sh tools/ci/rustrover/atelier.sh
/bin/busybox cp target/x86_64-bouchaud_os/debug/bouchaud-os /persist/noyau
/bin/busybox sha256sum /persist/noyau
"""


def empreinte(p):
    with p.open("rb") as f:
        return hashlib.file_digest(f, "sha256").hexdigest()


def copie(src, dst):
    dst.parent.mkdir(parents=True, exist_ok=True)
    shutil.copy(src, dst)


def chaine(g, archives):
    canal = tomllib.loads((g / "os/rust-toolchain.toml").read_text())["toolchain"]["channel"]
    rustup = Path(os.environ.get("RUSTUP_HOME", Path.home() / ".rustup"))
    dossier = rustup / "toolchains" / (canal + "-x86_64-unknown-linux-gnu")
    manifeste = tomllib.loads((dossier / "lib/rustlib/multirust-channel-manifest.toml").read_text())
    rust = g / "usr/lib/rust"
    for nom in ("rustc", "cargo", "rust-std", "rust-src"):
        cible = MUSL if nom != "rust-src" else "*"
        paquet = manifeste["pkg"][nom]["target"][cible]
        f = archives / (nom + ".tar.xz")
        if not f.exists():
            raise FileNotFoundError(f"{f} attendu depuis {paquet['xz_url']}")
        if empreinte(f) != paquet["xz_hash"]:
            raise ValueError(f"SHA256 incorrect pour {f}")
        racine = nom + ("-" + MUSL if nom == "rust-std" else "")
        with tarfile.open(f, "r|xz") as tar:
            for membre in tar:
                morceaux = Path(membre.name).parts
                if len(morceaux) < 4 or morceaux[1] != racine or morceaux[2] not in ("bin", "lib"):
                    continue
                if not membre.isfile():
                    if membre.isdir():
                        continue
                    raise ValueError(membre.name)
                chemin = Path(*morceaux[2:])
                if ".." in morceaux or chemin.is_absolute():
                    raise ValueError(membre.name)
                dest = rust / chemin
                dest.parent.mkdir(parents=True, exist_ok=True)
                with tar.extractfile(membre) as src, dest.open("xb") as dst:
                    shutil.copyfileobj(src, dst)
                dest.chmod(0o755 if membre.mode & 0o111 else 0o644)
    # Une macro procédurale est un .so chargé dans rustc. -Bdynamic -lc
    # doit retrouver musl du processus avant le libc.a de self-contained.
    lib = rust / "lib/rustlib" / MUSL / "lib/self-contained"
    copie(g / "lib/ld-musl-x86_64.so.1", lib / "libc.musl-x86_64.so.1")
    (lib / "libc.so").write_text("INPUT ( -l:libc.musl-x86_64.so.1 )\n")


def registre(g):
    reg = Path(os.environ.get("CARGO_HOME", Path.home() / ".cargo")) / "registry"
    index = Path("index") / REGISTRE
    dest = g / "cargo/registry"
    copie(reg / index / "config.json", dest / index / "config.json")
    for lock in (g / "os/Cargo.lock", g / "usr/lib/rust/lib/rustlib/src/rust/library/Cargo.lock"):
        for pkg in tomllib.loads(lock.read_text())["package"]:
            if not pkg.get("source"):
                continue
            nom = pkg["name"]
            if not re.fullmatch(r"[a-zA-Z0-9_-]+", nom):
                raise ValueError(nom)
            entree = next((reg / index / ".cache").rglob(nom), None)
            if entree:
                copie(entree, dest / entree.relative_to(reg))
            # Le verrou de rust-src référence aussi des cibles étrangères.
            # Cargo hors ligne vérifie la présence de tout le graphe utilisé.
            archive = reg / "cache" / REGISTRE / f"{nom}-{pkg['version']}.crate"
            if archive.is_file():
                if empreinte(archive) != pkg["checksum"]:
                    raise ValueError(f"SHA256 incorrect pour {archive}")
                copie(archive, dest / archive.relative_to(reg))
    (g / "cargo/config.toml").write_text(CONFIG)


def prepare(args, out, env):
    g = out / "invité"
    (g / "os").mkdir(parents=True)
    commit = subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=ROOT, text=True).strip()
    print("Sources", commit, flush=True)
    archive = out / "sources.tar"
    subprocess.run(["git", "archive", "-o", archive, commit, "--", *SOURCES], cwd=ROOT, check=True)
    with tarfile.open(archive) as tar:
        tar.extractall(g / "os", filter="data")
    for fichier in ("bin/sh", "bin/busybox", "usr/lib/libgcc_s.so.1", "usr/lib/libz.so.1",
                    "usr/lib/libzstd.so.1"):
        copie(args.stage / fichier, g / fichier)
    copie(args.chargeur / "lib/ld-musl-x86_64.so.1", g / "lib/ld-musl-x86_64.so.1")
    copie(g / "usr/lib/libgcc_s.so.1", g / "usr/lib/libgcc_s.so")
    for fichier in ("usr/bin/ld", "usr/lib/libbfd-2.42.so", "usr/lib/libctf.so.0",
                    "usr/lib/libsframe.so.1", "usr/lib/libjansson.so.4"):
        copie(args.binutils / fichier, g / fichier)
    chaine(g, args.archives)
    registre(g)
    for sonde in ("utimens-probe", "umask-probe", "ramfs-atelier-probe"):
        subprocess.run(["musl-gcc", "-O2", "-Wall", "-Werror", "-static-pie", "-fPIE",
                        ROOT / f"tools/userland/{sonde}.c", "-o", g / sonde], check=True, env=env)
    (g / "os.sh").write_text(f"export BOUCHAUD_BUILD_COMMIT={commit[:12]}\n" + JOB)
    (g / "autorun").write_text("console-async off\n/utimens-probe\n/umask-probe\n/ramfs-atelier-probe\n/bin/sh /os.sh\nsync\n")
    subprocess.run([ROOT / "tools/userland/mkdisk.sh", g], env=env, check=True,
                   stdout=(out / "image.log").open("wb"))


def recupere(disque, attendu, sortie):
    # Une seule entrée sur le disque vierge. On n'accepte que l'ELF dont la
    # somme exacte a été calculée dans l'invité, jamais une ancienne image.
    with disque.open("rb") as f:
        base = f.seek(-128 * 1024**2, 2)
        for secteur in (2, 2 + 131071):
            f.seek(base + secteur * 512)
            entree = f.read(256)
            if entree[:240].split(b"\0")[0] != b"noyau":
                continue
            taille = int.from_bytes(entree[240:248], "little")
            if not 0 < taille <= (131071 - 1024) * 512:
                continue
            f.seek(base + (secteur + 1024) * 512)
            elf = f.read(taille)
            if elf.startswith(b"\x7fELF") and hashlib.sha256(elf).hexdigest() == attendu:
                sortie.write_bytes(elf)
                return
    raise ValueError("ELF absent ou empreinte différente dans /persist")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for nom in ("boot", "stage", "chargeur", "binutils", "archives", "sortie"):
        parser.add_argument(nom, type=Path)
    args = parser.parse_args()
    out = args.sortie.resolve()
    out.mkdir(mode=0o700)
    disque = out / "dev.img"
    env = dict(os.environ, IMAGE=str(disque), TMPDIR=str(out))
    copie(args.boot, out / "boot.bin")
    prepare(args, out, env)
    serie = out / "serie.log"
    print("Démarrage KVM", serie, flush=True)
    vm = subprocess.run(["qemu-system-x86_64", "-accel", "kvm", "-cpu", "host", "-smp", "4",
                         "-m", "8192", "-display", "none", "-nic", "none", "-no-reboot",
                         "-device", "isa-debug-exit,iobase=0xf4,iosize=0x04",
                         "-drive", "format=raw,snapshot=on,file=boot.bin",
                         "-drive", "format=raw,file=dev.img", "-serial", "file:serie.log"],
                        cwd=out, timeout=1200)
    trace = serie.read_bytes()
    preuve = re.search(rb"([0-9a-f]{64})  /persist/noyau\r?\n", trace)
    if (vm.returncode != 33 or not preuve
            or re.search(rb"KERNEL PANIC|panicked at|PROCESS_FAULT pid=|UTIMENS_ECHEC|UMASK_ECHEC", trace)
            or not re.search(rb"test result: ok\. [1-9][0-9]* passed; 0 failed; 0 ignored", trace)
            or not all(m in trace for m in (b"UTIMENS_CARGO_OK", b"UMASK_CARGO_OK", b"RAMFS_ATELIER_OK",
                       b"=== AUTORUN FIN === statut=0", b"image=/os/target/test_ab code=0 ",
                       b"image=/usr/lib/rust/bin/cargo code=0 ", b"image=/usr/bin/ld code=0 ",
                       b"image=/usr/lib/rust/bin/rustc code=0 "))):
        raise SystemExit(f"Échec du banc KVM, consulter {serie}")
    sha = preuve[1].decode()
    recupere(disque, sha, out / "bouchaud-os")
    print("NOYAU_NATIF_KVM_OK", sha)


if __name__ == "__main__":
    main()
