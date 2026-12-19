#!/usr/bin/env python3
"""USTAR de développement. Seul l'index entre dans le noyau LAB signé.

    volume_rustrover.py STAGE MIROIR INDEX IP [--port N]            IDE
    volume_rustrover.py STAGE MIROIR INDEX IP --rust                Rust, Node, terminal
    volume_rustrover.py STAGE MIROIR INDEX IP --outils --cle PEM    Claude Code

Le volume « outils » porte un index SIGNÉ : publié sur le miroir, il se met à
jour sans refaire l'image (src/fs/outils_index.rs, tools/lab/bplab.py outils).
"""
import argparse
import concurrent.futures
import gzip
import hashlib
import ipaddress
import json
from pathlib import Path
import struct
import subprocess
import tarfile
import tempfile
import time

BLOC = 8 << 20
MAX = 2 << 30
PREFIXES = ("opt/rustrover/", "usr/lib/", "usr/share/", "etc/fonts/")
# Le chargeur musl du système fournit déjà libc. Une seconde copie
# matérialisée sous /lib peut être chargée par le compositeur de Ladybird.
FICHIERS = {"bin/sh", "bin/busybox", "usr/bin/Xvfb",
            "usr/bin/git", "usr/bin/codex", "usr/libexec/git-core/git-remote-https",
            "usr/libexec/git-core/git-receive-pack",
            "usr/bin/xkbcomp", "usr/bin/fc-cache", "rustrover.args"}
# Outils du terminal de l'atelier : places dans le second volume, moins rempli.
ATELIER = {"usr/bin/bash", "usr/lib/libreadline.so.8", "usr/bin/gh", "usr/bin/rg", "usr/bin/less", "usr/bin/jq",
           "usr/libexec/git-core/git-submodule", "usr/libexec/git-core/git-sh-setup",
           "usr/libexec/git-core/git-sh-i18n", "usr/libexec/git-core/git-sh-i18n--envsubst"}
# Commandes Unix : liens vers le BusyBox du premier volume (`ls`, `sed`...).
APPLETS = """[ [[ ash awk base64 basename bc bunzip2 bzcat bzip2 cal cat chmod chown cksum clear cmp comm
cp cut date dd df diff dirname dos2unix du echo egrep env expand expr factor false fgrep find flock fold
free fuser getopt grep groups gunzip gzip head hexdump hostname id install kill killall link ln ls lsof
md5sum mkdir mkfifo mktemp more mv nc nice nl nohup nproc nslookup od paste pgrep pidof ping pkill
printenv printf ps pstree pwd readlink realpath rev rm rmdir sed seq setsid sha1sum sha256sum sha512sum
shred shuf sleep sort split stat strings stty sum sync tac tail tar tee test time timeout top touch tr
tree true truncate tty uname unexpand uniq unix2dos unlink unxz unzip uptime usleep vi watch wc wget which
who whoami xargs xxd xzcat yes zcat""".split()
JAVA = "usr/lib/jvm/java-25-openjdk/"


CACHE_PLUGINS = "opt/rustrover/plugins/plugin-classpath.txt"
REQUIS = {"com.intellij.modules.jcef", "com.intellij.nativeDebug", "Git4Idea",
          "org.jetbrains.plugins.terminal", "com.jetbrains.rust", "com.intellij.rustrover.customization"}
# product-info ne liste pas les modules secondaires du descripteur.
# Sans ui.jcef, WhatsNew empêche le chargement de RustRover Customization.
MODULES = ("jcef-plugin/lib/modules/intellij.platform.ui.jcef.jar",
           "jcef-plugin/lib/modules/intellij.libraries.jcef.jar",
           "intellij-rust/lib/modules/intellij.rustrover.core.jar",
           "terminal/lib/modules/intellij.terminal.backend.jar")


def cache_plugins_valide(stage):
    """Le cache JetBrains décrit la distribution entière, y compris les JAR retirés."""
    ide = stage / "opt/rustrover"
    produit = json.loads((ide / "product-info.json").read_text())
    presents = set()
    absent = False
    for plugin in produit["layout"]:
        if plugin["kind"] != "plugin":
            continue
        nom = plugin["name"]
        chemins = plugin["classPath"]
        if not chemins or any(Path(c).is_absolute() or ".." in Path(c).parts for c in chemins):
            raise ValueError(f"classpath invalide pour {nom}")
        nombre = sum((ide / c).is_file() for c in chemins)
        if nombre == len(chemins):
            presents.add(nom)
        elif nombre:
            raise ValueError(f"plugin incomplet {nom}")
        else:
            absent = True
    manquants = REQUIS - presents
    if manquants:
        raise ValueError(f"plugins requis absents {sorted(manquants)}")
    for chemin in MODULES:
        if not (ide / "plugins" / chemin).is_file():
            raise ValueError(f"module requis absent {chemin}")
    return not absent


def construit(stage, miroir, index, ip, port):
    if not 0 < port <= 65535:
        raise ValueError("port invalide")
    for chemin in ("rustrover.args", "usr/bin/Xvfb", JAVA + "bin/java",
                   JAVA + "lib/libawt_xawt.so", JAVA + "lib/security/cacerts",
                   "opt/rustrover/product-info.json"):
        if not (stage / chemin).is_file():
            raise ValueError("fichier absent " + chemin)
    garder_cache = cache_plugins_valide(stage)
    archive(stage, miroir, index, ip, port, MAX,
            lambda nom: selection_ide(nom) and (garder_cache or nom != CACHE_PLUGINS))


def selection_ide(nom):
    return not nom.startswith("usr/lib/rust/") and (nom.startswith(PREFIXES) or nom in FICHIERS)


OUTILS = {"usr/bin/ld", "usr/lib/libbfd-2.42.so", "usr/lib/libctf.so.0",
          "usr/lib/libsframe.so.1", "usr/lib/libjansson.so.4", "usr/lib/libgcc_s.so"}
CARGO = "usr/lib/rust/cargo-home/"
CONNEXION = {"usr/bin/xdg-open", "usr/lib/node/bin/node"} | ATELIER
CLAUDE = {"usr/bin/claude", "usr/lib/claude-code/claude", "usr/lib/claude-code/manifest.json"}
# La meme liste que `chemin_admis` (src/fs/tar.rs) : un autre chemin ferait
# refuser le volume entier par le noyau.
OUTILS_PREFIXES = ("usr/bin/", "usr/lib/", "usr/libexec/gcc/", "usr/include/", "usr/x86_64-alpine-linux-musl/")
OUTILS_FICHIERS = {"etc/ssl/cert.pem", "usr/share/misc/magic.mgc"}


def outil_admis(nom):
    if nom.startswith("usr/lib/claude-code/"):
        return nom in CLAUDE
    return nom.startswith(OUTILS_PREFIXES) or nom in OUTILS_FICHIERS


def construit_rust(stage, miroir, index, ip, port):
    if not 0 < port <= 65535:
        raise ValueError("port invalide")
    for nom in (*OUTILS, "usr/lib/rust/bin/cargo", "usr/lib/rust/bin/rustc", CARGO + "config.toml"):
        if not (stage / nom).is_file():
            raise ValueError("fichier absent " + nom)

    archive(stage, miroir, index, ip, port, 1 << 30, selection_rust, APPLETS)


def selection_rust(nom):
    if nom.startswith(CARGO):
        return nom == CARGO + "config.toml" or nom.startswith(CARGO + "registry/")
    return (nom in OUTILS or nom in CONNEXION or nom.startswith(("usr/lib/rust/", "etc/terminfo/"))
            or nom.startswith("opt/rustrover/plugins/vcs-github/lib/") and nom.endswith(".jar"))


def construit_outils(stage, miroir, index, cle, sequence=None):
    """Claude Code et les outils du terminal. L'index ne nomme aucun serveur : le noyau garde le sien."""
    for nom in CLAUDE:
        if not (stage / nom).is_file():
            raise ValueError("fichier absent " + nom)
    taille, blocs = decoupe(stage, miroir, index.parent, 1 << 30, outil_admis)
    sequence = int(time.time()) if sequence is None else sequence
    message = struct.pack(">8sQI", b"BOOUTIL1", sequence, taille) + b"".join(blocs)
    ecrit_index(index, message + signe(message, cle), taille, blocs, f" sequence={sequence}")


def signe(message, cle):
    """Ed25519 pur, par la clé privée PEM du laboratoire (jamais affichée)."""
    with tempfile.NamedTemporaryFile() as f:
        f.write(message)
        f.flush()
        r = subprocess.run(["openssl", "pkeyutl", "-sign", "-rawin", "-inkey", str(cle), "-in", f.name],
                           capture_output=True)
    if r.returncode or len(r.stdout) != 64:
        raise ValueError("signature impossible")
    return r.stdout


def archive(stage, miroir, index, ip, port, plafond, selection, applets=()):
    taille, blocs = decoupe(stage, miroir, index.parent, plafond, selection, applets)
    ecrit_index(index, struct.pack(">4sHI", ip.packed, port, taille) + b"".join(blocs), taille, blocs)


def ecrit_index(index, contenu, taille, blocs, suite=""):
    with index.open("xb") as f:
        f.write(contenu)
    print(f"VOLUME_RR octets={taille} blocs={len(blocs)} index_sha256={hashlib.sha256(contenu).hexdigest()}{suite}")


def decoupe(stage, miroir, travail, plafond, selection, applets=()):
    """Archive les fichiers choisis et range ses blocs sur le miroir."""
    miroir.mkdir(exist_ok=True, parents=True)
    with tempfile.TemporaryFile(dir=travail) as tmp:
        with tarfile.open(fileobj=tmp, mode="w", format=tarfile.USTAR_FORMAT) as tar:
            for src in sorted(stage.rglob("*")):
                nom = src.relative_to(stage).as_posix()
                if src.is_symlink():
                    raise ValueError("matérialiser le lien " + nom)
                if not selection(nom):
                    continue
                if not src.is_file():
                    continue
                info = tarfile.TarInfo(nom)
                info.size = src.stat().st_size
                info.mode = 0o755 if src.stat().st_mode & 0o111 else 0o644
                with src.open("rb") as f:
                    tar.addfile(info, f)
            for applet in applets:
                info = tarfile.TarInfo("usr/bin/" + applet)
                info.type, info.linkname, info.mode = tarfile.LNKTYPE, "bin/busybox", 0o755
                tar.addfile(info)
        taille = tmp.tell()
        if not 0 < taille <= plafond:
            raise ValueError(f"volume hors limites {taille}")
        tmp.seek(0)

        def encode(brut):
            comp = gzip.compress(brut, compresslevel=3, mtime=0)
            h = hashlib.sha256(comp).digest()
            p = miroir / (h.hex() + ".gz")
            if not p.exists():
                with p.open("xb") as f:
                    f.write(comp)
            elif p.read_bytes() != comp:
                raise ValueError("conflit de contenu")
            return struct.pack(">I", len(comp)) + h

        with concurrent.futures.ThreadPoolExecutor(5) as pool:
            blocs = []
            while lot := [data for _ in range(5) if (data := tmp.read(BLOC))]:
                blocs.extend(pool.map(encode, lot))
    return taille, blocs


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    for nom in ("stage", "miroir", "index"):
        p.add_argument(nom, type=Path)
    p.add_argument("ip", type=ipaddress.IPv4Address)
    p.add_argument("--port", type=int, default=8765)
    p.add_argument("--rust", action="store_true", help="Complément de la chaîne Rust")
    p.add_argument("--outils", action="store_true", help="Claude Code, index signé")
    p.add_argument("--cle", type=Path, help="Clé privée Ed25519 PEM (--outils)")
    args = vars(p.parse_args())
    rust, outils, cle = args.pop("rust"), args.pop("outils"), args.pop("cle")
    if outils:
        if cle is None or rust:
            p.error("--outils demande --cle et exclut --rust")
        construit_outils(args["stage"], args["miroir"], args["index"], cle)
    else:
        (construit_rust if rust else construit)(**args)
