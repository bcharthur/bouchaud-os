#!/usr/bin/env bash
# JDK 21 Temurin pour musl, verifie contre la somme publiee par Adoptium, depose
# sous usr/lib/jvm/java21 (chemin que la politique W^X du noyau reconnait).
#   prepare_java.sh DOSSIER_SORTIE
set -euo pipefail
OUT=${1:?usage: prepare_java.sh DOSSIER_SORTIE}
CACHE=${BO_RUNTIMES_CACHE:-$HOME/.local/share/bouchaud-lab/runtimes}
mkdir -p "$CACHE" "$OUT/usr/lib/jvm/java21"
python3 - "$CACHE" "$OUT" <<'PY'
import hashlib, json, os, subprocess, sys, urllib.request
cache, out = sys.argv[1:3]
u = "https://api.adoptium.net/v3/assets/latest/21/hotspot?architecture=x64&image_type=jdk&os=alpine-linux&vendor=eclipse"
req = urllib.request.Request(u, headers={"User-Agent": "bouchaud-paquets"})
p = json.load(urllib.request.urlopen(req))[0]["binary"]["package"]
f = f"{cache}/{p['name']}"
if not os.path.exists(f):
    subprocess.run(["curl", "-sSL", "-o", f, p["link"]], check=True)
h = hashlib.sha256(open(f, "rb").read()).hexdigest()
if h != p["checksum"]:
    sys.exit(f"SOMME_INCORRECTE jdk {h}")
dest = f"{out}/usr/lib/jvm/java21"
subprocess.run(["tar", "-xzf", f, "-C", dest, "--strip-components=1"], check=True)
for d in ("jmods", "include", "legal", "demo", "sample"):
    subprocess.run(["rm", "-rf", f"{dest}/{d}"], check=True)
subprocess.run(["rm", "-f", f"{dest}/lib/src.zip"], check=True)
print("OK jdk", p["name"], h[:12])
PY
