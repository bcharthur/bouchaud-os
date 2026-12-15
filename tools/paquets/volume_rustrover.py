#!/usr/bin/env python3
"""USTAR de développement en mémoire. Seul l'index entre dans le noyau LAB signé."""
import argparse
import concurrent.futures
import gzip
import hashlib
import ipaddress
import json
from pathlib import Path
import struct
import tarfile
import tempfile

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
    def selection(nom):
        if nom.startswith("usr/lib/rust/"):
            return False
        if nom == CACHE_PLUGINS and not garder_cache:
            return False
        return nom.startswith(PREFIXES) or nom in FICHIERS

    archive(stage, miroir, index, ip, port, MAX, selection)


OUTILS = {"usr/bin/ld", "usr/lib/libbfd-2.42.so", "usr/lib/libctf.so.0",
          "usr/lib/libsframe.so.1", "usr/lib/libjansson.so.4", "usr/lib/libgcc_s.so"}
CARGO = "usr/lib/rust/cargo-home/"
CONNEXION = {"usr/bin/xdg-open", "usr/bin/claude", "usr/lib/node/bin/node",
             "usr/lib/claude-code/cli.js", "usr/lib/claude-code/package.json",
             "usr/lib/claude-code/LICENSE.md", "usr/lib/node/sans-wasm.js"} | ATELIER


def construit_rust(stage, miroir, index, ip, port):
    if not 0 < port <= 65535:
        raise ValueError("port invalide")
    for nom in (*OUTILS, "usr/lib/rust/bin/cargo", "usr/lib/rust/bin/rustc", CARGO + "config.toml"):
        if not (stage / nom).is_file():
            raise ValueError("fichier absent " + nom)

    def selection(nom):
        if nom.startswith(CARGO):
            return nom == CARGO + "config.toml" or nom.startswith(CARGO + "registry/")
        return (nom in OUTILS or nom in CONNEXION or nom.startswith(("usr/lib/rust/", "etc/terminfo/"))
                or nom.startswith("opt/rustrover/plugins/vcs-github/lib/") and nom.endswith(".jar"))

    archive(stage, miroir, index, ip, port, 1 << 30, selection, APPLETS)


def archive(stage, miroir, index, ip, port, plafond, selection, applets=()):
    miroir.mkdir(exist_ok=True, parents=True)
    with tempfile.TemporaryFile(dir=index.parent) as tmp:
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

        entete = struct.pack(">4sHI", ip.packed, port, taille)
        with concurrent.futures.ThreadPoolExecutor(5) as pool:
            blocs = []
            while lot := [data for _ in range(5) if (data := tmp.read(BLOC))]:
                blocs.extend(pool.map(encode, lot))
    contenu = entete + b"".join(blocs)
    with index.open("xb") as f:
        f.write(contenu)
    print(f"VOLUME_RR octets={taille} blocs={len(blocs)} index_sha256={hashlib.sha256(contenu).hexdigest()}")


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    for nom in ("stage", "miroir", "index"):
        p.add_argument(nom, type=Path)
    p.add_argument("ip", type=ipaddress.IPv4Address)
    p.add_argument("--port", type=int, default=8765)
    p.add_argument("--rust", action="store_true", help="Complément de la chaîne Rust")
    args = vars(p.parse_args())
    fonction = construit_rust if args.pop("rust") else construit
    fonction(**args)
